//! Commands on a commit of the Log tab, and those of the plan of an
//! interactive rebase.

use super::fail;
use super::git_change::wait_for_git;
use crate::git::GitPick;
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolSpec};
use aide_vcs::{Step, TagUse};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct CommitArgs {
    /// The commit; the one selected in the Log tab by default.
    commit: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct NewBranchArgs {
    name: String,
    /// The commit it starts at.
    commit: String,
}

#[derive(Deserialize, JsonSchema)]
struct LogArgs {
    /// A branch, or `All branches`; the current branch when it is empty.
    #[serde(default)]
    branch: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum StepName {
    Pick,
    Reword,
    Squash,
    Fixup,
    Drop,
}

#[derive(Deserialize, JsonSchema)]
struct PlannedArgs {
    /// The hash as `vcs.window_state` gives it in `plan`.
    commit: String,
    step: StepName,
    /// The whole new message, for `reword`.
    message: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct PlanArgs {
    /// Every commit of the plan, in the order they are to be applied.
    commits: Vec<PlannedArgs>,
}

fn step_of(name: StepName) -> Step {
    match name {
        StepName::Pick => Step::Pick,
        StepName::Reword => Step::Reword,
        StepName::Squash => Step::Squash,
        StepName::Fixup => Step::Fixup,
        StepName::Drop => Step::Drop,
    }
}

type OnCommit = fn(&mut Ide, &str) -> Result<(), String>;
type Action = fn(&mut Ide) -> Result<(), String>;

fn register_commits(registry: &mut Registry<Ide>) {
    let commits: [(&str, &str, &str, OnCommit); 2] = [
        ("vcs.cherry_pick", "Git: Cherry-Pick Selected Commit", "Puts what a commit of any branch changed on top of the current branch.", Ide::cherry_pick),
        ("vcs.revert", "Git: Revert Selected Commit", "Adds a commit that undoes another one.", Ide::revert_commit),
    ];

    for (name, title, what, run) in commits {
        let what = format!("{what} At a conflict it stops: resolve the files, then `vcs.continue` or `vcs.abort`.");
        registry.add_outcome(ToolSpec::new(name, Level::Execute, what).command(title), move |ide: &mut Ide, args: CommitArgs| {
            let hash = ide.commit_of(args.commit).map_err(fail)?;
            wait_for_git(ide, |ide| run(ide, &hash))
        });
    }

    let ask = "Asks for the name of a new branch that starts at a commit (interactive).";
    let spec = ToolSpec::new("vcs.branch_from_commit", Level::Edit, ask).command("Git: New Branch from Selected Commit...");
    registry.add(spec, |ide: &mut Ide, args: CommitArgs| ide.ask_branch_at(args.commit).map_err(fail));
    let branch = "Creates a branch at a commit and switches to it.";
    registry.add(ToolSpec::new("vcs.create_branch", Level::Execute, branch), |ide: &mut Ide, args: NewBranchArgs| {
        ide.branch_at(&args.name, &args.commit).map_err(fail)
    });
    let copy = ToolSpec::new("vcs.copy_hash", Level::Read, "Copies the full hash of the selected commit.").command("Git: Copy Commit Hash");
    registry.add(copy, |ide: &mut Ide, _: NoArgs| ide.copy_commit_hash().map_err(fail));
    let choose = "Asks which branch the Log tab shows (interactive).";
    registry.add(ToolSpec::new("vcs.log_prompt", Level::Read, choose).command("Git: Show Log of Branch..."), |ide: &mut Ide, _: NoArgs| {
        ide.open_log_pick().map_err(fail)
    });
    registry.add(ToolSpec::new("vcs.show_log_of", Level::Read, "Shows the commits of a branch in the Log tab."), |ide: &mut Ide, args: LogArgs| {
        ide.choose_git_pick(crate::git::GitPick::Log, &args.branch).map_err(fail)
    });
}

fn register_plan(registry: &mut Registry<Ide>) {
    let plan = "Plans an interactive rebase of the commits from one of the current branch to the last: the Log tab lists them, the oldest first, to pick, \
                reword, squash, fixup, drop or move. `vcs.window_state` has the `plan`; nothing changes before `vcs.rebase_start`.";
    let spec = ToolSpec::new("vcs.rebase_plan", Level::Edit, plan).command("Git: Interactive Rebase from Selected Commit...");
    registry.add(spec, |ide: &mut Ide, args: CommitArgs| {
        let hash = ide.commit_of(args.commit).map_err(fail)?;
        ide.plan_rebase(&hash).map_err(fail)
    });
    let set = "Sets the whole plan of the interactive rebase: every commit in its new order with what becomes of it.";
    registry.add(ToolSpec::new("vcs.rebase_set", Level::Edit, set), |ide: &mut Ide, args: PlanArgs| {
        ide.set_plan(args.commits.into_iter().map(|planned| (planned.commit, step_of(planned.step), planned.message)).collect()).map_err(fail)
    });
    let actions: [(&str, &str, Action); 8] = [
        ("vcs.rebase_pick", "Git: Rebase Plan: Pick", |ide| ide.plan_step(Step::Pick)),
        ("vcs.rebase_reword", "Git: Rebase Plan: Reword...", |ide| ide.plan_step(Step::Reword)),
        ("vcs.rebase_squash", "Git: Rebase Plan: Squash into the One Before", |ide| ide.plan_step(Step::Squash)),
        ("vcs.rebase_fixup", "Git: Rebase Plan: Fixup into the One Before", |ide| ide.plan_step(Step::Fixup)),
        ("vcs.rebase_drop", "Git: Rebase Plan: Drop", |ide| ide.plan_step(Step::Drop)),
        ("vcs.rebase_up", "Git: Rebase Plan: Move Up", |ide| ide.plan_shift(-1)),
        ("vcs.rebase_down", "Git: Rebase Plan: Move Down", |ide| ide.plan_shift(1)),
        ("vcs.rebase_cancel", "Git: Rebase Plan: Cancel", |ide| {
            ide.cancel_plan();
            Ok(())
        }),
    ];

    for (name, title, run) in actions {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title} (acts on the commit selected in the plan).")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| run(ide).map_err(fail));
    }

    let start = "Carries the planned rebase out; uncommitted changes are put aside and brought back. At a conflict it stops: resolve the files, then \
                 `vcs.continue`, `vcs.skip` or `vcs.abort`.";
    registry.add_outcome(ToolSpec::new("vcs.rebase_start", Level::Execute, start).command("Git: Start Planned Rebase"), |ide: &mut Ide, _: NoArgs| {
        wait_for_git(ide, Ide::run_plan)
    });
}

#[derive(Deserialize, JsonSchema)]
struct NewTagArgs {
    name: String,
    /// Kept with the tag, together with who made it and when; without one the tag is only a name.
    #[serde(default)]
    message: String,
    /// The commit; the last one of the current branch by default.
    commit: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TagArgs {
    name: String,
    /// Acts on the remote instead of this repository.
    #[serde(default)]
    remote: bool,
}

#[derive(Deserialize, JsonSchema)]
struct PushTagArgs {
    /// The tag. Left out, the list of tags opens.
    name: Option<String>,
}

fn register_tags(registry: &mut Registry<Ide>) {
    registry
        .add(ToolSpec::new("vcs.tags", Level::Read, "The tags with date and message, the newest first."), |ide: &mut Ide, _: NoArgs| ide.tags().map_err(fail));
    let ask = "Asks for the name of a tag at a commit (interactive).";
    registry.add(ToolSpec::new("vcs.new_tag", Level::Edit, ask).command("Git: New Tag at Selected Commit..."), |ide: &mut Ide, args: CommitArgs| {
        ide.ask_tag_at(args.commit).map_err(fail)
    });
    let create = "Creates a tag at a commit. It stays in this repository until `vcs.push_tag`.";
    registry.add(ToolSpec::new("vcs.create_tag", Level::Execute, create), |ide: &mut Ide, args: NewTagArgs| {
        ide.create_tag(args.name.trim(), args.message.trim(), args.commit.as_deref().unwrap_or("HEAD")).map_err(fail)
    });
    let push = "Sends a tag to the remote, in the background. Without `name` the list of tags opens.";
    registry.add(ToolSpec::new("vcs.push_tag", Level::Execute, push).command("Git: Push Tag..."), |ide: &mut Ide, args: PushTagArgs| {
        match args.name {
            Some(name) => ide.use_tag(TagUse::Push, &name),
            None => ide.open_git_pick(GitPick::Tag(TagUse::Push)),
        }
        .map_err(fail)
    });
    let delete = "Deletes a tag here, or on the remote with `remote`. The commit stays.";
    registry.add_outcome(ToolSpec::new("vcs.delete_tag", Level::Execute, delete), |ide: &mut Ide, args: TagArgs| {
        let how = if args.remote { TagUse::DeleteRemote } else { TagUse::Delete };
        wait_for_git(ide, |ide| ide.use_tag(how, &args.name))
    });
    let picks = [
        ("vcs.show_tag", "Git: Show Log of Tag...", TagUse::Show),
        ("vcs.delete_tag_prompt", "Git: Delete Tag...", TagUse::Delete),
        ("vcs.delete_remote_tag_prompt", "Git: Delete Tag on the Remote...", TagUse::DeleteRemote),
    ];

    for (name, title, how) in picks {
        let spec = ToolSpec::new(name, Level::Edit, format!("{title} (opens the list of tags).")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| ide.open_git_pick(GitPick::Tag(how)).map_err(fail));
    }
}

pub fn register(registry: &mut Registry<Ide>) {
    register_commits(registry);
    register_plan(registry);
    register_tags(registry);
    let side = "Switches the diff of the Git tool window between one column and the two versions side by side.";
    registry.add(ToolSpec::new("vcs.toggle_side_by_side", Level::Read, side).command("Git: Show Diff Side by Side"), |ide: &mut Ide, _: NoArgs| {
        ide.toggle_git_sides().map(|side_by_side| serde_json::json!({ "side_by_side": side_by_side })).map_err(fail)
    });
}
