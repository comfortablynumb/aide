//! Commands of the Git tool window: its tree of changes, the diff
//! beside it, the commit message and the log.

use super::{fail, resolve_path};
use crate::git::GitTab;
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

/// Lines of the diff a tool answer carries at most.
const STATE_LINES: usize = 400;

#[derive(Deserialize, JsonSchema)]
struct ChangeArgs {
    /// A changed file: a full path, or one from the open folder.
    path: String,
}

#[derive(Deserialize, JsonSchema)]
struct MessageArgs {
    message: String,
}

fn diff_text(ide: &Ide) -> Vec<String> {
    let mark = |kind: aide_vcs::LineKind| match kind {
        aide_vcs::LineKind::Added => '+',
        aide_vcs::LineKind::Removed => '-',
        aide_vcs::LineKind::Hunk => '@',
        aide_vcs::LineKind::Same => ' ',
    };
    ide.vcs.ui.diff.rows.iter().take(STATE_LINES).map(|row| format!("{}{}", mark(row.kind), row.text)).collect()
}

fn window_state(ide: &Ide) -> Value {
    let ui = &ide.vcs.ui;
    let row = |row: &aide_vcs::ChangeRow| {
        let check = ["off", "mixed", "on"][row.check as usize];
        json!({ "key": row.key, "label": row.label, "depth": row.depth, "staged": check, "state": row.state, "files": row.count,
            "expanded": row.expanded, "selected": ui.selected.as_deref() == Some(row.key.as_str()) })
    };
    let changes: Vec<Value> = ui.diff.starts.iter().enumerate().map(|(index, line)| json!({ "line": line, "staged": ui.diff.staged.get(index) })).collect();
    json!({
        "tab": ui.tab,
        "rows": ide.git_rows().iter().map(row).collect::<Vec<_>>(),
        "message": ui.message.as_str(),
        "drafting": ui.draft.is_running(),
        "amend": ui.amend.is_some(),
        "running": ui.job.running,
        "waiting": ide.vcs.operation,
        "diff": { "path": ui.diff.path, "added": ui.diff.added, "removed": ui.diff.removed, "note": ui.diff.note, "whole_file": ui.whole_file,
            "changes": changes, "lines": diff_text(ide) },
        "side_by_side": ide.git_side_by_side(),
        "plan": ui.planning.as_ref().map(|planning| &planning.plan.commits),
        "log": { "of": ui.log.of.title(), "commits": ui.log.commits.len(), "selected": ui.log.commits.get(ui.log.selected), "lines": ui.log.lines.len() },
    })
}

/// Selects the changed file `path` in the tree, opening what hides it.
fn select_change(ide: &mut Ide, path: &str) -> Result<Value, ToolError> {
    let root = ide.vcs.root.clone().ok_or_else(|| ToolError::failed("this folder is not in a git repository"))?;
    let full = resolve_path(ide, path);
    let inside = full.strip_prefix(&root).map(|rest| rest.trim_start_matches('/').to_string()).unwrap_or_else(|| path.to_string());

    if !ide.vcs.status.entries.iter().any(|entry| entry.path == inside) {
        return Err(ToolError::failed(format!("{inside} has no uncommitted change")));
    }

    ide.vcs.ui.collapsed.retain(|key| !key.starts_with("group:") && !key.rsplit(':').next().is_some_and(|folder| inside.starts_with(folder)));
    ide.dock.show("git");
    ide.show_git_tab(GitTab::Changes);
    ide.select_git_row(&format!("file:{inside}"));
    Ok(json!({ "selected": inside }))
}

fn register_reads(registry: &mut Registry<Ide>) {
    let state = "The Git tool window: its tab, the rows of the tree of changes (key, depth, staged off/mixed/on, state, selected), the commit \
                 message being typed, the diff of the selected file against the last commit (first 400 lines, each starting with space, +, - or @; `changes` \
                 has the row each change starts at, from 0, and whether it is staged) \
                 and the log. The diff is read in the background while the window shows: call again if `diff.path` is not the selected file yet.";
    registry.add(ToolSpec::new("vcs.window_state", Level::Read, state), |ide: &mut Ide, _: NoArgs| Ok(window_state(ide)));
    let refresh = ToolSpec::new("vcs.refresh", Level::Read, "Reads the repository again: changed files, branch, the diff shown.").command("Git: Refresh");
    registry.add(refresh, |ide: &mut Ide, _: NoArgs| {
        ide.vcs_refresh();
        Ok(())
    });
    let log = ToolSpec::new("vcs.show_log", Level::Read, "Shows the Log tab of the Git tool window: the commits, and what the selected one changed.")
        .command("Git: Show Log");
    registry.add(log, |ide: &mut Ide, _: NoArgs| {
        ide.dock.show("git");
        ide.show_git_tab(GitTab::Log);
        Ok(())
    });
    let select = "Selects a changed file in the tree of the Git tool window, which shows its diff on the right.";
    registry.add(ToolSpec::new("vcs.select_change", Level::Read, select), |ide: &mut Ide, args: ChangeArgs| select_change(ide, &args.path));
}

fn register_diff(registry: &mut Registry<Ide>) {
    for (name, title, forward) in [("vcs.next_change", "Git: Next Change", true), ("vcs.previous_change", "Git: Previous Change", false)] {
        let spec = ToolSpec::new(name, Level::Read, format!("{title}: scrolls the diff of the Git tool window to that group of changed lines.")).command(title);
        registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
            ide.git_next_change(forward);
            Ok(())
        });
    }

    let whole = "Switches the diff of the Git tool window between the changed lines with three lines around them and the whole file.";
    registry.add(ToolSpec::new("vcs.toggle_whole_file", Level::Read, whole).command("Git: Show Whole File in Diff"), |ide: &mut Ide, _: NoArgs| {
        ide.vcs.ui.whole_file = !ide.vcs.ui.whole_file;
        ide.vcs.ui.content_scroll = 0;
        ide.vcs.ui.stale = true;
        Ok(json!({ "whole_file": ide.vcs.ui.whole_file }))
    });
    let open = ToolSpec::new("vcs.open_change", Level::Read, "Opens the file selected in the Git tool window in the editor.").command("Git: Jump to Source");
    registry.add(open, |ide: &mut Ide, _: NoArgs| ide.open_git_change().map_err(fail));
}

fn register_changes(registry: &mut Registry<Ide>) {
    let toggle = "Stages the files of the row selected in the Git tool window (a file, a folder or a group), or takes them out of the next \
                  commit when all of them are staged.";
    registry.add(ToolSpec::new("vcs.toggle_staged", Level::Edit, toggle).command("Git: Stage or Unstage Selected"), |ide: &mut Ide, _: NoArgs| {
        let key = ide.vcs.ui.selected.clone().ok_or_else(|| ToolError::failed("no change is selected"))?;
        ide.toggle_git_check(&key).map_err(fail)
    });
    let rollback = "Asks before discarding the uncommitted changes of the files selected in the Git tool window (or of the current file): Enter \
                    restores them from the last commit. New files are only taken out of the next commit; unversioned files are left alone.";
    registry.add(ToolSpec::new("vcs.rollback_prompt", Level::Edit, rollback).command("Git: Rollback..."), |ide: &mut Ide, _: NoArgs| {
        ide.prompt_rollback().map_err(fail)
    });
    let message = ToolSpec::new("vcs.set_commit_message", Level::Edit, "Puts text into the commit message field of the Git tool window.");
    registry.add(message, |ide: &mut Ide, args: MessageArgs| {
        ide.vcs.ui.message = args.message.into();
        Ok(())
    });
    let draft = "Has a coding agent write a commit message from the staged changes (all changes of tracked files when nothing is staged) into the \
                 message field, to be edited; a text already there tells it what to say. Never commits. While one is being written, this stops it.";
    registry.add(ToolSpec::new("vcs.draft_message", Level::Execute, draft).command("Git: Draft Commit Message with Agent"), |ide: &mut Ide, _: NoArgs| {
        ide.draft_commit_message().map_err(fail)
    });
    let commit = "Commits with the message typed in the Git tool window: the staged files, or every changed tracked file when nothing is staged.";
    registry.add(ToolSpec::new("vcs.commit_typed", Level::Execute, commit).command("Git: Commit Typed Message"), |ide: &mut Ide, _: NoArgs| {
        ide.commit_typed().map_err(fail)
    });
}

/// The path from the root of the repository; a folder ends in a slash.
fn path_to_ignore(ide: &Ide, path: &str) -> Option<String> {
    let full = resolve_path(ide, path.trim_end_matches('/'));
    let inside = full.strip_prefix(ide.vcs.root.as_deref()?)?.strip_prefix('/')?;
    Some(if ide.is_folder(&full) { format!("{inside}/") } else { inside.to_string() })
}

fn register_ignore(registry: &mut Registry<Ide>) {
    let selected = "Adds the unversioned file or folder selected in the Git tool window to the .gitignore of the repository.";
    registry.add(ToolSpec::new("vcs.ignore_selected", Level::Edit, selected).command("Git: Add Selected to .gitignore"), |ide: &mut Ide, _: NoArgs| {
        ide.ignore_selected().map_err(fail)
    });
    let ignore = "Adds an unversioned file or folder to the .gitignore of the repository; returns the line added.";
    registry.add(ToolSpec::new("vcs.ignore", Level::Edit, ignore), |ide: &mut Ide, args: ChangeArgs| {
        let path = path_to_ignore(ide, &args.path).ok_or_else(|| ToolError::failed("that path is not in the git repository"))?;
        ide.ignore_path(&path).map_err(fail)
    });
}

pub fn register(registry: &mut Registry<Ide>) {
    register_reads(registry);
    register_diff(registry);
    register_changes(registry);
    register_ignore(registry);
}
