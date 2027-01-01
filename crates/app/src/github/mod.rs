//! The GitHub tab of the Git tool window: how the checks of the commit
//! that was pushed went, the log of one of them, and the pull request of
//! the branch. GitHub is asked after a push and when the tab is shown,
//! and then again until the checks have ended.

mod actions;
mod ask;
mod follow;
mod log;
mod pull;
#[cfg(test)]
mod tests;

pub use actions::GitHubRow;
pub(crate) use ask::Answer;
pub use follow::Followed;
pub use log::JobLog;
pub use pull::PullRequest;
pub(crate) use pull::{PullAnswer, PULL_JOB};

/// Why GitHub gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// No remote of the repository is on GitHub.
    Elsewhere,
    /// Its program `gh` is not installed; whether AIDE can install it.
    NoProgram(bool),
    /// Nobody is signed in to it.
    SignedOut,
    /// What `gh` or git said.
    Said(String),
}

impl Trouble {
    pub fn text(&self) -> String {
        match self {
            Trouble::Elsewhere => "No remote of this repository is on GitHub".to_string(),
            Trouble::NoProgram(_) => "AIDE asks GitHub through its own program, gh, which is not installed".to_string(),
            Trouble::SignedOut => "You are not signed in to GitHub in its program, gh".to_string(),
            Trouble::Said(what) => what.clone(),
        }
    }
}

/// What is selected in the list on the left. A check keeps its name when
/// it runs again.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Picked {
    Pull,
    Check { group: String, name: String },
}

/// What the tab shows.
#[derive(Debug, Default)]
pub struct GitHubView {
    /// Top folder of the repository that all of it is about.
    root: Option<String>,
    /// The branches that were asked about, the latest one last.
    pub(crate) followed: Vec<Followed>,
    /// What the user selected; until then it is the first check that
    /// failed.
    picked: Option<Picked>,
    pub log: JobLog,
    /// The agent is to be asked about the log once it is read.
    pub(crate) asks: bool,
    /// Answers that came; tools wait for it to change.
    pub answers: u64,
    /// Questions asked.
    turn: u64,
    /// The tab was in view at the last look.
    seen: bool,
    /// The pull request that is being written.
    draft: Option<pull::Draft>,
}
