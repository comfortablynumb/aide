//! Follows the checks of pushed commits until they have ended.

use super::ask::{self, Answer};
use super::{GitHubView, Trouble};
use crate::git::Loaded;
use crate::ide::Ide;
use crate::news::{News, Place};
use aide_vcs::{CiState, GitHubReport, Question, Status};

/// How long after a push GitHub is asked first: it needs a moment to
/// start the checks.
const FIRST_MS: u64 = 3_000;
/// How often it is asked while checks run: the longer they take, the
/// less often.
const SOON_MS: u64 = 10_000;
const LATE_MS: u64 = 60_000;
/// Some checks start later than others. Before this nothing is over, and
/// when there is none at all it takes longer to be sure.
const SETTLED_MS: u64 = 30_000;
const NONE_MS: u64 = 60_000;
/// GitHub ends a job after six hours.
const LONGEST_MS: u64 = 7 * 60 * 60 * 1000;
/// An answer that takes longer than this does not come.
const LOST_MS: u64 = 90_000;
/// What was asked less than this ago is not asked when the tab is shown.
const FRESH_MS: u64 = 15_000;
/// How many times in a row it may fail.
const MOST_FAILURES: u32 = 5;
/// Branches that are remembered.
const MOST_BRANCHES: usize = 8;

/// What GitHub says about one branch.
#[derive(Debug, Default)]
pub struct Followed {
    /// The branch in this folder; empty when none is checked out.
    pub branch: String,
    pub question: Option<Question>,
    pub report: Option<GitHubReport>,
    pub trouble: Option<Trouble>,
    /// When it was pushed, or asked about first.
    since_ms: u64,
    answered_ms: u64,
    /// When it is asked about again.
    next_ms: Option<u64>,
    /// The question that was not answered yet.
    asking: Option<u64>,
    failures: u32,
    /// A push was seen: its checks may not have started yet.
    pushed: bool,
    /// The user has not been told yet how the checks ended.
    waiting: bool,
}

/// Whether the commits of the branch were sent to its remote between the
/// two.
fn was_pushed(before: &Status, now: &Status) -> bool {
    let sent = before.ahead > 0 && now.ahead == 0;
    before.branch == now.branch && now.upstream.is_some() && (sent || before.upstream.is_none())
}

/// How the checks of a branch ended: `CI failed on main: Lint and 2 more`.
fn outcome(report: &GitHubReport, branch: &str) -> Option<String> {
    let on = if branch.is_empty() { String::new() } else { format!(" on {branch}") };

    if report.state()? != CiState::Failed {
        return Some(format!("CI passed{on}"));
    }

    let mut failed = report.checks.iter().filter(|check| check.state == CiState::Failed);
    let first = failed.next().map(|check| check.name.as_str()).unwrap_or_default();
    let more = failed.count();
    Some(if more == 0 { format!("CI failed{on}: {first}") } else { format!("CI failed{on}: {first} and {more} more") })
}

impl Followed {
    /// Whether GitHub was asked and did not answer yet.
    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    /// When to ask again after an answer that came at `now`.
    fn next_ask(&self, now: u64) -> Option<u64> {
        let age = now.saturating_sub(self.since_ms);
        let settled = |report: &GitHubReport| if report.checks.is_empty() { NONE_MS } else { SETTLED_MS };
        let wait = match (&self.trouble, &self.report) {
            (Some(Trouble::Said(_)), _) if self.failures < MOST_FAILURES => SOON_MS,
            (None, Some(report)) if report.running && age < LONGEST_MS => (age / 10).clamp(SOON_MS, LATE_MS),
            (None, Some(report)) if self.pushed && age < settled(report) => SOON_MS,
            _ => return None,
        };
        Some(now + wait)
    }

    fn take(&mut self, answer: Answer, now: u64) {
        self.asking = None;
        self.answered_ms = now;
        self.question = answer.question.or(self.question.take());

        match answer.result {
            Ok(report) => {
                let ran = self.report.as_ref().is_some_and(|before| before.running);
                self.waiting |= report.running && !ran;
                (self.failures, self.trouble, self.report) = (0, None, Some(report));
            }
            Err(trouble) => (self.failures, self.trouble) = (self.failures + 1, Some(trouble)),
        }

        self.next_ms = self.next_ask(now);
    }

    /// How the checks ended, once: as soon as one failed, or when all
    /// have passed.
    fn news(&mut self) -> Option<String> {
        let report = self.report.as_ref().filter(|_| self.waiting && self.trouble.is_none())?;

        if report.state() != Some(CiState::Failed) && self.next_ms.is_some() {
            return None;
        }

        self.waiting = false;
        outcome(report, &self.branch)
    }

    fn give_up(&mut self) {
        (self.asking, self.next_ms, self.waiting) = (None, None, false);
        self.trouble = Some(Trouble::Said("GitHub does not answer".to_string()));
    }
}

impl Ide {
    /// The branch that is checked out; empty when there is none.
    pub(crate) fn checked_out(&self) -> &str {
        let branch = self.vcs.status.branch.as_str();
        // `HEAD (no branch)`
        if branch.contains(' ') {
            ""
        } else {
            branch
        }
    }

    /// What is known about the branch that is checked out.
    pub fn github_here(&self) -> Option<&Followed> {
        self.vcs.ui.github.followed.iter().find(|entry| entry.branch == self.checked_out())
    }

    /// The entry of the branch that is checked out, made when there is none.
    fn follow_branch(&mut self) -> usize {
        let branch = self.checked_out().to_string();
        let followed = &mut self.vcs.ui.github.followed;

        if let Some(index) = followed.iter().position(|entry| entry.branch == branch) {
            return index;
        }

        if followed.len() >= MOST_BRANCHES {
            let idle = followed.iter().position(|entry| entry.next_ms.is_none()).unwrap_or(0);
            followed.remove(idle);
        }

        followed.push(Followed { branch, since_ms: self.services.clock.now_ms(), ..Followed::default() });
        followed.len() - 1
    }

    /// The state of the repository was read again: a push is seen in it,
    /// wherever it was made. Another repository has other checks.
    pub(crate) fn github_status_changed(&mut self, before: &Status) {
        if self.vcs.root.is_some() && self.vcs.root != self.vcs.ui.github.root {
            let view = &self.vcs.ui.github;
            // Answers that are still on their way are to older questions.
            let (turn, answers) = (view.turn, view.answers);
            self.vcs.ui.github = GitHubView { root: self.vcs.root.clone(), turn, answers, ..GitHubView::default() };
        } else if was_pushed(before, &self.vcs.status) {
            self.github_pushed();
        }
    }

    /// The branch was pushed: its checks start in a moment.
    fn github_pushed(&mut self) {
        let watches = self.settings.user.git.watch_ci.unwrap_or(true);

        if !watches || !self.is_trusted() || self.vcs.root.is_none() || self.services.processes.find_program("gh").is_none() {
            return;
        }

        let (now, index) = (self.services.clock.now_ms(), self.follow_branch());
        let entry = &mut self.vcs.ui.github.followed[index];
        let branch = std::mem::take(&mut entry.branch);
        *entry = Followed { branch, since_ms: now, next_ms: Some(now + FIRST_MS), pushed: true, waiting: true, ..Followed::default() };
    }

    /// What was done on GitHub starts checks of a commit that was there
    /// already. What is known of it stays until the next answer.
    pub(crate) fn follow_again(&mut self) {
        let (now, index) = (self.services.clock.now_ms(), self.follow_branch());
        let entry = &mut self.vcs.ui.github.followed[index];
        (entry.question, entry.failures, entry.pushed) = (None, 0, true);
        (entry.since_ms, entry.next_ms) = (now, Some(now + FIRST_MS));
    }

    /// Asks GitHub about the branch that is checked out as it is now.
    pub fn refresh_github(&mut self) -> Result<(), String> {
        if !self.is_trusted() {
            return Err(self.no_config(""));
        }

        self.vcs.root.as_ref().ok_or("this folder is not in a git repository")?;
        let installer = self.services.processes.find_program("gh").is_none().then(|| self.installer_of("gh").is_some());
        let index = self.follow_branch();
        let entry = &mut self.vcs.ui.github.followed[index];
        (entry.question, entry.failures) = (None, 0);

        match installer {
            Some(installer) => {
                entry.trouble = Some(Trouble::NoProgram(installer));
                self.vcs.ui.github.answers += 1;
            }
            None => self.ask_github(index),
        }

        Ok(())
    }

    fn ask_github(&mut self, index: usize) {
        let Some(root) = self.vcs.root.clone() else {
            return;
        };
        let now = self.services.clock.now_ms();
        let view = &mut self.vcs.ui.github;
        view.turn += 1;
        let (turn, entry) = (view.turn, &mut view.followed[index]);
        (entry.asking, entry.next_ms) = (Some(turn), Some(now + LOST_MS));
        let (branch, known) = (entry.branch.clone(), entry.question.clone());
        self.spawn_git_load(move |processes, _| Loaded::GitHub(Box::new(ask::answer(processes, (&root, &branch), turn, known))));
        self.request_redraw();
    }

    /// Asks again about the branches whose turn it is.
    pub(crate) fn github_tick(&mut self) {
        let now = self.services.clock.now_ms();

        for index in 0..self.vcs.ui.github.followed.len() {
            let entry = &mut self.vcs.ui.github.followed[index];

            if entry.next_ms.is_none_or(|at| at > now) {
                continue;
            }

            // The last question was not answered.
            entry.failures += u32::from(entry.asking.is_some());

            match entry.failures < MOST_FAILURES {
                true => self.ask_github(index),
                false => entry.give_up(),
            }
        }
    }

    /// Milliseconds until GitHub is asked again.
    pub(crate) fn github_wait(&self) -> Option<u64> {
        let now = self.services.clock.now_ms();
        self.vcs.ui.github.followed.iter().filter_map(|entry| entry.next_ms).min().map(|at| at.saturating_sub(now))
    }

    /// Takes an answer, unless it is to a question that was asked anew.
    pub(crate) fn take_github(&mut self, answer: Answer) {
        let now = self.services.clock.now_ms();
        let Some(entry) = self.vcs.ui.github.followed.iter_mut().find(|entry| entry.asking == Some(answer.turn)) else {
            return;
        };
        entry.take(answer, now);
        let news = entry.news();
        self.vcs.ui.github.answers += 1;

        if let Some(news) = news {
            // The name of a branch has no colon.
            let (title, text) = news.split_once(": ").unwrap_or((&news, ""));
            self.tell(Place::GitHub, News { title: title.to_string(), text: text.to_string() });
            self.set_status(news);
        }
    }

    /// The tab is shown: asks unless it was asked just now.
    pub(crate) fn revisit_github(&mut self) {
        let now = self.services.clock.now_ms();
        let fresh = |entry: &Followed| entry.is_asking() || entry.trouble.is_none() && now.saturating_sub(entry.answered_ms) < FRESH_MS;

        if self.vcs.root.is_some() && self.is_trusted() && !self.github_here().is_some_and(fresh) {
            let done = self.refresh_github();
            self.status_of(done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_vcs::{parse_status, CiCheck};

    fn report(states: &[CiState], running: bool) -> GitHubReport {
        let check = |(index, state): (usize, &CiState)| CiCheck {
            name: format!("job {index}"),
            group: "CI".into(),
            state: *state,
            note: String::new(),
            seconds: None,
            url: String::new(),
            job: None,
            run: None,
        };
        GitHubReport { checks: states.iter().enumerate().map(check).collect(), running, total: states.len(), ..GitHubReport::default() }
    }

    fn pushed() -> Followed {
        Followed { branch: "main".into(), pushed: true, waiting: true, ..Followed::default() }
    }

    fn answer(result: Result<GitHubReport, Trouble>) -> Answer {
        Answer { turn: 0, question: None, result }
    }

    #[test]
    fn a_push_is_seen_in_the_state_of_the_branch() {
        let status = |text: &str| parse_status(text);
        assert!(was_pushed(&status("## main...origin/main [ahead 2]\n"), &status("## main...origin/main\n")));
        assert!(was_pushed(&status("## topic\n"), &status("## topic...origin/topic\n")));
        assert!(!was_pushed(&status("## main...origin/main [ahead 2]\n"), &status("## topic...origin/topic\n")), "another branch");
        assert!(!was_pushed(&status("## main...origin/main [ahead 2]\n"), &status("## main...origin/main [ahead 1]\n")));
        assert!(!was_pushed(&Status::default(), &status("## main...origin/main\n")), "the folder was just opened");
    }

    #[test]
    fn checks_are_asked_about_until_they_have_ended() {
        let mut entry = pushed();
        entry.take(answer(Ok(report(&[], false))), 3_000);
        assert_eq!((entry.next_ms, entry.news()), (Some(13_000), None), "none has started yet");
        entry.take(answer(Ok(report(&[CiState::Passed], false))), 13_000);
        assert_eq!((entry.next_ms, entry.news()), (Some(23_000), None), "others may follow");
        entry.take(answer(Ok(report(&[CiState::Passed, CiState::Running], true))), 23_000);
        assert_eq!(entry.next_ms, Some(33_000));
        entry.take(answer(Ok(report(&[CiState::Passed, CiState::Running], true))), 400_000);
        assert_eq!(entry.next_ms, Some(440_000), "the longer it takes the less often");
        entry.take(answer(Ok(report(&[CiState::Passed, CiState::Passed], false))), 440_000);
        assert_eq!((entry.next_ms, entry.news()), (None, Some("CI passed on main".to_string())));
        assert_eq!(entry.news(), None, "it is told once");
    }

    #[test]
    fn the_first_failure_is_told_at_once_and_the_rest_is_not() {
        let mut entry = pushed();
        entry.take(answer(Ok(report(&[CiState::Running, CiState::Running], true))), 5_000);
        assert_eq!(entry.news(), None);
        entry.take(answer(Ok(report(&[CiState::Failed, CiState::Running], true))), 15_000);
        assert_eq!((entry.news().as_deref(), entry.next_ms), (Some("CI failed on main: job 0"), Some(25_000)));
        entry.take(answer(Ok(report(&[CiState::Failed, CiState::Failed], false))), 60_000);
        assert_eq!((entry.news(), entry.next_ms), (None, None));
        // The user has the jobs run again.
        entry.take(answer(Ok(report(&[CiState::Running, CiState::Running], true))), 90_000);
        entry.take(answer(Ok(report(&[CiState::Failed, CiState::Failed], false))), 100_000);
        assert_eq!(entry.news().as_deref(), Some("CI failed on main: job 0 and 1 more"));
    }

    #[test]
    fn what_had_ended_before_it_was_asked_about_is_no_news() {
        let mut entry = Followed { branch: "main".into(), ..Followed::default() };
        entry.take(answer(Ok(report(&[CiState::Failed], false))), 5_000);
        assert_eq!((entry.news(), entry.next_ms), (None, None));
        let mut none = pushed();
        none.take(answer(Ok(report(&[], false))), 61_000);
        assert_eq!((none.news(), none.next_ms), (None, None), "nothing checks this repository");
    }

    #[test]
    fn a_connection_that_fails_is_tried_a_few_times() {
        let mut entry = pushed();

        for turn in 1..MOST_FAILURES {
            entry.take(answer(Err(Trouble::Said("offline".into()))), u64::from(turn));
            assert!(entry.next_ms.is_some() && entry.news().is_none());
        }

        entry.take(answer(Err(Trouble::Said("offline".into()))), 9);
        assert_eq!(entry.next_ms, None);
        let mut out = pushed();
        out.take(answer(Err(Trouble::SignedOut)), 1);
        assert_eq!(out.next_ms, None, "asking again would not help");
    }
}
