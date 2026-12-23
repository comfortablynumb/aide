//! Commands and agent tools for merge conflicts.

use super::workspace::resolve_path;
use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use aide_vcs::Keep;
use serde::{Deserialize, Serialize};

type Action = fn(&mut Ide) -> Result<(), String>;

const COMMANDS: [(&str, &str, Action); 9] = [
    ("merge.next", "Merge: Next Conflict", |ide| ide.go_to_conflict(true)),
    ("merge.previous", "Merge: Previous Conflict", |ide| ide.go_to_conflict(false)),
    ("merge.accept_current", "Merge: Accept Current", |ide| ide.resolve_at_caret(Keep::Current)),
    ("merge.accept_incoming", "Merge: Accept Incoming", |ide| ide.resolve_at_caret(Keep::Incoming)),
    ("merge.accept_both", "Merge: Accept Both", |ide| ide.resolve_at_caret(Keep::Both)),
    ("merge.accept_all_current", "Merge: Accept All Current", |ide| ide.resolve_all_conflicts(Keep::Current)),
    ("merge.accept_all_incoming", "Merge: Accept All Incoming", |ide| ide.resolve_all_conflicts(Keep::Incoming)),
    ("merge.compare", "Merge: Compare Current and Incoming", Ide::compare_conflict_sides),
    ("merge.mark_resolved", "Merge: Mark File as Resolved", Ide::mark_resolved),
];

#[derive(Deserialize, JsonSchema)]
struct FileArgs {
    /// The file (absolute, or relative to the project); the active one by default.
    path: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Version {
    Current,
    Incoming,
    Both,
}

#[derive(Deserialize, JsonSchema)]
struct ResolveArgs {
    /// Which conflict, from 1, as `merge.conflicts` lists them. The later ones move up.
    conflict: usize,
    /// The version to keep.
    keep: Version,
}

#[derive(Serialize)]
struct ConflictInfo {
    /// Its first and last line, the marks included.
    line: usize,
    end_line: usize,
    current_name: String,
    incoming_name: String,
    current: String,
    incoming: String,
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("merge", "Merge conflicts of the active file: list them, keep one version or both, tell git.");

    for (name, title, run) in COMMANDS {
        let description = format!("{title} (of the active file; the accepting ones act on the conflict at the caret).");
        registry.add(ToolSpec::new(name, Level::Edit, description).command(title), move |ide: &mut Ide, _: NoArgs| run(ide).map_err(ToolError::failed));
    }

    let list = "Opens a file and lists its merge conflicts with both versions.";
    registry.add(ToolSpec::new("merge.conflicts", Level::Edit, list), |ide: &mut Ide, args: FileArgs| {
        if let Some(path) = &args.path {
            let path = resolve_path(ide, path);
            ide.open_file(&path).map_err(super::fail)?;
        }

        ide.refresh_conflicts();
        let info = |(conflict, current, incoming): (aide_vcs::Conflict, String, String)| ConflictInfo {
            line: conflict.start + 1,
            end_line: conflict.end + 1,
            current_name: conflict.current,
            incoming_name: conflict.incoming,
            current,
            incoming,
        };
        Ok(ide.conflict_texts().into_iter().map(info).collect::<Vec<_>>())
    });
    let resolve = "Keeps one version, or both, of a conflict of the active file. Save it and use `merge.mark_resolved` when none is left.";
    registry.add(ToolSpec::new("merge.resolve", Level::Edit, resolve), |ide: &mut Ide, args: ResolveArgs| {
        let index = args.conflict.checked_sub(1).ok_or_else(|| ToolError::failed("conflicts are counted from 1"))?;
        let keep = match args.keep {
            Version::Current => Keep::Current,
            Version::Incoming => Keep::Incoming,
            Version::Both => Keep::Both,
        };
        ide.resolve_conflict(index, keep).map_err(ToolError::failed)
    });
}
