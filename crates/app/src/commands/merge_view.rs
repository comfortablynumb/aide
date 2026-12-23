//! Commands and agent tools of the merge view with three columns.

use crate::ide::Ide;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use aide_vcs::{Chunk, ChunkKind, Taken};
use serde::Deserialize;
use serde_json::{json, Value};

type Action = fn(&mut Ide) -> Result<(), String>;

const COMMANDS: [(&str, &str, Action); 8] = [
    ("merge.open", "Merge: Show in Three Columns", Ide::open_merge),
    ("merge.next_change", "Merge View: Next Conflict", |ide| ide.go_to_merge_change(true)),
    ("merge.previous_change", "Merge View: Previous Conflict", |ide| ide.go_to_merge_change(false)),
    ("merge.take_open_current", "Merge View: Take Current for the Rest", |ide| ide.take_open_merge(Taken::Current)),
    ("merge.take_open_incoming", "Merge View: Take Incoming for the Rest", |ide| ide.take_open_merge(Taken::Incoming)),
    ("merge.edit_as_text", "Merge View: Edit as Text", |ide| ide.merge_to_text().map(|_| ())),
    ("merge.apply", "Merge View: Apply and Mark as Resolved", Ide::finish_merge),
    ("merge.close", "Merge View: Close", |ide| {
        ide.close_merge();
        Ok(())
    }),
];

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Version {
    Current,
    Incoming,
    CurrentThenIncoming,
    IncomingThenCurrent,
    /// The text both sides started from.
    Neither,
}

#[derive(Deserialize, JsonSchema)]
struct TakeArgs {
    /// Number of the change in `merge.view`.
    change: usize,
    take: Version,
}

fn chunk_info(merge: &aide_vcs::Merge3, (index, chunk): (usize, &Chunk)) -> Value {
    let text = |lines: &aide_vcs::Lines, range: &std::ops::Range<usize>| range.clone().map(|line| lines.line(line)).collect::<Vec<_>>().join("\n");
    let kind = match chunk.kind {
        ChunkKind::Conflict => "conflict",
        ChunkKind::Both => "both the same",
        ChunkKind::Current => "current only",
        ChunkKind::Incoming | ChunkKind::Same => "incoming only",
    };
    json!({ "change": index, "kind": kind, "taken": format!("{:?}", chunk.taken), "base": text(&merge.base, &chunk.base),
        "current": text(&merge.current, &chunk.current), "incoming": text(&merge.incoming, &chunk.incoming) })
}

fn view_state(ide: &Ide) -> Result<Value, ToolError> {
    let view = ide.editors.merge.as_ref().ok_or_else(|| ToolError::failed("no file is shown in three columns; use `merge.open`"))?;
    let changes = view.merge.chunks.iter().enumerate().filter(|(_, chunk)| chunk.kind != ChunkKind::Same);
    Ok(json!({ "current": view.names.0, "incoming": view.names.1, "open": view.merge.open(),
        "changes": changes.map(|chunk| chunk_info(&view.merge, chunk)).collect::<Vec<_>>() }))
}

pub fn register(registry: &mut Registry<Ide>) {
    for (name, title, run) in COMMANDS {
        let description = format!("{title} (the active file with conflicts; the current version, the result and the incoming one side by side).");
        registry.add(ToolSpec::new(name, Level::Edit, description).command(title), move |ide: &mut Ide, _: NoArgs| run(ide).map_err(ToolError::failed));
    }

    let state = "The merge view: every passage that was changed since the common version, by whom, both texts, and what the result takes.";
    registry.add(ToolSpec::new("merge.view", Level::Read, state), |ide: &mut Ide, _: NoArgs| view_state(ide));
    let take = "Decides what the result of the merge view takes for one change; `merge.apply` then saves the file and marks it as resolved.";
    registry.add(ToolSpec::new("merge.take", Level::Edit, take), |ide: &mut Ide, args: TakeArgs| {
        let taken = match args.take {
            Version::Current => Taken::Current,
            Version::Incoming => Taken::Incoming,
            Version::CurrentThenIncoming => Taken::CurrentIncoming,
            Version::IncomingThenCurrent => Taken::IncomingCurrent,
            Version::Neither => Taken::Base,
        };
        ide.take_merge(args.change, taken).map_err(ToolError::failed)
    });
}
