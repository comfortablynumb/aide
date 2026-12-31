//! Commands for what the agent changed: looking at it, keeping it and
//! undoing it.

use crate::ide::Ide;
use aide_tools::{Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde_json::{json, Value};

const TIMEOUT_MS: u64 = 30_000;

fn listed(ide: &Ide) -> Value {
    let (root, entries) = ide.agent.changes.listing().map_or((None, &[][..]), |(root, entries)| (Some(root), entries));
    let files: Vec<Value> = entries.iter().map(|entry| json!({ "path": entry.path, "state": entry.unstaged })).collect();
    json!({ "root": root, "files": files })
}

/// Waits until the files were compared again.
fn after_look(ide: &mut Ide) -> Outcome<Ide> {
    ide.agent.changes.stale = true;
    let deadline = ide.services.clock.now_ms() + TIMEOUT_MS;
    Outcome::Wait(Box::new(move |ide: &mut Ide| {
        let done = !ide.agent.changes.is_pending() || !ide.agent.changes.is_watching() || ide.services.clock.now_ms() > deadline;
        done.then(|| Ok(listed(ide)))
    }))
}

fn register_reads(registry: &mut Registry<Ide>) {
    let review = "Shows what the agent changed since it was looked at last, in the Agent tab of the Git tool window; each change can be kept or undone. \
                  Needs a git repository. Edits of the user and of git are not listed.";
    registry.add(ToolSpec::new("agent.review_changes", Level::Read, review).command("Review Agent Changes"), |ide: &mut Ide, _: NoArgs| {
        ide.show_agent_changes();
        Ok(())
    });
    let changes = "The files the agent changed since they were looked at last (added, modified, deleted), compared again first.";
    registry.add_outcome(ToolSpec::new("agent.changes", Level::Read, changes), |ide: &mut Ide, _: NoArgs| Ok(after_look(ide)));
    let refresh =
        ToolSpec::new("agent.refresh_changes", Level::Read, "Compares the files with what they were before the agent.").command("Refresh Agent Changes");
    registry.add_outcome(refresh, |ide: &mut Ide, _: NoArgs| Ok(after_look(ide)));
}

pub fn register(registry: &mut Registry<Ide>) {
    register_reads(registry);
    let keep = "Takes the files selected in the Agent tab of the Git tool window off the list of the agent's changes; the files stay as they are.";
    registry.add(ToolSpec::new("agent.keep_changes", Level::Edit, keep).command("Keep Selected Agent Changes"), |ide: &mut Ide, _: NoArgs| {
        ide.keep_selected_agent_files().map(|files| json!({ "files": files })).map_err(ToolError::failed)
    });
    let keep_all = "Takes every file off the list of the agent's changes; the files stay as they are.";
    registry.add(ToolSpec::new("agent.keep_all_changes", Level::Edit, keep_all).command("Keep All Agent Changes"), |ide: &mut Ide, _: NoArgs| {
        ide.keep_all_agent_files().map(|files| json!({ "files": files })).map_err(ToolError::failed)
    });

    for (name, title, all) in
        [("agent.undo_changes_prompt", "Undo Selected Agent Changes...", false), ("agent.undo_all_changes_prompt", "Undo All Agent Changes...", true)]
    {
        let what = if all { "every file the agent changed" } else { "the files selected in the Agent tab of the Git tool window" };
        let about = format!("Asks before giving {what} the text from before the agent; files it made go to the trash. Enter does it.");
        registry.add(ToolSpec::new(name, Level::Edit, about).command(title), move |ide: &mut Ide, _: NoArgs| {
            ide.prompt_undo_agent_changes(all).map_err(ToolError::failed)
        });
    }
}
