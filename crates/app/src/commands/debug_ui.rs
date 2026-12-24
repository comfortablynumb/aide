//! Commands and tools of the Debug tool window: its toolbar, its tree's
//! menu, and what agents use to read and drive it.

use super::resolve_path;
use crate::debug::{DebugView, Exceptions, TreeKind, TreeLine};
use crate::ide::Ide;
use crate::popup::PopupMode;
use aide_tools::{JsonSchema, Level, NoArgs, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn register(registry: &mut Registry<Ide>) {
    register_toolbar(registry);
    register_tree_commands(registry);
    register_tree_tools(registry);
    register_thread_tools(registry);
    register_attach(registry);
    super::debug_low::register(registry);
}

#[derive(Deserialize, JsonSchema)]
struct AttachArgs {
    /// Id from `debug.processes`. Left out, the list of running programs opens.
    pid: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct ExceptionArgs {
    /// `uncaught`, `all` or `off`. Left out, it goes to the next of them.
    stop_at: Option<String>,
}

/// Debugging a running program, and stopping at panics.
fn register_attach(registry: &mut Registry<Ide>) {
    let list = ToolSpec::new("debug.processes", Level::Read, "The running programs the debugger can attach to: id, name and program file.");
    registry.add(list, |ide: &mut Ide, _: NoArgs| Ok(ide.attachable()));
    let attach = "Debugs a program that runs already. Stopping the debugger lets it run on. Does not wait.";
    registry.add(ToolSpec::new("debug.attach", Level::Execute, attach).command("Attach to Process..."), |ide: &mut Ide, args: AttachArgs| {
        ide.request_redraw();

        match args.pid {
            Some(pid) => ide.attach_to(pid).map_err(ToolError::failed),
            None => {
                ide.choose_process();
                Ok(())
            }
        }
    });
    let exceptions = "Chooses when panics and exceptions stop the debugged program: `uncaught`, `all` or `off`. Returns the choice.";
    let spec = ToolSpec::new("debug.exceptions", Level::Edit, exceptions).command("Stop at Panics and Exceptions: Next Choice");
    registry.add(spec, |ide: &mut Ide, args: ExceptionArgs| {
        let result = match args.stop_at {
            Some(name) => Exceptions::named(&name).ok_or_else(|| format!("`{name}` is not uncaught, all or off")).and_then(|choice| ide.set_exceptions(choice)),
            None => ide.step_exceptions(true),
        };
        result.map(|_| ide.exceptions().name()).map_err(ToolError::failed)
    });
}

pub(super) fn command(registry: &mut Registry<Ide>, name: &str, title: &str, run: fn(&mut Ide) -> Result<(), String>) {
    let spec = ToolSpec::new(name, Level::Execute, format!("{title} (the Debug tool window's action; does not wait).")).command(title);
    registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
        ide.request_redraw();
        run(ide).map_err(ToolError::failed)
    });
}

#[derive(Deserialize, JsonSchema)]
struct RunToArgs {
    /// File of the line; defaults to the active editor.
    path: Option<String>,
    /// 1-based line; defaults to the line of the caret.
    line: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct MuteArgs {
    /// True mutes, false unmutes; left out, it switches.
    muted: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct ViewArgs {
    /// `variables` (frames and variables), `console`, `memory` or `disassembly` (with registers).
    view: String,
}

fn register_toolbar(registry: &mut Registry<Ide>) {
    command(registry, "debug.rerun", "Rerun Debugging", Ide::rerun_debug);
    let run_to = "Resumes the paused program until it reaches a line (Run to Cursor); breakpoints on the way still stop it. Does not wait.";
    registry.add(ToolSpec::new("debug.run_to_cursor", Level::Execute, run_to).command("Run to Cursor"), |ide: &mut Ide, args: RunToArgs| {
        ide.request_redraw();
        let result = match (args.path, args.line) {
            (Some(path), Some(line)) => ide.run_to_line(&resolve_path(ide, &path), line),
            (None, Some(line)) => {
                let path = ide.editors.active_document().and_then(|document| document.path.clone()).ok_or_else(|| ToolError::failed("no file is open"))?;
                ide.run_to_line(&path, line)
            }
            _ => ide.run_to_cursor(),
        };
        result.map_err(ToolError::failed)
    });
    let mute = "Mutes the breakpoints (they are kept, but the program does not stop at them) or lets them stop it again. Returns whether they are muted.";
    registry.add(ToolSpec::new("debug.mute_breakpoints", Level::Edit, mute).command("Mute Breakpoints"), |ide: &mut Ide, args: MuteArgs| {
        ide.mute_breakpoints(args.muted.unwrap_or(!ide.debug.muted));
        Ok(ide.debug.muted)
    });
    let view = ToolSpec::new(
        "debug.view",
        Level::Edit,
        "Shows a view of the Debug tool window: `variables` (frames and variables), `console`, `memory` or `disassembly` (with registers).",
    );
    registry.add(view, |ide: &mut Ide, args: ViewArgs| {
        let view = match args.view.as_str() {
            "variables" => DebugView::Variables,
            "console" => DebugView::Console,
            "memory" => DebugView::Memory,
            "disassembly" => DebugView::Code,
            other => return Err(ToolError::failed(format!("unknown view `{other}`; it is `variables`, `console`, `memory` or `disassembly`"))),
        };
        ide.dock.show("debug");
        ide.show_debug_view(view);
        Ok(())
    });
}

/// Copies what `text` finds of the selected line of the tree.
fn copy_selected(ide: &mut Ide, text: fn(&Ide, TreeLine) -> String) -> Result<(), String> {
    let line = ide.selected_tree_line().ok_or("select a variable in the Debug tool window first")?;
    let text = text(ide, line);
    ide.services.clipboard.set(&text);
    ide.set_status(format!("Copied {}", crate::util::truncate(&text, 60)));
    Ok(())
}

fn register_tree_commands(registry: &mut Registry<Ide>) {
    command(registry, "debug.copy_value", "Copy Value", |ide| copy_selected(ide, |ide, line| ide.debug_row(line).variable.value.clone()));
    command(registry, "debug.copy_name", "Copy Name", |ide| copy_selected(ide, |ide, _| ide.selected_expression().unwrap_or_default()));
    command(registry, "debug.copy_stack", "Copy Stack", |ide| {
        let stack = ide.debug_stack_text();
        ide.services.clipboard.set(&stack);
        Ok(())
    });
    command(registry, "debug.watch_selected", "Add to Watches", |ide| {
        let expression = ide.selected_expression().ok_or("select a variable in the Debug tool window first")?;
        ide.add_watch(&expression);
        Ok(())
    });
    command(registry, "debug.remove_selected_watch", "Remove Watch", |ide| {
        ide.remove_selected_watch();
        Ok(())
    });
    command(registry, "debug.view_breakpoints", "View Breakpoints...", |ide| {
        super::open_popup(ide, PopupMode::Breakpoints);
        Ok(())
    });
    command(registry, "debug.edit_breakpoint", "Edit Breakpoint Condition...", |ide| {
        ide.edit_breakpoint_condition(ide.caret_line() + 1);
        Ok(())
    });
    command(registry, "debug.edit_breakpoint_hits", "Edit Breakpoint Hit Count...", |ide| {
        ide.edit_breakpoint(ide.caret_line() + 1, PopupMode::BreakpointHits);
        Ok(())
    });
    command(registry, "debug.edit_breakpoint_log", "Edit Breakpoint Log Message...", |ide| {
        ide.edit_breakpoint(ide.caret_line() + 1, PopupMode::BreakpointLog);
        Ok(())
    });
    command(registry, "debug.evaluate_expression", "Evaluate Expression...", |ide| {
        ide.dock.show("debug");
        ide.focus_debug_input();
        Ok(())
    });
}

#[derive(Deserialize, JsonSchema)]
struct SetValueArgs {
    /// Line of the tree as `debug.tree` numbers it; defaults to the selected line.
    index: Option<usize>,
    /// The new value, as an expression of the debugged language. Left out, a prompt asks for it.
    value: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct LineArgs {
    /// Line of the tree as `debug.tree` numbers it.
    index: usize,
}

/// Why the watch at the root of `line` has no value.
fn watch_error(ide: &Ide, line: TreeLine) -> Option<String> {
    ide.watch_error(line).map(str::to_string)
}

/// The tree of the Debug tool window, one entry per line shown.
fn tree_json(ide: &Ide) -> Value {
    let line = |(index, line): (usize, TreeLine)| {
        let row = ide.debug_row(line);
        json!({
            "index": index,
            "depth": line.depth,
            "kind": if line.kind == TreeKind::Watches { "watch" } else { "variable" },
            "name": row.variable.name,
            "value": row.variable.value,
            "type": row.variable.type_name,
            "expandable": row.variable.reference > 0,
            "expanded": row.expanded,
            "changed": row.changed,
            "error": watch_error(ide, line),
            "selected": ide.debug.ui.selected == Some(index),
        })
    };
    ide.debug_tree().into_iter().enumerate().map(line).collect()
}

fn register_tree_tools(registry: &mut Registry<Ide>) {
    let tree = "The tree of the Debug tool window as shown: watches, then the variables of the selected frame, with depth, type, value, whether a value \
                changed since the previous stop, and what is expanded.";
    registry.add(ToolSpec::new("debug.tree", Level::Read, tree), |ide: &mut Ide, _: NoArgs| Ok(tree_json(ide)));
    let toggle =
        ToolSpec::new("debug.toggle_row", Level::Read, "Expands or collapses a line of the Debug tool window's tree; its children load shortly after.");
    registry.add(toggle, |ide: &mut Ide, args: LineArgs| {
        let line = ide.debug_tree().get(args.index).copied().ok_or_else(|| ToolError::failed(format!("the tree has no line {}", args.index)))?;
        ide.debug.ui.selected = Some(args.index);
        ide.toggle_tree_row(line.kind, line.index);
        Ok(())
    });
    let set = "Gives a variable of the paused program a new value. With `value` it is set at once; without, a prompt opens for the selected line.";
    registry.add(ToolSpec::new("debug.set_value", Level::Execute, set).command("Set Value..."), |ide: &mut Ide, args: SetValueArgs| {
        if let Some(index) = args.index {
            ide.debug.ui.selected = Some(index);
        }

        match args.value {
            Some(value) => ide.set_selected_value(&value).map_err(ToolError::failed),
            None => ide.prompt_for_value().map_err(ToolError::failed),
        }
    });
}

#[derive(Deserialize, JsonSchema)]
struct ThreadArgs {
    /// Id from `debug.threads`. Left out, the list of threads opens.
    id: Option<i64>,
}

fn register_thread_tools(registry: &mut Registry<Ide>) {
    let threads = ToolSpec::new("debug.threads", Level::Read, "The threads of the paused program, and which one's frames are shown.");
    registry.add(threads, |ide: &mut Ide, _: NoArgs| {
        let shown = ide.debug.stop.as_ref().map(|stop| stop.thread_id);
        let list: Vec<Value> =
            ide.debug.threads.iter().map(|thread| json!({ "id": thread.id, "name": thread.name, "shown": shown == Some(thread.id) })).collect();
        Ok(list)
    });
    let select = "Shows the frames and variables of another thread of the paused program.";
    registry.add(ToolSpec::new("debug.select_thread", Level::Read, select).command("Select Thread..."), |ide: &mut Ide, args: ThreadArgs| {
        ide.request_redraw();

        match args.id {
            Some(id) => ide.select_thread(id).map_err(ToolError::failed),
            None if ide.debug.stop.is_none() => Err(ToolError::failed("the program is not paused in the debugger")),
            None => {
                super::open_popup(ide, PopupMode::Threads);
                Ok(())
            }
        }
    });
}
