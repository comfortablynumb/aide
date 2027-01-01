//! The tools of developer mode (`aide --dev`): timings, memory and
//! benchmarks, for whoever works on AIDE itself.

use crate::dev::{BenchAction, Mark, Timing};
use crate::ide::Ide;
use aide_text::RopeExt;
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct TimingsArgs {
    /// Only timers whose name starts with this, e.g. `frame.` or `tool.`.
    prefix: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct BenchArgs {
    action: BenchAction,
    /// How many events to feed, one per frame (default 200).
    count: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct FocusArgs {
    /// Whether AIDE is the program in front.
    in_front: bool,
}

#[derive(Serialize)]
struct DocumentMemory {
    path: Option<String>,
    text_bytes: usize,
    lines: usize,
    /// Whether a syntax tree is kept (about 30 times the text in memory).
    syntax_tree: bool,
}

#[derive(Serialize)]
struct Memory {
    process_mb: Option<u64>,
    startup: Vec<Mark>,
    documents: Vec<DocumentMemory>,
    indexed_files: usize,
    index_path_bytes: usize,
    scene: serde_json::Value,
    lines_kept: serde_json::Value,
}

const BENCH_TIMEOUT_MS: u64 = 120_000;

fn memory(ide: &Ide) -> Memory {
    let document = |document: &aide_editor::Document| DocumentMemory {
        path: document.path.clone(),
        text_bytes: document.rope().len_bytes(),
        lines: document.rope().line_count(),
        syntax_tree: document.tree().is_some(),
    };
    let index = ide.workspace.as_ref().map(|workspace| &workspace.index);
    Memory {
        process_mb: ide.services.system.memory_bytes().map(|bytes| bytes / (1024 * 1024)),
        startup: ide.os.dev.marks().to_vec(),
        documents: ide.editors.documents().map(document).collect(),
        indexed_files: index.map_or(0, |index| index.len()),
        index_path_bytes: index.map_or(0, |index| index.path_bytes()),
        scene: json!({ "rects": ide.scene.rects.len(), "texts": ide.scene.texts.len(), "hits": ide.scene.hits.len(), "nodes": ide.scene.nodes.len() }),
        lines_kept: json!({ "run_output": ide.run.output.len(), "debug_console": ide.debug.console.len(), "terminal": ide.terminal_lines().len() }),
    }
}

fn timings(ide: &Ide, prefix: Option<&str>) -> Vec<Timing> {
    ide.os.dev.timings(prefix.unwrap_or_default())
}

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("dev", "Developer mode (aide --dev): timings of the hot paths, memory, and benchmarks through the real frame loop.");
    let list = "Timers in microseconds (count, mean, p50, p95, p99, max, last): frame.build, frame.render, frame.paint, tick, input.*, \
                latency.input_to_frame, edit, parse.background, search.project, tool.*. Slowest total first.";
    registry.add(ToolSpec::new("dev.timings", Level::Read, list), |ide: &mut Ide, args: TimingsArgs| Ok(timings(ide, args.prefix.as_deref())));
    registry.add(ToolSpec::new("dev.reset_timings", Level::Edit, "Forgets every timer sample."), |ide: &mut Ide, _: NoArgs| {
        ide.os.dev.reset();
        Ok(())
    });
    let memory_text = "Memory of the process, the start-up stages with the memory at each, and the sizes of what the IDE keeps.";
    registry.add(ToolSpec::new("dev.memory", Level::Read, memory_text), |ide: &mut Ide, _: NoArgs| Ok(memory(ide)));
    let focus = "Tells the IDE that its window came to the front or left it, as the system does: without a window there is none to tell. \
                 What happens while it is not in front is shown as notifications.";
    registry.add(ToolSpec::new("dev.focus", Level::Edit, focus), |ide: &mut Ide, args: FocusArgs| {
        ide.handle_input(aide_ui::InputEvent::Focus(args.in_front));
        Ok(())
    });
    let bench = "Feeds input events through the real input path, one per frame (type, scroll, caret_down, mouse_move), and returns the timers \
                 of that run: latency.input_to_frame is what the user feels. Resets the timers first. Typing changes the active editor's text.";
    registry.add_outcome(ToolSpec::new("dev.bench", Level::Edit, bench), |ide: &mut Ide, args: BenchArgs| {
        ide.start_bench(args.action, args.count.unwrap_or(200));
        let deadline = ide.services.clock.now_ms() + BENCH_TIMEOUT_MS;
        Ok(Outcome::Wait(Box::new(move |ide: &mut Ide| {
            let expired = ide.services.clock.now_ms() > deadline;

            match (ide.os.dev.bench_running(), expired) {
                (true, false) => None,
                (true, true) => Some(Err(ToolError::Timeout("the benchmark did not finish: no frames are being drawn".into()))),
                (false, _) => Some(Ok(json!(timings(ide, None)))),
            }
        })))
    });
}
