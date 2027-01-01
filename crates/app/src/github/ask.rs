//! Asks GitHub, off the UI thread.

use super::Trouble;
use crate::vcs::run_git;
use aide_process::{Captured, CommandSpec, ProcessHost};
use aide_vcs::{
    github_remotes, parse_report, parse_tracking, put_chosen_first, tracking_args, GitHubReport, Question, Remote, RemoteBranch, Tracking, CHOSEN_REMOTE,
};

/// What came back about a branch.
pub(crate) struct Answer {
    /// The number of the question.
    pub(super) turn: u64,
    pub(super) question: Option<Question>,
    pub(super) result: Result<GitHubReport, Trouble>,
}

/// The remotes that are on GitHub, never none, and where a branch is on
/// them.
pub(super) struct Survey {
    remotes: Vec<Remote>,
    pub tracking: Tracking,
}

impl Survey {
    /// Looks at the branch that is checked out; empty when there is none.
    pub fn of(processes: &dyn ProcessHost, root: &str, branch: &str) -> Result<Self, Trouble> {
        let git = |args: &[String]| run_git(processes, root, args).map_err(Trouble::Said);
        let mut remotes = github_remotes(&git(&["remote".to_string(), "-v".to_string()])?);

        if remotes.is_empty() {
            return Err(Trouble::Elsewhere);
        }

        if remotes.len() > 1 {
            // Git says no more than that there is no such setting.
            put_chosen_first(&mut remotes, &git(&CHOSEN_REMOTE.map(str::to_string)).unwrap_or_default());
        }

        let tracking = if branch.is_empty() { Tracking::default() } else { parse_tracking(&git(&tracking_args(branch))?, branch) };
        Ok(Self { remotes, tracking })
    }

    fn remote(&self, name: &str) -> Option<&Remote> {
        self.remotes.iter().find(|remote| remote.name == name)
    }

    /// The one pull requests are made in.
    pub fn base(&self) -> &Remote {
        &self.remotes[0]
    }

    /// The branch on GitHub, when it was pushed there.
    pub fn pushed(&self) -> Option<&RemoteBranch> {
        self.tracking.pushed.as_ref().filter(|pushed| self.remote(&pushed.remote).is_some())
    }

    /// The one the branch is in, or is pushed to.
    pub fn head(&self) -> &Remote {
        let pushed = self.pushed().map(|pushed| pushed.remote.as_str());
        let names = [pushed, self.tracking.push_remote.as_deref(), Some("origin")];
        names.into_iter().flatten().find_map(|name| self.remote(name)).unwrap_or(self.base())
    }
}

/// Why `gh` failed.
fn trouble_of(done: &Captured) -> Trouble {
    let said = done.stderr.trim();

    if done.status == Some(4) || said.contains("gh auth login") {
        return Trouble::SignedOut;
    }

    Trouble::Said(said.lines().next().map(|line| line.trim_start_matches("gh: ")).unwrap_or("gh failed").to_string())
}

/// Runs the program of GitHub, which asks nothing back, and returns what
/// it printed. `input` is what it reads.
pub(super) fn run_gh(processes: &dyn ProcessHost, cwd: &str, args: Vec<String>, input: Option<String>) -> Result<String, Trouble> {
    let mut spec = CommandSpec::new("gh").args(args).cwd(cwd);
    spec.env.extend(["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER"].map(|name| (name.to_string(), "1".to_string())));
    let spec = input.into_iter().fold(spec, CommandSpec::input);
    let done = processes.capture(&spec).map_err(|error| Trouble::Said(error.to_string()))?;
    done.success().then_some(done.stdout.clone()).ok_or_else(|| trouble_of(&done))
}

/// What to ask about the branch that is checked out: where it was pushed
/// to. What was not pushed is asked about by its last commit.
fn question_of(processes: &dyn ProcessHost, root: &str, branch: &str) -> Result<Question, Trouble> {
    let survey = Survey::of(processes, root, branch)?;
    let commit_of = |name: &str| {
        let args = ["rev-parse", "--verify", name].map(str::to_string);
        run_git(processes, root, &args).map(|commit| commit.trim().to_string()).map_err(Trouble::Said)
    };
    let pushed = survey.pushed();
    let commit = match pushed {
        Some(RemoteBranch { commit: Some(commit), .. }) => commit.clone(),
        Some(pushed) => commit_of(&pushed.reference())?,
        None => commit_of("HEAD")?,
    };
    let (base, head) = (survey.base().repository.clone(), survey.head().repository.clone());
    Ok(Question { base, head, commit, branch: pushed.map(|pushed| pushed.name.clone()) })
}

/// Asks about `branch` of the repository in `root`. The question is made
/// anew unless it is known.
pub(super) fn answer(processes: &dyn ProcessHost, (root, branch): (&str, &str), turn: u64, known: Option<Question>) -> Answer {
    let question = match known.map_or_else(|| question_of(processes, root, branch), Ok) {
        Ok(question) => question,
        Err(trouble) => return Answer { turn, question: None, result: Err(trouble) },
    };
    let said = run_gh(processes, root, question.args(), None);
    let result = said.and_then(|json| parse_report(&json, &question.head.owner).map_err(Trouble::Said));
    Answer { turn, question: Some(question), result }
}
