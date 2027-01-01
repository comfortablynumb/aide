//! Tools about GitHub: the checks of the branch, their logs, and its
//! pull request.

use super::fail;
use super::git_change::wait_for_git;
use crate::github::PullRequest;
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

/// Lines of a log that an answer has unless more are asked for.
const LOG_LINES: usize = 200;

#[derive(Deserialize, JsonSchema)]
struct LogArgs {
    /// Name of a check in `github.status`; the first that failed by default.
    check: Option<String>,
    /// How many lines to return, the last ones (default 200).
    lines: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct PullArgs {
    /// By default what the only commit says, or the name of the branch.
    title: Option<String>,
    /// Markdown; by default the repository's template or what the commits say.
    body: Option<String>,
    /// The branch to merge into; the main one by default.
    base: Option<String>,
    /// Open it as a draft, for which nobody is asked to review.
    #[serde(default)]
    draft: bool,
}

/// What GitHub said last about the branch that is checked out.
fn status(ide: &Ide) -> Result<Value, ToolError> {
    let entry = ide.github_here().ok_or_else(|| ToolError::failed("GitHub was not asked about this branch"))?;
    let trouble = entry.trouble.as_ref().map(|trouble| trouble.text());
    let report = entry.report.as_ref().filter(|_| trouble.is_none()).ok_or_else(|| ToolError::failed(trouble.unwrap_or_default()))?;
    Ok(json!({ "branch": entry.branch, "commit": entry.question.as_ref().map(|question| question.commit.clone()), "pushed": report.known,
        "state": report.state(), "summary": report.summary(), "default_branch": report.default_branch, "checks": report.checks,
        "pull_request": report.pull }))
}

/// Asks GitHub; the answer comes when it did.
fn ask(ide: &mut Ide) -> Result<Outcome<Ide>, ToolError> {
    let before = ide.vcs.ui.github.answers;
    ide.refresh_github().map_err(fail)?;
    Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| (ide.vcs.ui.github.answers != before).then(|| status(ide)))))
}

/// Reads the log of a check; the selection in the window stays as it is.
fn read_log(ide: &mut Ide, args: LogArgs) -> Result<Outcome<Ide>, ToolError> {
    let wanted = args.lines.unwrap_or(LOG_LINES);
    let (name, log) = ide.fetch_job_log(args.check.as_deref()).map_err(fail)?;
    Ok(Outcome::Wait(Box::new(move |_: &mut Ide| {
        let log = log.try_recv().ok()?;
        let left_out = log.lines.len().saturating_sub(wanted);
        let lines: Vec<&str> = log.lines[left_out..].iter().map(|line| line.text.as_str()).collect();
        Some(match log.note.is_empty() {
            true => Ok(json!({ "check": name, "lines_before": left_out, "log": lines.join("\n") })),
            false => Err(ToolError::failed(&log.note)),
        })
    })))
}

fn register_reads(registry: &mut Registry<Ide>) {
    let show = "Shows how the checks of the branch went on GitHub, the log of each, and its pull request, in the Git tool window.";
    registry.add(ToolSpec::new("github.show", Level::Read, show).command("GitHub: Show Checks and Pull Request"), |ide: &mut Ide, _: NoArgs| {
        ide.show_github();
        Ok(())
    });
    let refresh = ToolSpec::new("github.refresh", Level::Read, "Asks GitHub again about the branch that is checked out.").command("GitHub: Refresh");
    registry.add(refresh, |ide: &mut Ide, _: NoArgs| ide.refresh_github().map_err(fail));
    let status = "Asks GitHub about the branch that is checked out, and waits for the answer: the last commit that was pushed, its checks (state failed, \
                  running, passed or skipped) and the open pull request. Needs GitHub's own program `gh`, signed in.";
    registry.add_outcome(ToolSpec::new("github.status", Level::Read, status), |ide: &mut Ide, _: NoArgs| ask(ide));
    let log = "The log of a check that GitHub Actions ran: of the steps that failed, or all of it when none did. Call `github.status` first.";
    registry.add_outcome(ToolSpec::new("github.log", Level::Read, log), read_log);
}

fn register_actions(registry: &mut Registry<Ide>) {
    type Action = fn(&mut Ide) -> Result<(), String>;
    let actions: [(&str, &str, &str, Action); 5] = [
        (
            "github.open",
            "GitHub: Open Page",
            "Opens the page of the check selected in the GitHub tab, or else of the pull request or the commit.",
            Ide::open_on_github,
        ),
        ("github.open_pull_request", "GitHub: Open Pull Request", "Opens the page of the branch's pull request in the browser.", Ide::open_pull_request),
        (
            "github.create_pull_request_prompt",
            "GitHub: Create Pull Request...",
            "Opens the dialog that pushes the branch and makes a pull request of it, filled in with what the commits say.",
            Ide::open_pull_prompt,
        ),
        ("github.install", "GitHub: Install Its Program (gh)", "Runs the installer of GitHub's program `gh` in the Terminal tool window.", Ide::install_github),
        ("github.sign_in", "GitHub: Sign In...", "Signs in to GitHub with its program `gh`, in a terminal tab.", Ide::sign_in_to_github),
    ];

    for (name, title, what, action) in actions {
        registry.add(ToolSpec::new(name, Level::Execute, what).command(title), move |ide: &mut Ide, _: NoArgs| action(ide).map_err(fail));
    }

    let rerun = "Has GitHub run the failed jobs of the branch's last commit again.";
    registry.add_outcome(ToolSpec::new("github.rerun_failed", Level::System, rerun).command("GitHub: Re-run Failed Checks"), |ide: &mut Ide, _: NoArgs| {
        wait_for_git(ide, Ide::rerun_failed_checks)
    });
    let create = "Pushes the branch that is checked out when GitHub does not have all of it, and opens a pull request of it. Returns its address.";
    registry.add_outcome(ToolSpec::new("github.create_pull_request", Level::System, create), |ide: &mut Ide, args: PullArgs| {
        let wish = PullRequest { title: args.title, body: args.body, base: args.base, draft: args.draft };
        wait_for_git(ide, |ide| ide.create_pull_request(wish))
    });
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("github", "The checks (CI) of the branch on GitHub, their logs, and pull requests");
    register_reads(registry);
    register_actions(registry);
}
