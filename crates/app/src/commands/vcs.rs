use super::{fail, resolve_path, toggle_tool_window};
use crate::ide::{Focus, Ide};
use crate::popup::{Popup, PopupMode};
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use aide_vcs::{blame_args, checkout_args, diff_args, log_args, parse_blame, parse_branches, parse_log, DiffTarget};
use serde::Deserialize;
use serde_json::{json, Value};

const REFRESH_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_LOG_LIMIT: usize = 30;
const DIFF_CONTEXT: usize = 3;

#[derive(Deserialize, JsonSchema)]
struct DiffArgs {
    /// Limit the diff to one file; all changes by default.
    path: Option<String>,
    /// Diff the staged changes instead of the working tree (default false).
    #[serde(default)]
    staged: bool,
}

#[derive(Deserialize, JsonSchema)]
struct LogArgs {
    /// Number of commits (default 30).
    limit: Option<usize>,
    /// Only commits that touched this file.
    path: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct PathArgs {
    path: String,
}

#[derive(Deserialize, JsonSchema)]
struct PathsArgs {
    /// Files to act on. Empty means every changed file.
    #[serde(default)]
    paths: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
struct CommitArgs {
    message: String,
    /// Commit every changed tracked file, not only the staged ones. By
    /// default this happens when nothing is staged.
    all: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct CheckoutArgs {
    branch: String,
    /// Create the branch (default false).
    #[serde(default)]
    create: bool,
}

fn text(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

/// `git <verb> -- <paths>`, with `.` standing for every file.
fn path_command(ide: &Ide, verb: &[&str], paths: &[String]) -> Vec<String> {
    let mut args = text(verb);
    args.push("--".to_string());
    args.extend(paths.iter().map(|path| resolve_path(ide, path)));

    if paths.is_empty() {
        args.push(".".to_string());
    }

    args
}

fn change(ide: &mut Ide, args: Vec<String>) -> Result<Value, ToolError> {
    ide.git_change(&args).map(|output| json!({ "output": output.trim() })).map_err(ToolError::failed)
}

fn open_prompt(ide: &mut Ide, mode: PopupMode) {
    ide.popup = Some(Popup::new(mode));
    ide.focus = Focus::Popup;
    ide.request_redraw();
}

/// Shows git output about the current file in the Git tool window.
fn show(ide: &mut Ide, title: &str, args: fn(&str) -> Vec<String>) -> Result<(), ToolError> {
    let path = ide.vcs_target().map_err(ToolError::failed)?;
    let output = ide.git(&args(&path)).map_err(ToolError::failed)?;
    let name = aide_workspace::file_name_of(&path).to_string();
    let body = if output.trim().is_empty() { "No changes".to_string() } else { output };
    ide.vcs_show(&format!("{title} of {name}"), &body);
    Ok(())
}

fn blame_text(output: &str) -> String {
    parse_blame(output).iter().map(|line| format!("{:>5}  {}  {:<16} {}\n", line.line, line.hash, line.author, line.summary)).collect()
}

fn register_reads(registry: &mut Registry<Ide>) {
    let status = ToolSpec::new(
        "vcs.status",
        Level::Read,
        "Re-reads the git repository and returns branch, tracking counts and changed files (paths relative to `root`); `waiting` is the merge or rebase that stopped at a conflict.",
    );
    registry.add_outcome(status, |ide: &mut Ide, _: NoArgs| {
        ide.git(&text(&["rev-parse", "--show-toplevel"])).map_err(ToolError::failed)?;
        let before = ide.vcs.refreshes;
        ide.vcs_refresh();
        let deadline = ide.services.clock.now_ms() + REFRESH_TIMEOUT_MS;
        Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
            let expired = ide.services.clock.now_ms() > deadline;
            (ide.vcs.refreshes != before || expired).then(|| Ok(json!({ "root": ide.vcs.root, "status": ide.vcs.status, "waiting": ide.vcs.operation })))
        })))
    });
    let diff = ToolSpec::new("vcs.diff", Level::Read, "Unified diff of the working tree (or the staged changes) against the last commit.");
    registry.add(diff, |ide: &mut Ide, args: DiffArgs| {
        let path = args.path.map(|path| resolve_path(ide, &path));
        let target = if args.staged { DiffTarget::Staged } else { DiffTarget::Head };
        ide.git(&diff_args(target, DIFF_CONTEXT, path.as_deref())).map_err(ToolError::failed)
    });
    let log = ToolSpec::new("vcs.log", Level::Read, "Recent commits: hash, author, date and subject.");
    registry.add(log, |ide: &mut Ide, args: LogArgs| {
        let path = args.path.map(|path| resolve_path(ide, &path));
        ide.git(&log_args(args.limit.unwrap_or(DEFAULT_LOG_LIMIT), path.as_deref())).map(|output| parse_log(&output)).map_err(ToolError::failed)
    });
    let blame = ToolSpec::new("vcs.blame", Level::Read, "The commit and author that last changed each line of a file.");
    registry.add(blame, |ide: &mut Ide, args: PathArgs| {
        ide.git(&blame_args(&resolve_path(ide, &args.path))).map(|output| parse_blame(&output)).map_err(ToolError::failed)
    });
    let branches = ToolSpec::new("vcs.branches", Level::Read, "Local and remote branches; `current` marks the checked-out one.");
    registry.add(branches, |ide: &mut Ide, _: NoArgs| ide.git(&text(&["branch", "-a"])).map(|output| parse_branches(&output)).map_err(ToolError::failed));
}

fn register_changes(registry: &mut Registry<Ide>) {
    let stage = ToolSpec::new("vcs.stage", Level::Edit, "Stages files for the next commit (`git add`).");
    registry.add(stage, |ide: &mut Ide, args: PathsArgs| change(ide, path_command(ide, &["add"], &args.paths)));
    let unstage = ToolSpec::new("vcs.unstage", Level::Edit, "Removes files from the staging area, keeping their changes.");
    registry.add(unstage, |ide: &mut Ide, args: PathsArgs| change(ide, path_command(ide, &["reset", "-q", "HEAD"], &args.paths)));
    let rollback = ToolSpec::new("vcs.rollback", Level::Edit, "Discards the uncommitted changes of one file, restoring it from the last commit.");
    registry.add(rollback, |ide: &mut Ide, args: PathArgs| rollback_file(ide, &resolve_path(ide, &args.path)));
    let commit = ToolSpec::new("vcs.commit", Level::Execute, "Commits the staged files; when nothing is staged, every changed tracked file.");
    registry
        .add(commit, |ide: &mut Ide, args: CommitArgs| ide.vcs_commit(&args.message, args.all).map(|output| json!({ "output": output.trim() })).map_err(fail));
    let checkout = ToolSpec::new("vcs.checkout", Level::Execute, "Switches to a branch, optionally creating it. Unmodified open files are reloaded.");
    registry.add(checkout, |ide: &mut Ide, args: CheckoutArgs| change(ide, checkout_args(&args.branch, args.create)));
    let init = ToolSpec::new("vcs.init", Level::Execute, "Creates a git repository in the open folder.").command("Git: Create Repository");
    registry.add(init, |ide: &mut Ide, _: NoArgs| change(ide, text(&["init"])));

    let push = "Uploads the branch's commits. A branch that is not on the remote yet is created there and followed from then on.";
    registry.add_outcome(ToolSpec::new("vcs.push", Level::System, push).command("Git: Push"), |ide: &mut Ide, _: NoArgs| {
        super::git_change::wait_for_git(ide, Ide::push_branch)
    });

    for (name, verb, what) in
        [("vcs.fetch", "fetch", "Downloads new commits from the remote."), ("vcs.pull", "pull", "Fetches and merges the upstream branch.")]
    {
        let spec = ToolSpec::new(name, Level::System, what).command(format!("Git: {}", crate::util::capitalized(verb)));
        registry.add_outcome(spec, move |ide: &mut Ide, _: NoArgs| {
            let title = crate::util::capitalized(verb);
            super::git_change::wait_for_git(ide, |ide| ide.start_git(&title, text(&[verb])))
        });
    }
}

fn rollback_file(ide: &mut Ide, path: &str) -> Result<Value, ToolError> {
    let path = ide.workspace_path(path).map_err(ToolError::failed)?;
    ide.restore_paths(&[path]).map(|output| json!({ "output": output.trim() })).map_err(ToolError::failed)
}

fn register_commands(registry: &mut Registry<Ide>) {
    let toggle = ToolSpec::new("window.toggle_git", Level::Edit, "Shows or hides the Git tool window.").command("Toggle Git Tool Window");
    registry.add(toggle, |ide: &mut Ide, _: NoArgs| {
        toggle_tool_window(ide, "git");
        ide.vcs_refresh();
        Ok(())
    });
    let changes =
        ToolSpec::new("vcs.show_changes", Level::Read, "Shows the changed files in the Git tool window and refreshes them.").command("Git: Show Changes");
    registry.add(changes, |ide: &mut Ide, _: NoArgs| {
        ide.dock.show("git");
        ide.show_git_tab(crate::git::GitTab::Changes);
        ide.vcs_refresh();
        Ok(())
    });

    for (name, title, mode) in
        [("vcs.commit_prompt", "Git: Commit...", PopupMode::Commit), ("vcs.checkout_prompt", "Git: Checkout Branch...", PopupMode::Checkout)]
    {
        let spec = ToolSpec::new(name, Level::Edit, format!("Opens the {title} prompt (interactive).")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            open_prompt(ide, mode);
            Ok(())
        });
    }
}

fn register_file_commands(registry: &mut Registry<Ide>) {
    let diff =
        ToolSpec::new("vcs.show_diff", Level::Read, "Shows the uncommitted changes of the current file in the Git tool window.").command("Git: Show Diff");
    registry.add(diff, |ide: &mut Ide, _: NoArgs| show(ide, "Changes", |path| diff_args(DiffTarget::Head, DIFF_CONTEXT, Some(path))));
    let history = ToolSpec::new("vcs.show_history", Level::Read, "Shows the commits of the current file in the Git tool window.").command("Git: Show History");
    registry.add(history, |ide: &mut Ide, _: NoArgs| show(ide, "History", |path| log_args(DEFAULT_LOG_LIMIT, Some(path))));
    let annotate =
        ToolSpec::new("vcs.annotate", Level::Read, "Shows who last changed each line of the current file in the Git tool window.").command("Git: Annotate");
    registry.add(annotate, |ide: &mut Ide, _: NoArgs| {
        let path = ide.vcs_target().map_err(ToolError::failed)?;
        let output = ide.git(&blame_args(&path)).map_err(ToolError::failed)?;
        ide.vcs_show(&format!("Annotations of {}", aide_workspace::file_name_of(&path)), &blame_text(&output));
        Ok(())
    });

    for (name, title, verb) in [("vcs.stage_file", "Git: Stage File", &["add"][..]), ("vcs.unstage_file", "Git: Unstage File", &["reset", "-q", "HEAD"][..])] {
        let spec =
            ToolSpec::new(name, Level::Edit, format!("{title}: acts on the selected row of the Git tool window or the active editor's file.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            let paths = ide.vcs_targets().map_err(ToolError::failed)?;
            change(ide, path_command(ide, verb, &paths))
        });
    }

    let rollback = ToolSpec::new("vcs.rollback_file", Level::Edit, "Discards the uncommitted changes of the current file.").command("Git: Rollback File");
    registry.add(rollback, |ide: &mut Ide, _: NoArgs| {
        let path = ide.vcs_target().map_err(ToolError::failed)?;
        rollback_file(ide, &path)
    });
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("vcs", "Version control with git: status, diff, history, blame, staging, commit and branches.");
    register_reads(registry);
    register_changes(registry);
    register_commands(registry);
    register_file_commands(registry);
}
