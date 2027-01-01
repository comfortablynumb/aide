//! Debugging through a debug adapter: session lifecycle and breakpoints.

mod adapter;
mod attach;
mod control;
mod data;
mod events;
mod exceptions;
mod hover;
mod inline;
mod low;
mod offer;
mod remedy;
mod rows;
mod shift;
mod store;
mod terminal;
#[cfg(test)]
pub(crate) mod test_support;
mod tree;
mod ui;
mod watches;

pub use adapter::choose_adapter;
pub use exceptions::Exceptions;
pub use inline::InlineValue;
pub use low::{letter_of, memory_row, LowLevel, ROW_BYTES};
pub use offer::{Offer, OfferInfo};
pub use remedy::Remedy;
pub use rows::{frame_place, row_text, short_frame_name, RowText};
pub(crate) use shift::shift_line;
pub(crate) use terminal::Way;
pub use tree::TreeKind;
pub use ui::{DebugPane, DebugRects, DebugUi, DebugView, TreeLine};

use crate::console::Console;
use crate::ide::Ide;
use crate::run::Location;
use aide_dap::{DapOutbox, DebugSession, Frame, LaunchSpec, Phase, SourceBreakpoint, StepKind, Thread, Variable, VerifiedBreakpoint};
use aide_process::{JsonStream, StreamEvent, StreamSink};
use aide_runner::RunConfig;
use aide_workspace::parent_of;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

const MAX_CONSOLE: usize = 5000;
/// How often "Step Into" steps again by itself through code without source.
const STEPS_THROUGH: u8 = 3;
/// Prefix of the watches' paths in the [`tree::Memory`].
pub(crate) const WATCH_PREFIX: &str = "w/";

struct StreamOutbox(Arc<JsonStream>);

impl DapOutbox for StreamOutbox {
    fn send(&self, message: Value) {
        self.0.send(message);
    }
}

struct Active {
    session: DebugSession,
    stream: Arc<JsonStream>,
    name: String,
    /// Program name of the adapter, and whether it has said anything yet.
    adapter: String,
    answered: bool,
    /// How the program got its terminal, if it has one.
    way: Option<Way>,
    /// The program waits for the debugger, which stops it once.
    held: bool,
}

/// What a session is about.
pub(crate) struct Debuggee {
    pub name: String,
    pub way: Option<Way>,
}

/// LLDB's adapter on Windows dies of the words "Watchpoint hit", which
/// LLDB prints to an output the adapter does not have: they go nowhere.
const LLDB_QUIET: &str = "?script import os; lldb.debugger.SetOutputFileHandle(open(os.devnull, 'w'), True)";

fn init_commands(adapter: &adapter::Adapter) -> Vec<String> {
    (cfg!(windows) && adapter.is_lldb()).then(|| LLDB_QUIET.to_string()).into_iter().collect()
}

/// What the adapter should launch. Delve gets the package directory and
/// builds it itself without optimizations; other adapters get the program
/// the build produced.
fn launch_spec(adapter: &adapter::Adapter, config: &RunConfig) -> LaunchSpec {
    let step = config.steps.last().cloned().unwrap_or_default();
    let built = config.program.clone().unwrap_or_default();
    let (program, mode) = match (adapter.is_delve(), &config.source) {
        (true, Some(package)) => (package.clone(), Some("debug".to_string())),
        (true, None) => (built, Some("exec".to_string())),
        (false, _) => (built, None),
    };
    LaunchSpec {
        adapter_id: adapter.id.clone(),
        program,
        args: step.args,
        cwd: step.cwd,
        env: step.env,
        mode,
        init_commands: init_commands(adapter),
        ..LaunchSpec::default()
    }
}

/// Folder to start the adapter in. Delve builds the package itself and
/// runs `go build` in its own working folder, which must be inside the
/// module. What it builds is that folder, or one file in it.
fn adapter_folder(launch: &LaunchSpec) -> Option<String> {
    let built = launch.program.as_str();
    let folder = if built.ends_with(".go") { parent_of(built).unwrap_or(built) } else { built };
    (launch.mode.as_deref() == Some("debug")).then(|| folder.to_string())
}

/// Why and where the program is paused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StopInfo {
    pub thread_id: i64,
    pub reason: String,
    pub description: String,
}

/// A row of the variables tree: a scope or a variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VarRow {
    pub depth: usize,
    pub variable: Variable,
    pub expanded: bool,
    /// The value differs from the one at the previous stop.
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    pub expression: String,
    pub result: Option<Result<Variable, String>>,
    /// The result of "Evaluate": replaced by the next evaluation.
    pub temporary: bool,
}

/// What is still being fetched after a stop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Loading {
    pub stack: bool,
    pub scopes: bool,
    pub locals: bool,
}

pub struct DebugState {
    active: Option<Active>,
    /// Configuration to debug once its build finishes.
    pub pending: Option<RunConfig>,
    /// What was debugged last; an offer to fix a failed start resumes it.
    pub(crate) last: Option<RunConfig>,
    /// An installer AIDE offers because debugging could not start.
    pub offer: Option<Offer>,
    pub breakpoints: BTreeMap<String, Vec<SourceBreakpoint>>,
    pub verified: BTreeMap<String, Vec<VerifiedBreakpoint>>,
    /// The breakpoints as last written to the project's breakpoint file.
    pub(crate) saved: String,
    pub stop: Option<StopInfo>,
    pub threads: Vec<Thread>,
    pub frames: Vec<Frame>,
    /// Index of the selected frame.
    pub frame: usize,
    pub rows: Vec<VarRow>,
    pub watches: Vec<Watch>,
    /// The trees of the watches: one root row per watch, in their order.
    pub watch_rows: Vec<VarRow>,
    /// Breakpoints on data of the running session.
    pub data: Vec<aide_dap::DataBreakpoint>,
    /// What became of the last request for one, until a tool takes it.
    pub(crate) data_said: Option<Result<String, String>>,
    /// Memory, machine code and registers.
    pub low: LowLevel,
    /// Breakpoints are kept but not sent: the program does not stop at them.
    pub muted: bool,
    /// The line "Run to Cursor" stops at once.
    pub(crate) run_to: Option<(String, usize)>,
    /// Steps left to take by itself when "Step Into" lands in code
    /// without source (a linker's jump table, a runtime stub).
    pub(crate) step_through: u8,
    /// The name under the mouse whose value is wanted.
    pub(crate) hover: Option<hover::HoverProbe>,
    /// The breakpoint of which something is being edited.
    pub(crate) editing: Option<(String, usize)>,
    pub(crate) memory: tree::Memory,
    /// Values of the selected frame's variables, shown after their lines.
    pub inline: Vec<InlineValue>,
    pub ui: DebugUi,
    /// What the program wrote, and messages of the debugger.
    pub console: Vec<String>,
    /// The terminal the program runs in.
    pub(crate) terminal: Console,
    /// What is said once the program in the terminal has ended.
    farewell: Option<String>,
    /// The running programs, while one is chosen to attach to.
    pub(crate) processes: Vec<crate::processes::ProcessInfo>,
    pub exit_code: Option<i64>,
    /// Counts stops and session ends; tools wait for it to change.
    pub stops: u64,
    pub(crate) loading: Loading,
    last_thread: i64,
    /// Variable requests made by tools, and their answers.
    pub(crate) tool_refs: BTreeSet<i64>,
    pub fetched: BTreeMap<i64, Vec<Variable>>,
    pub evaluations: BTreeMap<String, Result<Variable, String>>,
    generation: u64,
    inbox: Receiver<(u64, StreamEvent)>,
    outbox: Arc<Mutex<Sender<(u64, StreamEvent)>>>,
}

impl Default for DebugState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            active: None,
            pending: None,
            last: None,
            offer: None,
            breakpoints: BTreeMap::new(),
            verified: BTreeMap::new(),
            saved: String::new(),
            stop: None,
            threads: Vec::new(),
            frames: Vec::new(),
            frame: 0,
            rows: Vec::new(),
            watches: Vec::new(),
            watch_rows: Vec::new(),
            data: Vec::new(),
            data_said: None,
            low: LowLevel::default(),
            muted: false,
            run_to: None,
            step_through: 0,
            hover: None,
            editing: None,
            memory: tree::Memory::default(),
            inline: Vec::new(),
            ui: DebugUi::default(),
            console: Vec::new(),
            terminal: Console::default(),
            farewell: None,
            processes: Vec::new(),
            exit_code: None,
            stops: 0,
            loading: Loading::default(),
            last_thread: 0,
            tool_refs: BTreeSet::new(),
            fetched: BTreeMap::new(),
            evaluations: BTreeMap::new(),
            generation: 0,
            inbox,
            outbox: Arc::new(Mutex::new(outbox)),
        }
    }
}

impl DebugState {
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    /// `inactive`, `building`, `starting`, `running` or `stopped`.
    pub fn phase(&self) -> &'static str {
        match self.active.as_ref().map(|active| active.session.phase()) {
            None if self.pending.is_some() => "building",
            None | Some(Phase::Ended) => "inactive",
            Some(Phase::Starting) => "starting",
            Some(Phase::Running) => "running",
            Some(Phase::Stopped) => "stopped",
        }
    }

    /// What the adapter of the session can do.
    pub(crate) fn abilities(&self) -> aide_dap::Abilities {
        self.active.as_ref().map(|active| active.session.abilities()).unwrap_or_default()
    }

    /// Name of the configuration being debugged.
    pub fn name(&self) -> Option<&str> {
        self.active.as_ref().map(|active| active.name.as_str())
    }

    /// True once a stop's frames and local variables have arrived.
    pub fn is_settled(&self) -> bool {
        self.loading == Loading::default()
    }

    pub fn breakpoint_at(&self, path: &str, line: usize) -> Option<&SourceBreakpoint> {
        self.breakpoints.get(path)?.iter().find(|breakpoint| breakpoint.line == line)
    }

    /// False when the adapter rejected the breakpoint at `line`.
    pub fn is_verified(&self, path: &str, line: usize) -> bool {
        let index = self.breakpoints.get(path).and_then(|list| list.iter().position(|breakpoint| breakpoint.line == line));
        let verdict = index.and_then(|index| self.verified.get(path)?.get(index));
        verdict.is_none_or(|breakpoint| breakpoint.verified)
    }

    pub fn current_frame(&self) -> Option<&Frame> {
        self.frames.get(self.frame)
    }

    /// Source position of the selected frame while paused.
    pub fn execution_point(&self) -> Option<Location> {
        let frame = self.current_frame()?;
        Some(Location { path: frame.path.clone()?, line: frame.line, column: frame.column.max(1) })
    }

    /// Path prefix of the selected frame's variables in the memory.
    pub(crate) fn variables_prefix(&self) -> String {
        format!("v/{}/", self.current_frame().map_or("", |frame| frame.name.as_str()))
    }

    pub(crate) fn rows_mut(&mut self, kind: TreeKind) -> &mut Vec<VarRow> {
        match kind {
            TreeKind::Variables => &mut self.rows,
            TreeKind::Watches => &mut self.watch_rows,
        }
    }

    pub(crate) fn rows_of(&self, kind: TreeKind) -> &[VarRow] {
        match kind {
            TreeKind::Variables => &self.rows,
            TreeKind::Watches => &self.watch_rows,
        }
    }

    /// Drops the variables shown, remembering their values and what was
    /// expanded for the next stop.
    pub(crate) fn forget_rows(&mut self) {
        let prefix = self.variables_prefix();
        self.memory.remember(&prefix, &self.rows);
        self.memory.remember(WATCH_PREFIX, &self.watch_rows);
        self.rows.clear();
        self.inline.clear();
    }

    /// Makes room for a new session.
    fn forget_session(&mut self) {
        self.generation += 1;
        self.clear_stop();
        self.console.clear();
        self.terminal.clear();
        self.farewell = None;
        self.verified.clear();
        self.exit_code = None;
    }

    fn clear_stop(&mut self) {
        self.forget_rows();
        self.fold_watches();
        self.low.clear();
        self.stop = None;
        self.frames.clear();
        self.frame = 0;
        self.loading = Loading::default();
        self.tool_refs.clear();
        self.fetched.clear();
    }
}

impl Ide {
    /// Runs `action` on the live session; false when nothing is debugged.
    pub(crate) fn with_session(&mut self, action: impl FnOnce(&mut DebugSession)) -> bool {
        match &mut self.debug.active {
            Some(active) => {
                action(&mut active.session);
                true
            }
            None => false,
        }
    }

    /// Builds `config`, then starts it under the debugger.
    pub fn debug_config(&mut self, config: RunConfig) -> Result<(), String> {
        if config.program.is_none() {
            return Err(format!("{} does not produce a program to debug", config.name));
        }

        self.kill_debug();
        let mut build = config.clone();
        build.steps.pop();

        if build.steps.is_empty() {
            return self.launch_debugger(config, true);
        }

        self.start_config(build);
        self.debug.pending = Some(config);
        Ok(())
    }

    /// Called when a run ends: starts the debugger if the run was its build.
    pub(crate) fn debug_after_build(&mut self, succeeded: bool) {
        let Some(config) = self.debug.pending.take() else {
            return;
        };

        if !succeeded {
            let message = format!("{} was not debugged: the build failed (see the Run tool window)", config.name);
            self.debug.print(&message);
            return self.set_status(message);
        }

        if let Err(error) = self.launch_debugger(config, true) {
            self.debug.print(&error);
            self.set_status(error);
        }
    }

    /// The adapter command of the settings, if one is given.
    pub(crate) fn debug_adapter_setting(&self) -> Option<Vec<String>> {
        self.settings.project.debug.adapter.clone().or_else(|| self.settings.user.debug.adapter.clone())
    }

    /// Debugs a program that was built, in a terminal where that works.
    fn launch_debugger(&mut self, config: RunConfig, terminal: bool) -> Result<(), String> {
        let custom = self.debug_adapter_setting();
        self.debug.offer = None;
        self.debug.last = Some(config.clone());
        let chosen = choose_adapter(custom.as_deref(), config.toolchain, self.services.processes.as_ref());
        let mut adapter = match chosen.or_else(|error| self.delve_off_path(config.toolchain).ok_or(error)) {
            Ok(adapter) => adapter,
            Err(error) => {
                self.offer_missing_adapter(&config);
                return Err(error);
            }
        };
        self.with_lldb_python(&mut adapter);
        let launch = launch_spec(&adapter, &config);
        adapter.command.cwd = adapter_folder(&launch).or(adapter.command.cwd);
        let way = self.terminal_way(&adapter).filter(|_| terminal);
        self.start_session(adapter, launch, Debuggee { name: config.name, way })
    }

    /// Starts `adapter` and tells it what to debug.
    pub(crate) fn start_session(&mut self, adapter: adapter::Adapter, mut launch: LaunchSpec, debuggee: Debuggee) -> Result<(), String> {
        let Debuggee { name, way } = debuggee;
        let started = self.start_adapter(&adapter, &mut launch, way)?;
        self.debug.forget_session();
        let stream = Arc::new(JsonStream::start(started.child, self.adapter_sink()));
        let session = DebugSession::new(Box::new(StreamOutbox(stream.clone())), launch);
        self.debug.print(&format!("Debugging {name} with {}", adapter.id));
        self.set_status(format!("Debugging {name}"));
        self.debug.active = Some(Active { session, stream, name, adapter: adapter.id, answered: false, way, held: way == Some(Way::Held) });

        if let Some(terminal) = started.terminal {
            self.open_debug_terminal(terminal, way);
        }

        self.dock.show("debug");
        Ok(())
    }

    /// Takes the messages of the adapter of this session to the inbox.
    fn adapter_sink(&self) -> StreamSink {
        let (outbox, waker, generation) = (self.debug.outbox.clone(), self.waker.clone(), self.debug.generation);
        Arc::new(move |event| {
            if let Ok(outbox) = outbox.lock() {
                let _ = outbox.send((generation, event));
            }

            waker();
        })
    }

    /// Asks the adapter to end the session; a second call kills it.
    pub fn stop_debug(&mut self) {
        self.debug.pending = None;
        let ending = self.debug.active.as_ref().is_some_and(|active| active.session.phase() == Phase::Ended);

        if ending || !self.with_session(DebugSession::disconnect) {
            return self.kill_debug();
        }

        if let Some(active) = &mut self.debug.active {
            active.session.mark_ended();
        }
    }

    /// Ends the session immediately.
    pub(crate) fn kill_debug(&mut self) {
        self.debug.pending = None;

        if self.debug.is_active() {
            self.end_debug("stopped");
        }
    }

    pub(crate) fn end_debug(&mut self, verdict: &str) {
        let Some(active) = self.debug.active.take() else {
            return;
        };
        active.stream.kill();
        self.debug.clear_stop();
        self.debug.threads.clear();
        self.debug.data.clear();
        self.debug.low = LowLevel::default();
        self.debug.hover = None;
        self.debug.stops += 1;
        let code = self.debug.exit_code.map(|code| format!(" (exit code {code})")).unwrap_or_default();
        let text = format!("Debug session of {} {verdict}{code}", active.name);
        self.set_status(text.clone());
        self.end_debuggee(text);
    }

    /// Resumes or steps the paused thread, or pauses the running program.
    pub fn debug_step(&mut self, kind: StepKind) -> Result<(), String> {
        let stopped = self.debug.stop.is_some();

        if !self.debug.is_active() || (kind == StepKind::Pause) == stopped {
            return Err(if stopped { "the program is already paused" } else { "the program is not paused in the debugger" }.to_string());
        }

        let thread = self.debug.stop.as_ref().map_or(self.debug.last_thread, |stop| stop.thread_id);
        let instruction = self.steps_instructions(kind);
        self.debug.step_through = if kind == StepKind::Into && !instruction { STEPS_THROUGH } else { 0 };
        self.with_session(|session| match instruction {
            true => session.step_instruction(kind, thread),
            false => session.step(kind, thread),
        });
        Ok(())
    }

    /// Adds, replaces or (with `None`) removes the breakpoint of a line.
    pub fn set_breakpoint(&mut self, path: &str, line: usize, breakpoint: Option<SourceBreakpoint>) {
        let list = self.debug.breakpoints.entry(path.to_string()).or_default();
        list.retain(|existing| existing.line != line);
        list.extend(breakpoint);
        list.sort_by_key(|breakpoint| breakpoint.line);

        if list.is_empty() {
            self.debug.breakpoints.remove(path);
        }

        self.send_breakpoints(path);

        self.save_breakpoints();
        self.request_redraw();
    }

    /// Moves the breakpoints of `path` along with edits made to its text.
    pub(crate) fn breakpoints_follow(&mut self, path: &str, changes: &[aide_text::Change]) {
        let Some(list) = self.debug.breakpoints.get_mut(path) else {
            return;
        };

        if shift::shift_breakpoints(list, changes) {
            self.send_breakpoints(path);
        }
    }

    pub fn toggle_breakpoint(&mut self, path: &str, line: usize) {
        let breakpoint = self.debug.breakpoint_at(path, line).is_none().then(|| SourceBreakpoint::at(line));
        self.set_breakpoint(path, line, breakpoint);
    }

    /// Stops every child process; called when the IDE closes.
    pub fn shutdown(&mut self) {
        self.save_breakpoints();
        self.save_session();
        self.forget_all_unsaved();
        self.kill_debug();
        self.for_each_agent(Ide::stop_agent);
        self.stop_terminal();
        self.stop_shells();
        self.stop_run();
        self.lsp.stop_all();
        self.news_seen();
    }
}

#[cfg(test)]
mod tests {
    use crate::ide::Ide;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_runner::{Action, RunConfig, Toolchain};
    use aide_workspace::MemoryFs;
    use serde_json::{json, Value};

    #[test]
    fn delve_builds_the_package_and_serves_on_a_socket() {
        let host = MockProcessHost::new().installed("dlv").on("dlv dap --listen=127.0.0.1:0", MockRun::ok(""));
        let mut ide = Ide::new(test_services_with(MemoryFs::new().with_file("/w/go.mod", "module demo\n"), host));
        ide.open_folder("/w").unwrap();
        let mut config = RunConfig::new("demo", Action::Run, Toolchain::Go).step(aide_process::CommandSpec::new("/w/.aide/bin/demo").cwd("/w"));
        config.program = Some("/w/.aide/bin/demo".into());
        config.source = Some("/w".into());
        let adapter = super::choose_adapter(None, Toolchain::Go, ide.services.processes.as_ref()).unwrap();
        let launch = super::launch_spec(&adapter, &config);
        assert_eq!((launch.program.as_str(), launch.mode.as_deref()), ("/w", Some("debug")));
        assert_eq!(super::adapter_folder(&launch).as_deref(), Some("/w"));
        let one_file = RunConfig { source: Some("/w/main.go".into()), ..config.clone() };
        assert_eq!(super::adapter_folder(&super::launch_spec(&adapter, &one_file)).as_deref(), Some("/w"), "a folder also for one file");
        config.source = None;
        assert_eq!(super::launch_spec(&adapter, &config).mode.as_deref(), Some("exec"));
        ide.debug_config(config).unwrap();
        assert!(ide.debug.console.iter().any(|line| line.contains("with dlv")));
    }

    use super::test_support::{event, paused, respond, SOURCE};

    #[test]
    fn a_stop_loads_frames_locals_and_shows_the_line() {
        let ide = paused();
        let debug = &ide.debug;
        assert!(debug.is_settled());
        assert_eq!((debug.phase(), debug.execution_point().map(|point| point.line)), ("stopped", Some(2)));
        assert_eq!(ide.editors.active_document().and_then(|document| document.path.as_deref()), Some(SOURCE));
        let names: Vec<(usize, &str, bool)> = debug.rows.iter().map(|row| (row.depth, row.variable.name.as_str(), row.expanded)).collect();
        assert_eq!(names, [(0, "Locals", true), (1, "point", false), (0, "Registers", false)]);
        assert_eq!(ide.debug_status(), "Paused in main: breakpoint");
    }

    #[test]
    fn variables_expand_and_collapse() {
        let mut ide = paused();
        ide.click_debug_tree(0, true);
        respond(&mut ide, 9, json!({ "variables": [{ "name": "x", "value": "1" }, { "name": "y", "value": "2" }] }));
        assert_eq!(ide.debug.rows.iter().map(|row| row.depth).collect::<Vec<_>>(), [0, 1, 2, 2, 0]);
        let lines: Vec<String> = ide.panel_lines("debug", 0, 9).into_iter().map(|line| line.text).collect();
        assert_eq!(lines, ["Paused in main: breakpoint", "\u{2192} main  main.c:2", "\u{25BE} point = {...}", "    x = 1", "    y = 2", "\u{25B8} Registers"]);
        ide.toggle_variable(0);
        assert_eq!(ide.debug.rows.len(), 2);
    }

    #[test]
    fn stepping_resumes_and_the_end_clears_the_session() {
        let mut ide = paused();
        assert!(ide.debug_step(aide_dap::StepKind::Pause).is_err());
        ide.debug_step(aide_dap::StepKind::Over).unwrap();
        respond(&mut ide, 9, Value::Null);
        assert_eq!((ide.debug.phase(), ide.debug.frames.len(), ide.debug.rows.len()), ("running", 0, 0));
        event(&mut ide, "output", json!({ "category": "stdout", "output": "total 4\r\n" }));
        event(&mut ide, "exited", json!({ "exitCode": 3 }));
        let stops = ide.debug.stops;
        event(&mut ide, "terminated", Value::Null);
        assert_eq!((ide.debug.phase(), ide.debug.stops), ("inactive", stops + 1));
        assert_eq!(ide.debug.console[1..], ["total 4", "Debug session of app finished (exit code 3)"]);
        assert!(ide.debug_step(aide_dap::StepKind::Continue).is_err());
    }

    #[test]
    fn toggles_breakpoints_and_keeps_watch_results() {
        let mut ide = paused();
        ide.toggle_breakpoint(SOURCE, 2);
        ide.toggle_breakpoint(SOURCE, 3);
        assert_eq!(ide.debug.breakpoints[SOURCE].iter().map(|breakpoint| breakpoint.line).collect::<Vec<_>>(), [3]);
        ide.add_watch("total * 2");
        respond(&mut ide, 11, json!({ "result": "8", "type": "int" }));
        assert_eq!(ide.panel_lines("debug", 2, 1)[0].text, "  total * 2 = 8", "watches stand above the variables");
    }
}
