//! Questions for the agent from where one is working: about the code at
//! the caret, a problem, a failed run, a paused program, changes, a
//! commit, a merge conflict or a check that failed. AIDE writes down what
//! the question is about and puts it into the message field, or into the
//! terminal of the agent's own program; sending it stays with the user.

mod about;
mod check;
mod conflict;
mod git;
#[cfg(test)]
mod git_tests;
mod text;

pub(crate) use git::Reading;

use crate::git::GitTab;
use crate::ide::{Focus, Ide};
use crate::popup::{PopupAction, PopupItem, PopupMode};
use crate::term_session::TermPlace;
use aide_runner::Severity;

/// A program that was just started takes text once it was quiet for this
/// long, or, when it never is, after it ran for `LATEST_MS`.
const QUIET_MS: u64 = 700;
const LATEST_MS: u64 = 8000;

const EXPLAIN: &str = "Explain what this code does and why it is written this way.";
const CHANGE: &str = "Change this code: ";
const TESTS: &str = "Write tests for this code, in the style of the tests the project already has.";
const RUN_FAILED: &str = "Find out why it failed and fix it.";
const CRASHED: &str = "Why did it stop here? Explain what led to it and how to fix it.";
const PAUSED: &str = "Explain how the program got here and whether these values are what they should be.";

/// The ways to stop that the user asked for.
const WANTED_STOPS: [&str; 6] = ["breakpoint", "step", "pause", "entry", "goto", "data breakpoint"];

/// What the questions of the list are about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// The code at the caret.
    Code,
    /// The files selected in the tree of changes.
    Change,
    /// The selected commit.
    Commit,
}

/// What the list offers: title, command.
type Offer = (&'static str, &'static str);

const QUESTIONS: [Offer; 4] = [
    ("Explain This Code", "agent.explain_code"),
    ("Change This Code...", "agent.change_code"),
    ("Write Tests for This Code", "agent.write_tests"),
    ("Ask Something Else...", "agent.ask_about_code"),
];
const CHANGE_QUESTIONS: [Offer; 2] = [("Explain This Change", "agent.explain_change"), ("Ask Something Else...", "agent.ask_about_change")];
const REVIEW_ALL: Offer = ("Review All Changes before the Commit", "agent.review_my_changes");
const COMMIT_QUESTIONS: [Offer; 3] =
    [("Explain This Commit", "agent.explain_commit"), ("Review This Commit", "agent.review_commit"), ("Ask Something Else...", "agent.ask_about_commit")];

const FIX: &str = "agent.fix_problem";
const RESOLVE: &str = "agent.resolve_conflict";
/// Asks about what has the keyboard; its shortcut is shown in the menus.
const HERE: &str = "agent.ask";

/// Puts `question` behind what is already there.
fn append(draft: &str, question: &str) -> String {
    match draft.trim().is_empty() {
        true => question.to_string(),
        false => format!("{}\n\n{question}", draft.trim_end()),
    }
}

impl Ide {
    /// The row of a menu that asks about what a tool window shows.
    pub(crate) fn window_question(&self, window: &str) -> Option<Offer> {
        match (window, self.vcs.ui.tab) {
            ("problems", _) => Some(("Fix with Agent", HERE)),
            ("run", _) => Some(("Ask Agent About This Run", HERE)),
            ("git", GitTab::Log) => Some(("Ask Agent...", HERE)),
            ("git", GitTab::GitHub) => self.check_failed().then_some(("Ask Agent Why It Failed", HERE)),
            _ => None,
        }
    }

    /// Asks about what has the keyboard: a problem, the last run, the
    /// paused program, what the Git window shows, or the code at the caret.
    pub fn ask_agent_here(&mut self) -> Result<(), String> {
        match &self.focus {
            Focus::Panel(window) if window == "problems" => self.ask_to_fix_problem(),
            Focus::Panel(window) if window == "run" => self.ask_about_run(),
            Focus::Panel(window) if window == "debug" && self.debug.stop.is_some() => self.ask_about_stop(),
            Focus::Panel(window) if window == "agent" => Ok(()),
            Focus::Panel(window) if window == "git" => match self.vcs.ui.tab {
                GitTab::Changes | GitTab::Agent => self.ask_from_list(Subject::Change),
                GitTab::Log => self.ask_from_list(Subject::Commit),
                GitTab::GitHub => self.ask_about_check(),
                GitTab::Output => self.ask_about_code_list(),
            },
            _ => self.ask_about_code_list(),
        }
    }

    /// Opens the list of questions about the code at the caret.
    pub fn ask_about_code_list(&mut self) -> Result<(), String> {
        self.ask_from_list(Subject::Code)
    }

    fn ask_from_list(&mut self, subject: Subject) -> Result<(), String> {
        self.place_asked_about(subject)?;
        crate::commands::open_popup(self, PopupMode::AskAgent(subject));
        Ok(())
    }

    /// What the list offers for a subject, what fits best first.
    fn questions(&self, subject: Subject) -> Vec<Offer> {
        let (conflicts, ready): (usize, &[Offer]) = match subject {
            Subject::Code => (usize::from(self.conflict_at_caret().is_some()), &QUESTIONS),
            Subject::Change => (self.selected_in_conflict().len(), &CHANGE_QUESTIONS),
            Subject::Commit => (0, &COMMIT_QUESTIONS),
        };
        let resolve = (conflicts > 0).then_some(("Resolve the Merge Conflict", RESOLVE));
        let review = (subject == Subject::Change && self.vcs.ui.tab == GitTab::Changes).then_some(REVIEW_ALL);
        resolve.into_iter().chain(ready.iter().copied()).chain(review).collect()
    }

    /// The questions that contain `query`, which can be one itself.
    pub(crate) fn ask_items(&self, subject: Subject, query: &str) -> Vec<PopupItem> {
        let place = self.place_asked_about(subject).unwrap_or_default();
        let wanted = query.trim().to_lowercase();
        let row = |offer: Offer| PopupItem {
            label: offer.0.to_string(),
            detail: if offer == REVIEW_ALL { self.commit_asked_about() } else { place.clone() },
            action: PopupAction::RunCommand(offer.1.to_string()),
        };
        let own = (!wanted.is_empty()).then(|| PopupItem {
            label: query.trim().to_string(),
            detail: "your question".to_string(),
            action: PopupAction::Ask(subject, query.trim().to_string()),
        });
        let ready = self.questions(subject).into_iter().map(row);
        let fix = self.problem_fix().filter(|_| subject == Subject::Code);
        ready.chain(fix).filter(|item| item.label.to_lowercase().contains(&wanted)).chain(own).collect()
    }

    /// What Alt+Enter offers in a merge conflict, and on a line with a
    /// problem.
    pub(crate) fn agent_fixes(&self) -> Vec<PopupItem> {
        let detail = || self.place_asked_about(Subject::Code).unwrap_or_default();
        let resolve = self.conflict_at_caret().map(|_| PopupItem {
            label: "Resolve the Merge Conflict with Agent".to_string(),
            detail: detail(),
            action: PopupAction::RunCommand(RESOLVE.to_string()),
        });
        resolve.into_iter().chain(self.problem_fix()).collect()
    }

    fn problem_fix(&self) -> Option<PopupItem> {
        let problem = self.problems_at_caret().into_iter().next()?;
        let detail = crate::util::truncate(problem.message.lines().next().unwrap_or_default(), 60);
        Some(PopupItem { label: "Fix with Agent".to_string(), detail, action: PopupAction::RunCommand(FIX.to_string()) })
    }

    /// Asks a question that was typed in the list.
    pub(crate) fn ask(&mut self, subject: Subject, question: &str) -> Result<(), String> {
        match subject {
            Subject::Code => self.ask_about_code(question),
            Subject::Change => self.ask_about_change(question),
            Subject::Commit => self.ask_about_commit(question),
        }
    }

    /// Asks `question` about the code at the caret; empty leaves the
    /// question to be typed under the code.
    pub fn ask_about_code(&mut self, question: &str) -> Result<(), String> {
        let code = self.code_asked_about()?.describe();
        self.hand_to_agent(&format!("{code}\n\n{question}"))
    }

    pub fn ask_to_explain(&mut self) -> Result<(), String> {
        self.ask_about_code(EXPLAIN)
    }

    pub fn ask_to_change(&mut self) -> Result<(), String> {
        self.ask_about_code(CHANGE)
    }

    pub fn ask_for_tests(&mut self) -> Result<(), String> {
        self.ask_about_code(TESTS)
    }

    /// Asks to fix the problems selected in the Problems tool window when
    /// it has the keyboard, else those of the caret's line.
    pub fn ask_to_fix_problem(&mut self) -> Result<(), String> {
        let listed = self.focus == Focus::Panel("problems".into());
        let rows = self.panels.get("problems").and_then(|state| state.selection());
        let problems = match (listed, rows) {
            (true, Some(rows)) => self.problems_in_rows(rows),
            (true, None) => Vec::new(),
            (false, _) => self.problems_at_caret(),
        };

        if problems.is_empty() {
            return Err(if listed { "select a problem first" } else { "there is no problem on this line" }.to_string());
        }

        let question = if problems.len() == 1 { "Fix this problem." } else { "Fix these problems." };
        let question = if problems.iter().any(|problem| problem.severity == Severity::Error) {
            question.to_string()
        } else {
            format!("{question} Say so if it is better left as it is.")
        };
        self.hand_to_agent(&format!("{}\n\n{question}", self.problems_text(&problems)))
    }

    /// Asks about the last run: why it failed, or what the user types.
    pub fn ask_about_run(&mut self) -> Result<(), String> {
        let question = if self.run.has_failed() { RUN_FAILED } else { "" };
        self.hand_to_agent(&format!("{}\n\n{question}", self.run_text()?))
    }

    /// Asks why the program is paused where it is.
    pub fn ask_about_stop(&mut self) -> Result<(), String> {
        let text = self.stop_text()?;
        let wanted = self.debug.stop.as_ref().is_some_and(|stop| WANTED_STOPS.contains(&stop.reason.as_str()));
        self.hand_to_agent(&format!("{text}\n\n{}", if wanted { PAUSED } else { CRASHED }))
    }

    /// Gives a question to the agent of the project folder, which is
    /// where the thing asked about is.
    fn hand_to_agent(&mut self, question: &str) -> Result<(), String> {
        self.hand_to(0, question)
    }

    /// Puts a question where the agent of this number takes messages,
    /// without sending it. Before an agent is chosen it waits in the
    /// message field.
    fn hand_to(&mut self, agent: usize, question: &str) -> Result<(), String> {
        self.show_agent_page();
        self.switch_agent(agent)?;

        if self.agent.term.is_running() {
            self.agent.term.waiting = Some(append(self.agent.term.waiting.as_deref().unwrap_or_default(), question));
            return self.give_waiting_question(false);
        }

        let draft = if self.agent.input == self.agent.asked.as_str() { "" } else { self.agent.input.as_str() };
        self.agent.input = append(draft, question).into();
        self.agent.asked = self.agent.input.to_string();

        match self.agent_run().is_some_and(|run| run.terminal) {
            // The program takes the message field's text along.
            true => {
                self.stop_agent_terminal();
                self.start_agent()?;
                self.set_status(format!("The question goes to {} as soon as it takes text", self.agent_name()));
                Ok(())
            }
            false => Ok(()),
        }
    }

    /// How long until the program that was just started is asked.
    pub(crate) fn question_wait(&self) -> Option<u64> {
        let term = &self.agent.term;
        let session = term.session.as_ref().filter(|session| term.waiting.is_some() && session.is_running() && session.screen.modes().bracketed_paste)?;
        let due = (term.wrote_ms + QUIET_MS).min(session.started_ms + LATEST_MS);
        Some(due.saturating_sub(self.services.clock.now_ms()))
    }

    /// Pastes the waiting question into the agent's terminal. Without the
    /// marks around a paste each of its lines would be sent on its own,
    /// so it waits for a program that asked for them.
    pub(crate) fn give_waiting_question(&mut self, starting: bool) -> Result<(), String> {
        let takes_it = match starting {
            true => self.question_wait() == Some(0),
            false => self.agent.term.session.as_ref().is_some_and(|session| session.screen.modes().bracketed_paste),
        };

        if !takes_it {
            return Ok(());
        }

        match self.agent.term.waiting.take() {
            Some(question) => {
                self.paste_term(TermPlace::Agent, &question)?;
                self.set_status(format!("{} has the question; Enter sends it", self.agent_name()));
                Ok(())
            }
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
