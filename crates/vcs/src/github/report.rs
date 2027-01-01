//! Reads what GitHub answers about a commit.

use serde::Serialize;
use serde_json::Value;

/// How a check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CiState {
    Failed,
    Running,
    Passed,
    Skipped,
}

/// A job of GitHub Actions, or what another service says about a commit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CiCheck {
    pub name: String,
    /// The workflow it belongs to, or the service.
    pub group: String,
    pub state: CiState,
    /// How it ended when it neither passed nor failed (`cancelled`), or
    /// what the service says.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
    pub url: String,
    /// The job and the run of GitHub Actions, with a log to read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<u64>,
}

/// The open pull request of a branch.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub draft: bool,
    /// The branch it is to be merged into.
    pub base: String,
    /// `approved`, `changes requested` or `review required`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub review: String,
    pub conflicts: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GitHubReport {
    pub default_branch: String,
    /// GitHub has the commit; it has not when that was not pushed.
    pub known: bool,
    /// Those of one group together; what failed comes first.
    pub checks: Vec<CiCheck>,
    /// How many checks there are, which may be more than are listed.
    pub total: usize,
    /// Something still runs, or is about to.
    pub running: bool,
    pub pull: Option<Pull>,
}

impl CiCheck {
    /// Whether GitHub has a log of it: a job that has ended and ran.
    pub fn has_log(&self) -> bool {
        self.job.is_some() && !matches!(self.state, CiState::Running | CiState::Skipped)
    }

    /// The repository that the job ran in, as `gh` wants it named: the
    /// start of the address of its page.
    pub fn repository(&self) -> Option<&str> {
        self.url.strip_prefix("https://")?.split_once("/actions/").map(|(repository, _)| repository)
    }

    /// Whether it is the same check, maybe of a later run.
    pub fn is_same(&self, other: &CiCheck) -> bool {
        (&self.group, &self.name) == (&other.group, &other.name)
    }
}

impl Pull {
    /// What there is to know before it is merged.
    pub fn note(&self) -> String {
        let conflicts = if self.conflicts { format!("conflicts with {}", self.base) } else { String::new() };
        let parts = [if self.draft { "draft" } else { "" }, self.review.as_str(), conflicts.as_str()];
        parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")
    }
}

impl GitHubReport {
    /// How all of it stands; `None` when nothing checks the commit.
    pub fn state(&self) -> Option<CiState> {
        let worst = self.checks.iter().map(|check| check.state).min();
        // While something runs, what is there may be all that passed.
        worst.map(|state| if self.running && state > CiState::Running { CiState::Running } else { state })
    }

    /// The same in words: `2 of 5 checks failed`.
    pub fn summary(&self) -> String {
        let count = |state| self.checks.iter().filter(|check| check.state == state).count();
        let (failed, running, all) = (count(CiState::Failed), count(CiState::Running), self.checks.len());
        let checks = if all == 1 { "check" } else { "checks" };

        match self.state() {
            None => "no checks".to_string(),
            Some(CiState::Failed) => format!("{failed} of {all} {checks} failed"),
            Some(CiState::Running) if running == 0 => "more checks are about to start".to_string(),
            Some(CiState::Running) => format!("{running} of {all} {checks} still running"),
            Some(CiState::Passed | CiState::Skipped) => format!("{all} {checks} passed"),
        }
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// A word of GitHub for people: `TIMED_OUT` as `timed out`.
fn plain(word: &str) -> String {
    word.to_lowercase().replace('_', " ")
}

/// Seconds since 1970 of `2026-12-31T15:42:54Z`.
fn seconds_at(time: &Value) -> Option<i64> {
    let time = time.as_str()?;
    let part = |range: std::ops::Range<usize>| time.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (part(0..4)?, part(5..7)?, part(8..10)?);
    // Days of the civil calendar, with years that start in March.
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(((days * 24 + part(11..13)?) * 60 + part(14..16)?) * 60 + part(17..19)?)
}

/// A job or the check of an app.
fn check_run(node: &Value) -> CiCheck {
    let (suite, conclusion) = (&node["checkSuite"], node["conclusion"].as_str().unwrap_or_default());
    let state = match conclusion {
        _ if node["status"] != "COMPLETED" => CiState::Running,
        "SUCCESS" => CiState::Passed,
        "NEUTRAL" | "SKIPPED" => CiState::Skipped,
        _ => CiState::Failed,
    };
    let note = match (state, conclusion) {
        (CiState::Running, _) => node["status"].as_str().filter(|status| *status != "IN_PROGRESS").map(plain).unwrap_or_default(),
        (_, "SUCCESS" | "FAILURE") => String::new(),
        _ => plain(conclusion),
    };
    let run = suite["workflowRun"]["databaseId"].as_u64();
    let group = [&suite["workflowRun"]["workflow"]["name"], &suite["app"]["name"]].into_iter().find_map(Value::as_str).unwrap_or_default();
    let took = seconds_at(&node["completedAt"]).zip(seconds_at(&node["startedAt"])).and_then(|(end, start)| u64::try_from(end - start).ok());
    CiCheck {
        name: text(&node["name"]),
        group: group.to_string(),
        state,
        note,
        seconds: took.filter(|_| state != CiState::Skipped),
        url: text(&node["detailsUrl"]),
        job: run.and(node["databaseId"].as_u64()),
        run,
    }
}

/// What a service said about the commit.
fn status_context(node: &Value) -> CiCheck {
    let state = match node["state"].as_str().unwrap_or_default() {
        "SUCCESS" => CiState::Passed,
        "PENDING" | "EXPECTED" => CiState::Running,
        _ => CiState::Failed,
    };
    let name = text(&node["context"]);
    // `ci/circleci: build` is about the job `build` of `ci/circleci`.
    let (group, name) = name.split_once(": ").map_or(("Other services", name.as_str()), |(service, job)| (service, job));
    CiCheck {
        name: name.to_string(),
        group: group.to_string(),
        state,
        note: text(&node["description"]),
        seconds: None,
        url: text(&node["targetUrl"]),
        job: None,
        run: None,
    }
}

/// Tells the runs of one workflow for a push and for a pull request
/// apart, and puts the checks in order.
fn arranged(nodes: &[Value]) -> Vec<CiCheck> {
    let event = |node: &Value| node["checkSuite"]["workflowRun"]["event"].as_str().map(plain);
    let checks: Vec<(CiCheck, Option<String>)> =
        nodes.iter().map(|node| (if node["__typename"] == "StatusContext" { status_context(node) } else { check_run(node) }, event(node))).collect();
    let twice = |group: &str, event: &Option<String>| checks.iter().any(|(other, of)| other.group == group && of != event);
    let mut named: Vec<CiCheck> = checks
        .iter()
        .map(|(check, event)| match event {
            Some(name) if twice(&check.group, event) => CiCheck { group: format!("{} ({name})", check.group), ..check.clone() },
            _ => check.clone(),
        })
        .collect();
    let worst = |group: &str| checks.iter().map(|(check, _)| check).filter(|check| group.starts_with(&check.group)).map(|check| check.state).min();
    let order = |check: &CiCheck| (worst(&check.group), check.group.clone(), check.state, check.name.clone());
    named.sort_by_cached_key(order);
    named
}

fn pull(node: &Value) -> Option<Pull> {
    Some(Pull {
        number: node["number"].as_u64()?,
        title: text(&node["title"]),
        url: text(&node["url"]),
        draft: node["isDraft"] == true,
        base: text(&node["baseRefName"]),
        review: node["reviewDecision"].as_str().map(plain).unwrap_or_default(),
        conflicts: node["mergeable"] == "CONFLICTING",
    })
}

/// Reads the answer to a [`super::Question`] about a branch of `owner`.
/// Forks of others can have a branch of the same name.
pub fn parse_report(json: &str, owner: &str) -> Result<GitHubReport, String> {
    let answer: Value = serde_json::from_str(json).map_err(|error| format!("GitHub's answer cannot be read: {error}"))?;
    let base = &answer["data"]["base"];

    if !base.is_object() {
        let why = answer["errors"][0]["message"].as_str().unwrap_or("GitHub does not know this repository");
        return Err(why.to_string());
    }

    let contexts = [base, &answer["data"]["fork"]].map(|repository| &repository["object"]["statusCheckRollup"]["contexts"]);
    let nodes: Vec<Value> = contexts.iter().filter_map(|contexts| contexts["nodes"].as_array()).flatten().cloned().collect();
    let pulls = base["pullRequests"]["nodes"].as_array().map(Vec::as_slice).unwrap_or_default();
    let is_ours = |node: &&Value| node["headRepositoryOwner"]["login"].as_str().is_some_and(|login| login.eq_ignore_ascii_case(owner));
    let checks = arranged(&nodes);
    // A job that waits for another one is not listed before its turn.
    let more = nodes.iter().any(|node| node["checkSuite"]["workflowRun"].is_object() && node["checkSuite"]["status"] != "COMPLETED");
    Ok(GitHubReport {
        default_branch: text(&base["defaultBranchRef"]["name"]),
        known: [base, &answer["data"]["fork"]].iter().any(|repository| repository["object"].is_object()),
        running: more || checks.iter().any(|check| check.state == CiState::Running),
        total: contexts.iter().filter_map(|contexts| contexts["totalCount"].as_u64()).sum::<u64>() as usize,
        checks,
        pull: pulls.iter().find(is_ours).and_then(pull),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(name: &str, (status, conclusion): (&str, &str), event: &str) -> String {
        format!(
            r#"{{"__typename":"CheckRun","databaseId":164079511135,"name":"{name}","status":"{status}","conclusion":{conclusion},"startedAt":"2026-12-31T15:42:54Z","completedAt":"2027-01-01T00:03:48Z",
            "detailsUrl":"https://github.com/me/app/actions/runs/52992834332/job/164079511135","checkSuite":{{"status":"{status}","app":{{"name":"GitHub Actions"}},
            "workflowRun":{{"databaseId":52992834332,"event":"{event}","workflow":{{"name":"CI"}}}}}}}}"#
        )
    }

    fn report(nodes: &[String], pulls: &str) -> GitHubReport {
        let json = format!(
            r#"{{"data":{{"base":{{"defaultBranchRef":{{"name":"main"}},
            "object":{{"statusCheckRollup":{{"contexts":{{"totalCount":{},"nodes":[{}]}}}}}},"pullRequests":{{"nodes":[{pulls}]}}}}}}}}"#,
            nodes.len(),
            nodes.join(",")
        );
        parse_report(&json, "me").unwrap()
    }

    #[test]
    fn jobs_tell_how_they_ended_and_how_long_they_took() {
        let jobs = [
            job("lint", ("COMPLETED", "\"SUCCESS\""), "push"),
            job("macos", ("COMPLETED", "\"CANCELLED\""), "push"),
            job("windows", ("COMPLETED", "\"FAILURE\""), "push"),
            job("docs", ("COMPLETED", "\"SKIPPED\""), "push"),
        ];
        let report = report(&jobs, "");
        let shown: Vec<String> = report.checks.iter().map(|check| format!("{} {:?} {} {:?}", check.name, check.state, check.note, check.seconds)).collect();
        let took = 8 * 3600 + 20 * 60 + 54;
        assert_eq!(
            shown,
            [
                format!("macos Failed cancelled Some({took})"),
                format!("windows Failed  Some({took})"),
                format!("lint Passed  Some({took})"),
                "docs Skipped skipped None".into()
            ]
        );
        assert_eq!((report.state(), report.summary().as_str(), report.running), (Some(CiState::Failed), "2 of 4 checks failed", false));
        assert_eq!((report.checks[0].job, report.checks[0].run, report.checks[0].group.as_str()), (Some(164079511135), Some(52992834332), "CI"));
        assert_eq!((report.default_branch.as_str(), report.checks[0].repository()), ("main", Some("github.com/me/app")));
    }

    #[test]
    fn a_run_goes_on_until_its_last_job_has_ended() {
        let waiting = job("deploy", ("QUEUED", "null"), "push");
        let first = report(&[job("build", ("COMPLETED", "\"SUCCESS\""), "push"), waiting], "");
        assert_eq!((first.state(), first.summary().as_str()), (Some(CiState::Running), "1 of 2 checks still running"));
        assert_eq!((first.checks[0].note.as_str(), first.checks[0].seconds), ("queued", Some(8 * 3600 + 20 * 60 + 54)));
        // The next job is not listed yet.
        let between = job("build", ("COMPLETED", "\"SUCCESS\""), "push").replacen(
            "\"checkSuite\":{\"status\":\"COMPLETED\"",
            "\"checkSuite\":{\"status\":\"IN_PROGRESS\"",
            1,
        );
        let between = report(&[between], "");
        assert_eq!((between.state(), between.summary().as_str()), (Some(CiState::Running), "more checks are about to start"));
    }

    #[test]
    fn a_workflow_that_ran_twice_says_for_what() {
        let jobs = [job("test", ("COMPLETED", "\"SUCCESS\""), "push"), job("test", ("COMPLETED", "\"FAILURE\""), "pull_request")];
        let groups: Vec<String> = report(&jobs, "").checks.into_iter().map(|check| check.group).collect();
        assert_eq!(groups, ["CI (pull request)", "CI (push)"]);
    }

    #[test]
    fn the_checks_of_a_fork_stand_with_those_of_the_original() {
        let checks = |job: String| format!(r#""object":{{"statusCheckRollup":{{"contexts":{{"totalCount":1,"nodes":[{job}]}}}}}}"#);
        let (base, fork) = (job("test", ("COMPLETED", "\"SUCCESS\""), "pull_request"), job("test", ("COMPLETED", "\"FAILURE\""), "push"));
        let json = format!(r#"{{"data":{{"base":{{{}}},"fork":{{{}}}}}}}"#, checks(base), checks(fork));
        let report = parse_report(&json, "me").unwrap();
        assert_eq!((report.summary().as_str(), report.total, report.known), ("1 of 2 checks failed", 2, true));
    }

    #[test]
    fn other_services_report_too() {
        let status = r#"{"__typename":"StatusContext","context":"ci/circleci: build","state":"ERROR","targetUrl":"https://circleci.com/1","description":"Your tests failed"}"#;
        let report = report(&[status.to_string()], "");
        let check = &report.checks[0];
        assert_eq!((check.group.as_str(), check.name.as_str(), check.note.as_str(), check.job), ("ci/circleci", "build", "Your tests failed", None));
        assert_eq!(report.summary(), "1 of 1 check failed");
    }

    #[test]
    fn the_pull_request_says_what_is_in_its_way() {
        let other = r#"{"number":11,"headRepositoryOwner":{"login":"someone"}}"#;
        let ours = r#"{"number":12,"title":"Fix login","url":"https://github.com/me/app/pull/12","isDraft":true,"baseRefName":"main",
            "reviewDecision":"CHANGES_REQUESTED","mergeable":"CONFLICTING","headRepositoryOwner":{"login":"Me"}}"#;
        assert_eq!(report(&[], other).pull, None, "the branch of another fork");
        let pull = report(&[], &format!("{other},{ours}")).pull.unwrap();
        assert_eq!((pull.number, pull.note().as_str()), (12, "draft, changes requested, conflicts with main"));
        let ready = Pull { draft: false, review: String::new(), conflicts: false, ..pull };
        assert_eq!(ready.note(), "");
    }

    #[test]
    fn a_commit_without_checks_or_an_unknown_repository_says_so() {
        let none = parse_report(r#"{"data":{"base":{"defaultBranchRef":{"name":"main"},"object":null}}}"#, "me").unwrap();
        assert_eq!((none.state(), none.summary().as_str(), none.known), (None, "no checks", false));
        let unknown = r#"{"data":{"base":null},"errors":[{"message":"Could not resolve to a Repository with the name 'me/app'."}]}"#;
        assert!(parse_report(unknown, "me").unwrap_err().starts_with("Could not resolve"));
        assert!(parse_report("not json", "me").is_err());
    }
}
