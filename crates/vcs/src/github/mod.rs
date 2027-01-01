//! What GitHub knows about a commit and its branch. It is asked through
//! its own program, `gh`, with which the user signs in: AIDE never sees
//! a token.

mod log;
mod pull;
mod remote;
mod report;

pub use log::{parse_job_log, LogKind, LogLine};
pub use pull::{pull_args, pull_text, PullText, PULL_LOG};
pub use remote::{github_remotes, parse_tracking, put_chosen_first, tracking_args, Remote, RemoteBranch, Repository, Tracking, CHOSEN_REMOTE};
pub use report::{parse_report, CiCheck, CiState, GitHubReport, Pull};

/// What is asked about: a commit, and the branch it was pushed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The repository that pull requests are made in.
    pub base: Repository,
    /// The one the branch is in: the same, or a fork of it.
    pub head: Repository,
    pub commit: String,
    pub branch: Option<String>,
}

const CHECKS: &str = "fragment Checks on Repository{object(oid:$commit){... on Commit{statusCheckRollup{contexts(first:100){totalCount nodes{__typename \
... on CheckRun{databaseId name status conclusion startedAt completedAt detailsUrl checkSuite{status app{name} workflowRun{databaseId event workflow{name}}}} \
... on StatusContext{context state targetUrl description}}}}}}}";
const PULLS: &str = " pullRequests(headRefName:$branch,states:[OPEN],first:20){nodes{number title url isDraft baseRefName reviewDecision mergeable \
headRepositoryOwner{login}}}";

impl Question {
    /// Arguments of `gh` that ask it.
    pub fn args(&self) -> Vec<String> {
        let (mut given, mut asked) = (String::from("$owner:String!,$repo:String!,$commit:GitObjectID!"), String::from("defaultBranchRef{name} ...Checks"));
        let mut values = vec![("owner", self.base.owner.as_str()), ("repo", &self.base.name), ("commit", &self.commit)];
        let mut fork = "";

        if let Some(branch) = &self.branch {
            given.push_str(",$branch:String!");
            asked.push_str(PULLS);
            values.push(("branch", branch));
        }

        if self.head != self.base {
            given.push_str(",$forkOwner:String!,$forkRepo:String!");
            fork = " fork:repository(owner:$forkOwner,name:$forkRepo){...Checks}";
            values.extend([("forkOwner", self.head.owner.as_str()), ("forkRepo", &self.head.name)]);
        }

        let query = format!("query({given}){{base:repository(owner:$owner,name:$repo){{{asked}}}{fork}}} {CHECKS}");
        let values = values.into_iter().chain([("query", query.as_str())]).flat_map(|(name, value)| ["-f".to_string(), format!("{name}={value}")]);
        ["api", "graphql", "--hostname", &self.base.host].map(str::to_string).into_iter().chain(values).collect()
    }

    /// The page of the commit.
    pub fn commit_url(&self) -> String {
        format!("{}/commit/{}", self.head.url(), self.commit)
    }
}

/// Arguments of `gh` that print the log of a job in `repository`: of its
/// failed steps, or all of it.
pub fn job_log_args(repository: &str, job: u64, failed: bool) -> Vec<String> {
    ["run", "view", "--repo", repository, "--job", &job.to_string(), if failed { "--log-failed" } else { "--log" }].map(str::to_string).to_vec()
}

/// Arguments of `gh` that run the jobs of a run again that failed.
pub fn rerun_args(repository: &str, run: u64) -> Vec<String> {
    ["run", "rerun", "--repo", repository, &run.to_string(), "--failed"].map(str::to_string).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(head: &str, branch: Option<&str>) -> Question {
        let repository = |owner: &str| Repository { host: "github.com".into(), owner: owner.into(), name: "app".into() };
        Question { base: repository("team"), head: repository(head), commit: "abc".into(), branch: branch.map(str::to_string) }
    }

    #[test]
    fn the_pull_request_is_only_asked_for_with_a_branch() {
        let args = question("team", Some("fix/login")).args();
        assert_eq!(args[..12].join(" "), "api graphql --hostname github.com -f owner=team -f repo=app -f commit=abc -f branch=fix/login");
        assert!(
            args[13].starts_with("query=query($owner:String!,$repo:String!,$commit:GitObjectID!,$branch:String!){base:") && args[13].contains("pullRequests")
        );
        let args = question("team", None).args().join(" ");
        assert!(!args.contains("$branch") && !args.contains("pullRequests") && !args.contains("fork"));
        assert_eq!(question("team", None).commit_url(), "https://github.com/team/app/commit/abc");
    }

    #[test]
    fn the_checks_of_a_fork_are_asked_for_too() {
        let args = question("me", Some("topic")).args().join(" ");
        assert!(args.contains("-f forkOwner=me -f forkRepo=app") && args.contains("fork:repository(owner:$forkOwner,name:$forkRepo){...Checks}"));
        assert_eq!(job_log_args("github.com/me/app", 7, true).join(" "), "run view --repo github.com/me/app --job 7 --log-failed");
        assert_eq!(rerun_args("github.com/me/app", 9).join(" "), "run rerun --repo github.com/me/app 9 --failed");
    }
}
