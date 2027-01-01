use super::resolve_path;
use super::window::toggle_tool_window;
use crate::ide::Ide;
use crate::term_session::TermPlace;
use aide_dap::{SourceBreakpoint, StepKind, Variable};
use aide_tools::{JsonSchema, Level, NoArgs, Outcome, Registry, ToolError, ToolSpec};
use serde::Deserialize;
use serde_json::{json, Value};

const STOP_TIMEOUT_MS: u64 = 60_000;
const ANSWER_TIMEOUT_MS: u64 = 10_000;
const CONSOLE_TAIL: usize = 15;

pub fn register(registry: &mut Registry<Ide>) {
    registry.toolset("debug", "Debugger: breakpoints, launch, stepping, stack frames, variables, expression evaluation and console.");
    register_commands(registry);
    register_breakpoint_tools(registry);
    register_session_tools(registry);
    register_offer_tools(registry);
    register_inspection_tools(registry);
    register_input_tools(registry);
    super::debug_ui::register(registry);
}

fn command(registry: &mut Registry<Ide>, name: &str, title: &str, run: fn(&mut Ide) -> Result<(), String>) {
    let spec = ToolSpec::new(name, Level::Execute, format!("{title} (same as the toolbar and keyboard action; does not wait).")).command(title);
    registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
        ide.request_redraw();
        run(ide).map_err(ToolError::failed)
    });
}

fn register_commands(registry: &mut Registry<Ide>) {
    command(registry, "debug.start", "Debug", |ide| start(ide, None));
    command(registry, "debug.stop", "Stop Debugging", |ide| {
        ide.stop_debug();
        Ok(())
    });
    command(registry, "debug.continue", "Resume Program", |ide| ide.debug_step(StepKind::Continue));
    command(registry, "debug.step_over", "Step Over", |ide| ide.debug_step(StepKind::Over));
    command(registry, "debug.step_into", "Step Into", |ide| ide.debug_step(StepKind::Into));
    command(registry, "debug.step_out", "Step Out", |ide| ide.debug_step(StepKind::Out));
    command(registry, "debug.pause", "Pause Program", |ide| ide.debug_step(StepKind::Pause));
    command(registry, "debug.toggle_breakpoint", "Toggle Line Breakpoint", |ide| {
        let path = ide.editors.active_document().and_then(|document| document.path.clone()).ok_or("no file is open")?;
        ide.toggle_breakpoint(&path, ide.caret_line() + 1);
        Ok(())
    });

    let spec = ToolSpec::new("window.toggle_debug", Level::Edit, "Shows or hides the Debug tool window.").command("Toggle Debug Tool Window");
    registry.add(spec, move |ide: &mut Ide, _: NoArgs| {
        toggle_tool_window(ide, "debug");
        Ok(())
    });
}

/// Builds and debugs the named run configuration, or the selected one.
fn start(ide: &mut Ide, name: Option<&str>) -> Result<(), String> {
    let config = match name {
        Some(name) => ide.run.config(name).cloned().ok_or_else(|| ide.no_config(format!("no run configuration is called `{name}`")))?,
        None => match ide.run.current().cloned() {
            Some(config) => config,
            None => super::run::current_file_config(ide)
                .map_err(|error| ide.no_config(format!("no run configuration was detected for this project, and {error}")))?,
        },
    };
    ide.debug_config(config)
}

#[derive(Deserialize, JsonSchema)]
struct BreakpointArgs {
    path: String,
    /// 1-based line.
    line: usize,
    /// Stop only when this expression is true.
    condition: Option<String>,
    /// Log this message instead of stopping; `{expression}` is interpolated.
    log_message: Option<String>,
    /// Stop only from this many passes over the line on.
    hits: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
struct LineArgs {
    path: String,
    /// 1-based line.
    line: usize,
}

fn breakpoints(ide: &Ide) -> Value {
    let debug = &ide.debug;
    let row = |path: &String, breakpoint: &SourceBreakpoint| json!({ "path": path, "line": breakpoint.line, "condition": breakpoint.condition, "log_message": breakpoint.log_message, "hits": breakpoint.hits, "verified": debug.is_verified(path, breakpoint.line) });
    debug.breakpoints.iter().flat_map(|(path, list)| list.iter().map(move |breakpoint| row(path, breakpoint))).collect()
}

fn register_breakpoint_tools(registry: &mut Registry<Ide>) {
    let set = ToolSpec::new(
        "debug.set_breakpoint",
        Level::Edit,
        "Sets or replaces the breakpoint of a line, optionally conditional, counted or logging. Works before and during a session.",
    );
    registry.add(set, |ide: &mut Ide, args: BreakpointArgs| {
        let path = resolve_path(ide, &args.path);
        let breakpoint =
            SourceBreakpoint { line: args.line, condition: args.condition, log_message: args.log_message, hits: args.hits.filter(|hits| *hits > 0) };
        ide.set_breakpoint(&path, args.line, Some(breakpoint));
        Ok(breakpoints(ide))
    });
    let remove = ToolSpec::new("debug.remove_breakpoint", Level::Edit, "Removes the breakpoint of a line.");
    registry.add(remove, |ide: &mut Ide, args: LineArgs| {
        let path = resolve_path(ide, &args.path);
        ide.set_breakpoint(&path, args.line, None);
        Ok(breakpoints(ide))
    });
    let clear = ToolSpec::new("debug.clear_breakpoints", Level::Edit, "Removes every breakpoint.");
    registry.add(clear, |ide: &mut Ide, _: NoArgs| {
        let all: Vec<(String, usize)> =
            ide.debug.breakpoints.iter().flat_map(|(path, list)| list.iter().map(|breakpoint| (path.clone(), breakpoint.line))).collect();

        for (path, line) in all {
            ide.set_breakpoint(&path, line, None);
        }

        ide.clear_data_breakpoints();
        Ok(())
    });
    let list = ToolSpec::new("debug.breakpoints", Level::Read, "All breakpoints; `verified` is false when the debugger could not place one.");
    registry.add(list, |ide: &mut Ide, _: NoArgs| Ok(breakpoints(ide)));
}

/// Everything an agent needs to know about the session right now.
fn state(ide: &Ide) -> Value {
    let debug = &ide.debug;
    let frames: Vec<Value> = debug
        .frames
        .iter()
        .enumerate()
        .map(|(index, frame)| json!({ "index": index, "name": frame.name, "path": frame.path, "line": frame.line, "selected": index == debug.frame }))
        .collect();
    let variables: Vec<Value> = debug.rows.iter().map(|row| variable_json(&row.variable, row.depth)).collect();
    let watches: Vec<Value> = debug.watches.iter().map(|watch| json!({ "expression": watch.expression, "value": watch.result.as_ref().and_then(|result| result.as_ref().ok()).map(|variable| &variable.value), "error": watch.result.as_ref().and_then(|result| result.as_ref().err()) })).collect();
    let tail = debug.console.len().saturating_sub(CONSOLE_TAIL);
    json!({
        "phase": debug.phase(),
        "configuration": debug.name(),
        "stop": debug.stop,
        "location": debug.execution_point(),
        "frames": frames,
        "variables": variables,
        "watches": watches,
        "threads": debug.threads,
        "thread": debug.stop.as_ref().map(|stop| stop.thread_id),
        "breakpoints_muted": debug.muted,
        "exit_code": debug.exit_code,
        "console": &debug.console[tail..],
    })
}

fn variable_json(variable: &Variable, depth: usize) -> Value {
    json!({ "depth": depth, "name": variable.name, "value": variable.value, "type": variable.type_name, "reference": variable.reference, "memory": variable.memory })
}

/// Waits until the program pauses (with frames and locals loaded) or the
/// session ends, then reports the state.
fn wait_for_stop(ide: &Ide, timeout_ms: Option<u64>) -> Outcome<Ide> {
    let seen = ide.debug.stops;
    let deadline = ide.services.clock.now_ms() + timeout_ms.unwrap_or(STOP_TIMEOUT_MS);

    Outcome::Wait(Box::new(move |ide: &mut Ide| {
        let debug = &ide.debug;
        let paused = debug.stops != seen && debug.stop.is_some() && debug.is_settled();
        let expired = ide.services.clock.now_ms() > deadline;
        let done = paused || expired || debug.is_over();
        done.then(|| {
            let mut result = state(ide);
            result["timed_out"] = json!(expired && !paused);
            Ok(result)
        })
    }))
}

#[derive(Deserialize, JsonSchema)]
struct LaunchArgs {
    /// Run configuration from `run.configurations`; defaults to the selected one.
    configuration: Option<String>,
    /// How long to wait for the first stop or the end (default 60000).
    timeout_ms: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ResumeAction {
    Continue,
    StepOver,
    StepInto,
    StepOut,
    Pause,
}

#[derive(Deserialize, JsonSchema)]
struct ResumeArgs {
    action: ResumeAction,
    /// How long to wait for the next stop or the end (default 60000).
    timeout_ms: Option<u64>,
}

#[derive(Deserialize, JsonSchema)]
struct TimeoutArgs {
    /// How long to wait (default 60000).
    timeout_ms: Option<u64>,
}

/// The installer AIDE offers when debugging cannot start for want of a tool.
fn register_offer_tools(registry: &mut Registry<Ide>) {
    let offer = "The installer AIDE offers because debugging could not start (problem, action, command), or null.";
    registry.add(ToolSpec::new("debug.offer", Level::Read, offer), |ide: &mut Ide, _: NoArgs| Ok(ide.debug_offer()));
    let accept = "Runs the offered installer in the Run tool window; debugging starts when it has succeeded. Returns the command.";
    registry.add(ToolSpec::new("debug.accept_offer", Level::Execute, accept), |ide: &mut Ide, _: NoArgs| {
        ide.close_popup();
        ide.accept_debug_offer().map_err(ToolError::failed)
    });
    registry.add(ToolSpec::new("debug.decline_offer", Level::Edit, "Dismisses the offered installer."), |ide: &mut Ide, _: NoArgs| {
        ide.close_popup();
        ide.decline_debug_offer();
        Ok(())
    });
}

fn register_session_tools(registry: &mut Registry<Ide>) {
    let launch = ToolSpec::new("debug.launch", Level::Execute, "Builds a run configuration, starts it under the debugger and waits for the first breakpoint hit or the end. Set breakpoints first. Returns the debug state.");
    registry.add_outcome(launch, |ide: &mut Ide, args: LaunchArgs| {
        start(ide, args.configuration.as_deref()).map_err(ToolError::failed)?;
        Ok(wait_for_stop(ide, args.timeout_ms))
    });
    let resume = ToolSpec::new(
        "debug.resume",
        Level::Execute,
        "Continues, steps or pauses the program and waits for the next stop or the end. Returns the debug state.",
    );
    registry.add_outcome(resume, |ide: &mut Ide, args: ResumeArgs| {
        let kind = match args.action {
            ResumeAction::Continue => StepKind::Continue,
            ResumeAction::StepOver => StepKind::Over,
            ResumeAction::StepInto => StepKind::Into,
            ResumeAction::StepOut => StepKind::Out,
            ResumeAction::Pause => StepKind::Pause,
        };
        let waiter = wait_for_stop(ide, args.timeout_ms);
        ide.debug_step(kind).map_err(ToolError::failed)?;
        Ok(waiter)
    });
    let wait = ToolSpec::new("debug.wait", Level::Read, "Waits for the next stop or the end of the session and returns the debug state.");
    registry.add_outcome(wait, |ide: &mut Ide, args: TimeoutArgs| Ok(wait_for_stop(ide, args.timeout_ms)));
    let status =
        ToolSpec::new("debug.state", Level::Read, "Phase, stop reason, source location, stack frames, loaded variables, watches and recent console output.");
    registry.add(status, |ide: &mut Ide, _: NoArgs| Ok(state(ide)));
}

#[derive(Deserialize, JsonSchema)]
struct TypedArgs {
    text: String,
}

/// Typing into the debugged program, which runs in a terminal.
fn register_input_tools(registry: &mut Registry<Ide>) {
    let input = ToolSpec::new("debug.send_input", Level::Execute, "Types text into the debugged program; end it with a newline to press Enter.");
    registry.add(input, |ide: &mut Ide, args: TypedArgs| match ide.debug.terminal.send_text(&args.text) {
        true => Ok(()),
        false => Err(ToolError::failed("no program is debugged in a terminal")),
    });
    let paste =
        ToolSpec::new("debug.paste", Level::Execute, "Types the text of the clipboard into the debugged program.").command("Paste into the Debugged Program");
    registry.add(paste, |ide: &mut Ide, _: NoArgs| {
        let text = ide.services.clipboard.get().unwrap_or_default();
        ide.paste_term(TermPlace::Debug, &text).map_err(ToolError::failed)
    });
    let copy = ToolSpec::new("debug.copy_selection", Level::Edit, "Copies what is selected on the screen of a debugged program that fills the console.");
    registry.add(copy, |ide: &mut Ide, _: NoArgs| ide.copy_term(TermPlace::Debug).map_err(ToolError::failed));
}

#[derive(Deserialize, JsonSchema)]
struct FrameArgs {
    /// Frame index from `debug.state`; 0 is the innermost.
    index: usize,
}

#[derive(Deserialize, JsonSchema)]
struct ReferenceArgs {
    /// `reference` of a scope or structured variable from `debug.state`.
    reference: i64,
}

#[derive(Deserialize, JsonSchema)]
struct ExpressionArgs {
    expression: String,
}

#[derive(Deserialize, JsonSchema)]
struct ConsoleArgs {
    /// Number of lines from the end (default 60).
    tail: Option<usize>,
}

fn paused(ide: &Ide) -> Result<(), ToolError> {
    match ide.debug.stop {
        Some(_) => Ok(()),
        None => Err(ToolError::failed("the program is not paused in the debugger")),
    }
}

/// Waits for `ready` to produce the answer of a request just sent.
pub(super) fn answer(ide: &Ide, ready: impl Fn(&mut Ide) -> Option<Result<Value, ToolError>> + 'static) -> Outcome<Ide> {
    let deadline = ide.services.clock.now_ms() + ANSWER_TIMEOUT_MS;

    Outcome::Wait(Box::new(move |ide: &mut Ide| {
        let expired = ide.services.clock.now_ms() > deadline || !ide.debug.is_active();
        ready(ide).or_else(|| expired.then(|| Err(ToolError::failed("the debugger did not answer"))))
    }))
}

fn register_inspection_tools(registry: &mut Registry<Ide>) {
    let frame =
        ToolSpec::new("debug.select_frame", Level::Read, "Selects a stack frame, shows its source line and loads its variables. Returns the debug state.");
    registry.add_outcome(frame, |ide: &mut Ide, args: FrameArgs| {
        paused(ide)?;
        ide.select_frame(args.index);
        Ok(answer(ide, |ide| ide.debug.is_settled().then(|| Ok(state(ide)))))
    });
    let variables = ToolSpec::new("debug.variables", Level::Read, "Children of a scope or structured variable (struct fields, array elements).");
    registry.add_outcome(variables, |ide: &mut Ide, args: ReferenceArgs| {
        paused(ide)?;
        let reference = args.reference;
        ide.debug.tool_refs.insert(reference);
        ide.with_session(|session| session.variables(reference));
        Ok(answer(ide, move |ide| {
            let found = ide.debug.fetched.remove(&reference).map(|list| Ok(list.iter().map(|variable| variable_json(variable, 0)).collect()));
            found.or_else(|| (!ide.debug.tool_refs.contains(&reference)).then(|| Err(ToolError::failed("the debugger could not read these variables"))))
        }))
    });
    let evaluate = ToolSpec::new("debug.evaluate", Level::Execute, "Evaluates an expression in the selected frame of the paused program.");
    registry.add_outcome(evaluate, |ide: &mut Ide, args: ExpressionArgs| {
        paused(ide)?;
        let frame = ide.debug.current_frame().map(|frame| frame.id);
        ide.debug.evaluations.remove(&args.expression);
        ide.with_session(|session| session.evaluate(&args.expression, frame, "watch"));
        Ok(answer(ide, move |ide| {
            let result = ide.debug.evaluations.remove(&args.expression)?;
            Some(result.map(|variable| variable_json(&variable, 0)).map_err(ToolError::failed))
        }))
    });
    let watch = ToolSpec::new("debug.add_watch", Level::Edit, "Adds an expression that is re-evaluated at every stop and shown in the Debug tool window.");
    registry.add(watch, |ide: &mut Ide, args: ExpressionArgs| {
        ide.add_watch(&args.expression);
        Ok(())
    });
    let unwatch = ToolSpec::new("debug.remove_watch", Level::Edit, "Removes a watch expression.");
    registry.add(unwatch, |ide: &mut Ide, args: ExpressionArgs| {
        let found = ide.debug.watches.iter().position(|watch| watch.expression == args.expression);
        found.map(|index| ide.remove_watch(index)).ok_or_else(|| ToolError::failed(format!("no watch is called `{}`", args.expression)))
    });
    let console = ToolSpec::new("debug.console", Level::Read, "Output of the debugged program and messages of the debugger.");
    registry.add(console, |ide: &mut Ide, args: ConsoleArgs| {
        let lines = &ide.debug.console;
        Ok(lines[lines.len().saturating_sub(args.tail.unwrap_or(60))..].to_vec())
    });
}
