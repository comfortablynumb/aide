//! Git commands on one change of a file, and on the repository as a
//! whole: amend, stash, merge, rebase, and what a conflict stopped.

use super::fail;
use crate::git::GitPick;
use crate::ide::Ide;
use crate::popup::PopupMode;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use aide_vcs::StashUse;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct ShownArgs {
    /// Number of the change in the diff of `vcs.window_state`, from 1.
    change: usize,
}

#[derive(Deserialize, JsonSchema)]
struct AmendArgs {
    /// The new message; the commit keeps its own by default.
    message: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct BranchArgs {
    branch: String,
}

#[derive(Deserialize, JsonSchema)]
struct StashArgs {
    /// What the stash is called in the list.
    #[serde(default)]
    message: String,
}

#[derive(Deserialize, JsonSchema)]
struct StashIndex {
    /// Number in `vcs.stashes`; 0, the newest, by default.
    #[serde(default)]
    index: usize,
}

/// Starts something of git's in the background; the answer comes when it
/// ended.
pub(super) fn wait_for_git(ide: &mut Ide, start: impl FnOnce(&mut Ide) -> Result<(), String>) -> Result<Outcome<Ide>, ToolError> {
    let before = ide.vcs.ui.job.done;
    start(ide).map_err(fail)?;
    Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
        let job = &ide.vcs.ui.job;
        let result = job.result.clone().filter(|_| job.done != before)?;
        Some(result.map(|output| json!({ "output": output.trim() })).map_err(ToolError::failed))
    })))
}

type Action = fn(&mut Ide) -> Result<(), String>;

fn register_actions(registry: &mut Registry<Ide>, actions: &[(&str, &str, &str, Action)]) {
    for (name, title, what, action) in actions {
        let action = *action;
        registry.add(ToolSpec::new(*name, Level::Edit, *what).command(*title), move |ide: &mut Ide, _: NoArgs| action(ide).map_err(fail));
    }
}

fn register_parts(registry: &mut Registry<Ide>) {
    register_actions(
        registry,
        &[
            (
                "vcs.rollback_change",
                "Git: Roll Back Change",
                "Gives the changed passage at the caret the text of the last commit; Undo brings the change back.",
                Ide::rollback_change_at_caret,
            ),
            ("vcs.stage_change", "Git: Stage Change", "Puts only the changed passage at the caret into the next commit.", |ide| {
                ide.stage_change_at_caret(true)
            }),
            ("vcs.unstage_change", "Git: Unstage Change", "Takes the changed passage at the caret out of the next commit; the file stays as it is.", |ide| {
                ide.stage_change_at_caret(false)
            }),
            ("nav.next_change", "Go to Next Change", "Moves the caret to the next passage changed since the last commit.", |ide| ide.go_to_change(true)),
            ("nav.previous_change", "Go to Previous Change", "Moves the caret to the passage before that was changed since the last commit.", |ide| {
                ide.go_to_change(false)
            }),
        ],
    );
    let toggle = "Stages one change of the diff shown in the Git tool window, or takes it out of the next commit.";
    registry.add(ToolSpec::new("vcs.toggle_shown_change", Level::Edit, toggle), |ide: &mut Ide, args: ShownArgs| {
        ide.toggle_shown_change(args.change.saturating_sub(1)).map_err(fail)
    });
    let rollback = "Undoes one change of the diff shown in the Git tool window, on disk and in the open tab.";
    registry.add(ToolSpec::new("vcs.rollback_shown_change", Level::Edit, rollback), |ide: &mut Ide, args: ShownArgs| {
        ide.rollback_shown_change(args.change.saturating_sub(1)).map_err(fail)
    });
}

fn register_commits(registry: &mut Registry<Ide>) {
    let amend = "Puts the staged files into the last commit and, if given, changes its message.";
    registry.add(ToolSpec::new("vcs.amend", Level::Execute, amend), |ide: &mut Ide, args: AmendArgs| {
        ide.vcs_amend(args.message.as_deref()).map(|output| json!({ "output": output.trim() })).map_err(fail)
    });
    let toggle = "Makes the Commit button of the Git tool window change the last commit, whose message is then the one to edit, or commit anew again.";
    registry.add(ToolSpec::new("vcs.toggle_amend", Level::Edit, toggle).command("Git: Amend Last Commit"), |ide: &mut Ide, _: NoArgs| {
        ide.toggle_amend().map(|amend| json!({ "amend": amend })).map_err(fail)
    });
}

fn register_branches(registry: &mut Registry<Ide>) {
    let merge = "Merges a branch into the current one. At a conflict it stops: resolve the files, then `vcs.continue` or `vcs.abort`.";
    registry.add_outcome(ToolSpec::new("vcs.merge", Level::Execute, merge), |ide: &mut Ide, args: BranchArgs| {
        wait_for_git(ide, |ide| ide.merge_branch(&args.branch))
    });
    let rebase = "Puts the commits of the current branch on top of another. At a conflict it stops: resolve the files, then `vcs.continue`, `vcs.skip` or \
                  `vcs.abort`.";
    registry.add_outcome(ToolSpec::new("vcs.rebase", Level::Execute, rebase), |ide: &mut Ide, args: BranchArgs| {
        wait_for_git(ide, |ide| ide.rebase_onto(&args.branch))
    });
    let steps: [(&str, &str, &str, Action); 3] = [
        (
            "vcs.continue",
            "Git: Continue Merge or Rebase",
            "Goes on with the merge or rebase that stopped at a conflict, once every file is resolved.",
            Ide::continue_git,
        ),
        ("vcs.skip", "Git: Skip This Commit of the Rebase", "Leaves out the commit a rebase stopped at and goes on with the next.", Ide::skip_git),
        ("vcs.abort", "", "Gives a stopped merge or rebase up: files and branch are as they were before it.", Ide::abort_git),
    ];

    for (name, title, what, action) in steps {
        let spec = ToolSpec::new(name, Level::Execute, what);
        let spec = if title.is_empty() { spec } else { spec.command(title) };
        registry.add_outcome(spec, move |ide: &mut Ide, _: NoArgs| wait_for_git(ide, action));
    }

    register_actions(
        registry,
        &[
            ("vcs.merge_prompt", "Git: Merge Branch...", "Lists the branches to merge into the current one.", |ide| ide.open_git_pick(GitPick::Merge)),
            ("vcs.rebase_prompt", "Git: Rebase onto Branch...", "Lists the branches to rebase the current one onto.", |ide| ide.open_git_pick(GitPick::Rebase)),
            ("vcs.abort_prompt", "Git: Abort Merge or Rebase...", "Asks before giving a stopped merge or rebase up.", Ide::prompt_abort),
        ],
    );
}

fn register_stashes(registry: &mut Registry<Ide>) {
    let list = ToolSpec::new("vcs.stashes", Level::Read, "The changes put aside with `git stash`, the newest first: index, age and message.");
    registry.add(list, |ide: &mut Ide, _: NoArgs| ide.stashes().map_err(fail));
    let stash = "Puts the uncommitted changes of tracked files aside (`git stash`); unsaved files are saved first. Unversioned files stay.";
    registry.add_outcome(ToolSpec::new("vcs.stash", Level::Execute, stash), |ide: &mut Ide, args: StashArgs| {
        wait_for_git(ide, |ide| ide.stash_changes(&args.message))
    });

    for (name, how, what) in [
        ("vcs.stash_pop", StashUse::Pop, "Brings stashed changes back and forgets the stash; it is kept when there is a conflict."),
        ("vcs.stash_apply", StashUse::Apply, "Brings stashed changes back and keeps the stash."),
        ("vcs.stash_drop", StashUse::Drop, "Deletes a stash; its changes are lost."),
    ] {
        registry.add_outcome(ToolSpec::new(name, Level::Execute, what), move |ide: &mut Ide, args: StashIndex| {
            wait_for_git(ide, |ide| ide.use_stash(how, args.index))
        });
    }

    register_actions(
        registry,
        &[
            ("vcs.stash_prompt", "Git: Stash Changes...", "Asks for a name, then puts the uncommitted changes aside.", |ide| {
                ide.open_git_popup(PopupMode::Stash);
                Ok(())
            }),
            ("vcs.unstash_prompt", "Git: Unstash Changes...", "Lists the stashes; the chosen one is brought back and forgotten.", |ide| {
                ide.open_git_pick(GitPick::Stash(StashUse::Pop))
            }),
            ("vcs.stash_apply_prompt", "Git: Apply Stash...", "Lists the stashes; the chosen one is brought back and kept.", |ide| {
                ide.open_git_pick(GitPick::Stash(StashUse::Apply))
            }),
            ("vcs.stash_drop_prompt", "Git: Drop Stash...", "Lists the stashes; the chosen one is deleted after a question.", |ide| {
                ide.open_git_pick(GitPick::Stash(StashUse::Drop))
            }),
        ],
    );
}

pub fn register(registry: &mut Registry<Ide>) {
    register_parts(registry);
    register_commits(registry);
    register_branches(registry);
    register_stashes(registry);
}
