//! A commit message drafted by a coding agent from what would be
//! committed. It lands in the message field; committing stays with the
//! user.

use super::load::Loaded;
use super::GitTab;
use crate::ide::Ide;
use crate::util::truncate;
use crate::vcs::run_git;
use aide_process::{CommandSpec, ProcessHost};
use aide_vcs::FileState;

/// Characters of the diff the agent is given.
const DIFF_LIMIT: usize = 60_000;
const SUBJECTS: &str = "-12";

/// The message being written.
#[derive(Debug, Default)]
pub(crate) struct Draft {
    /// Which answer is waited for.
    wanted: u64,
    /// What the field held when it was asked for.
    from: Option<String>,
    /// Drafts that ended; tools wait for it to change.
    pub done: u64,
}

impl Draft {
    pub fn is_running(&self) -> bool {
        self.from.is_some()
    }
}

/// What the agent is asked to describe, and with which program.
struct Request {
    root: String,
    command: Vec<String>,
    /// Arguments of the diff.
    diff: Vec<String>,
    /// What the user wrote already.
    typed: String,
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

fn question(typed: &str, (subjects, diff): (&str, &str)) -> String {
    let hint = match typed.trim() {
        "" => String::new(),
        typed => format!("The author noted this about the change; the message must say it:\n{typed}\n\n"),
    };
    format!(
        "Write the commit message for the change below. Answer with the message alone: no quotes, no code fences, nothing before or after it. \
         First a subject line of at most 72 characters that says what the change does. Only if the subject does not say enough, an empty line and \
         a short body that says why. Say nothing that the diff does not show. Do not use any tools.\n\n{hint}\
         Subjects of the latest commits here, for the style and language:\n{subjects}\n\nThe change:\n{diff}\n"
    )
}

/// The message in an answer, without what programs like to put around it.
fn message_of(answer: &str) -> Result<String, String> {
    let lines: Vec<&str> = answer.lines().map(str::trim_end).filter(|line| !line.starts_with("```")).collect();
    let text = lines.join("\n");
    let text = text.trim();
    let bare = text.strip_prefix('"').and_then(|text| text.strip_suffix('"')).filter(|text| !text.contains('"')).unwrap_or(text);

    if bare.is_empty() {
        Err("the agent gave no message".to_string())
    } else {
        Ok(bare.to_string())
    }
}

fn write_draft(processes: &dyn ProcessHost, request: &Request) -> Result<String, String> {
    let diff = run_git(processes, &request.root, &request.diff)?;

    if diff.trim().is_empty() {
        return Err("there is nothing to commit".to_string());
    }

    let subjects = run_git(processes, &request.root, &words(&["log", SUBJECTS, "--format=%s"])).unwrap_or_default();
    let (program, args) = request.command.split_first().ok_or("`draft_command` under [agent] is empty")?;
    let found = processes.find_program(program).unwrap_or_else(|| program.clone());
    let text = question(&request.typed, (subjects.trim(), &truncate(&diff, DIFF_LIMIT)));
    let spec = CommandSpec::new(found).args(args.iter().cloned()).cwd(&request.root).input(text.into_bytes());
    let captured = processes.capture(&spec).map_err(|error| error.to_string())?;

    match captured.success() {
        true => message_of(&captured.stdout),
        false => {
            let said = if captured.stderr.trim().is_empty() { captured.stdout } else { captured.stderr };
            Err(said.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("it failed").trim().to_string())
        }
    }
}

impl Ide {
    /// The program that writes the message.
    fn draft_command(&self) -> Result<Vec<String>, String> {
        let processes = &self.services.processes;
        let known = || crate::agents::answering(&self.agent_name(), &|program| processes.find_program(program).is_some());
        self.settings.user.agent.draft_command.clone().or_else(known).ok_or_else(|| {
            "neither Claude nor Codex is installed: set `draft_command` under [agent] in settings.toml to a program that answers a question".to_string()
        })
    }

    /// What `git diff` is given to print what Commit would take.
    pub(crate) fn next_commit(&self) -> &'static [&'static str] {
        let staged = self.vcs.status.entries.iter().any(|entry| entry.staged != FileState::Unchanged);

        match (self.vcs.ui.amend.is_some(), staged) {
            (true, _) => &["--cached", "HEAD^"],
            (false, true) => &["--cached"],
            (false, false) => &["HEAD"],
        }
    }

    fn diff_to_commit(&self) -> Vec<String> {
        words(&["diff", "--no-color", "--no-ext-diff", "--stat", "--patch"]).into_iter().chain(words(self.next_commit())).collect()
    }

    /// Has an agent write the message, or stops waiting for it.
    pub fn draft_commit_message(&mut self) -> Result<(), String> {
        if self.vcs.ui.draft.from.take().is_some() {
            self.vcs.ui.draft.wanted += 1;
            self.set_status("The message being drafted is not used");
            self.request_redraw();
            return Ok(());
        }

        let root = self.vcs.root.clone().ok_or("this folder is not in a git repository")?;
        let typed = self.vcs.ui.message.to_string();
        let request = Request { root, command: self.draft_command()?, diff: self.diff_to_commit(), typed: typed.clone() };
        let draft = &mut self.vcs.ui.draft;
        (draft.wanted, draft.from) = (draft.wanted + 1, Some(typed));
        let wanted = draft.wanted;
        self.set_status(format!("{} is writing the commit message\u{2026}", crate::agents::name_of(&request.command)));
        self.dock.show("git");
        self.show_git_tab(GitTab::Changes);
        self.spawn_git_load(move |processes, _| Loaded::Draft(wanted, write_draft(processes, &request)));
        self.request_redraw();
        Ok(())
    }

    pub(super) fn finish_draft(&mut self, asked: u64, result: Result<String, String>) {
        let ui = &mut self.vcs.ui;

        if asked != ui.draft.wanted {
            return;
        }

        let from = ui.draft.from.take();
        ui.draft.done += 1;
        let said = match result {
            Err(message) => format!("No commit message was drafted: {message}"),
            Ok(_) if from.as_deref() != Some(ui.message.as_str()) => "The draft was not used: you changed the message meanwhile".to_string(),
            Ok(message) => {
                (ui.message, ui.typing) = (message.into(), ui.tab == GitTab::Changes);
                "Look at the drafted message; Enter commits".to_string()
            }
        };
        self.set_status(said);
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{ide, ran};
    use super::*;
    use aide_process::{MockProcessHost, MockRun};

    fn asked(git: &MockProcessHost) -> String {
        let runs = git.runs.lock().unwrap();
        String::from_utf8(runs.iter().rev().find_map(|run| run.input.clone()).unwrap()).unwrap()
    }

    fn rules(answer: MockRun) -> [(&'static str, MockRun); 4] {
        [
            ("git status", MockRun::ok("## main\nM  a.txt\n")),
            ("git diff --no-color --no-ext-diff --stat --patch --cached", MockRun::ok("+two\n")),
            ("git log", MockRun::ok("Add one\nFix it\n")),
            ("ask", answer),
        ]
    }

    fn drafting(answer: MockRun) -> (Ide, std::sync::Arc<MockProcessHost>) {
        let (mut ide, git) = ide(&rules(answer), &[]);
        ide.settings.user.agent.draft_command = Some(words(&["ask", "--once"]));
        (ide, git)
    }

    #[test]
    fn the_agent_writes_a_message_from_what_is_staged() {
        let (mut ide, git) = drafting(MockRun::ok("```\nAdd two\n\nIt was missing.\n```\n"));
        ide.vcs.ui.message = "for the tests".to_string().into();
        ide.draft_commit_message().unwrap();
        assert!(ide.vcs.ui.draft.is_running());
        ide.tick();
        assert_eq!((ide.vcs.ui.message.as_str(), ide.vcs.ui.draft.is_running()), ("Add two\n\nIt was missing.", false));
        let asked = asked(&git);
        assert!(asked.contains("+two") && asked.contains("Fix it") && asked.contains("for the tests"), "{asked}");
        assert!(ran(&git, "ask --once") && !git.displayed_runs().iter().any(|run| run.starts_with("git commit")));
    }

    #[test]
    fn what_was_typed_meanwhile_stays() {
        let (mut ide, _) = drafting(MockRun::ok("Add two\n"));
        ide.draft_commit_message().unwrap();
        ide.vcs.ui.message = "mine".to_string().into();
        ide.tick();
        assert_eq!(ide.vcs.ui.message.as_str(), "mine");
        ide.draft_commit_message().unwrap();
        ide.draft_commit_message().unwrap();
        ide.tick();
        assert_eq!((ide.vcs.ui.message.as_str(), ide.vcs.ui.draft.is_running()), ("mine", false), "the second press stopped it");
    }

    #[test]
    fn failures_are_told() {
        let (mut ide, _) = drafting(MockRun::failing("log in first", 1));
        ide.draft_commit_message().unwrap();
        ide.tick();
        assert_eq!(ide.status, "No commit message was drafted: log in first");
        ide.settings.user.agent.draft_command = None;
        assert!(ide.draft_commit_message().unwrap_err().contains("neither Claude nor Codex"));
    }

    #[test]
    fn answers_are_stripped_of_what_is_around_the_message() {
        assert_eq!(message_of("\"Add two\"\n").as_deref(), Ok("Add two"));
        assert_eq!(message_of("Say \"hi\"").as_deref(), Ok("Say \"hi\""));
        assert!(message_of("```\n```\n").is_err());
    }
}
