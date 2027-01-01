//! The terminal of the program that is debugged. How it gets one depends
//! on the debugger: Delve runs in the terminal itself and shares it with
//! the program; on Windows AIDE starts the program held, for LLDB to
//! attach to; elsewhere LLDB asks for the program to be started in one.
//! What the program writes stands in the console of the Debug window,
//! which is also where it is typed to.

use super::adapter::Adapter;
use super::ui::DebugView;
use super::{DebugState, StopInfo, MAX_CONSOLE};
use crate::console::{Console, Transcript};
use crate::ide::Ide;
use aide_dap::{DapEvent, LaunchSpec, StepKind, TerminalRequest};
use aide_process::{CommandSpec, ProcessError, PtySize, SharedChild, SharedPty};

/// What Windows calls the stop of a program a debugger attached to.
const ATTACHED: &str = "0x80000003";

/// How a program that is debugged gets a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// The debugger runs in the terminal and shares it.
    Shared,
    /// AIDE starts the program, which waits for the debugger.
    Held,
    /// The debugger asks for the program to be started.
    Asked,
}

/// How that works for a program debugged with `adapter`; `holds`: the
/// system can start programs held.
fn way_of(adapter: &Adapter, holds: bool) -> Option<Way> {
    match (adapter.is_delve() && adapter.serves, adapter.is_lldb()) {
        (true, _) => Some(Way::Shared),
        (_, true) => Some(if holds { Way::Held } else { Way::Asked }),
        _ => None,
    }
}

/// An adapter that was started, and the terminal it or its program has.
pub(super) struct Started {
    pub child: SharedChild,
    pub terminal: Option<(SharedPty, PtySize)>,
}

fn held_program(launch: &LaunchSpec) -> CommandSpec {
    CommandSpec { cwd: launch.cwd.clone(), env: launch.env.clone(), held: true, ..CommandSpec::new(launch.program.clone()).args(launch.args.clone()) }
}

impl DebugState {
    /// Adds a message of the debugger.
    pub(crate) fn print(&mut self, text: &str) {
        self.say(text);
    }

    /// Whether the session has ended and all it wrote is in the console.
    pub(crate) fn is_over(&self) -> bool {
        self.phase() == "inactive" && self.farewell.is_none()
    }
}

impl Transcript for DebugState {
    fn terminal(&mut self) -> &mut Console {
        &mut self.terminal
    }

    fn line_count(&self) -> usize {
        self.console.len()
    }

    fn push_line(&mut self, text: String) {
        if self.console.len() >= MAX_CONSOLE {
            self.console.drain(..MAX_CONSOLE / 10);
            self.terminal.lines_dropped(MAX_CONSOLE / 10);
        }

        self.console.push(text);
    }

    fn take_back(&mut self, count: usize) {
        self.console.truncate(self.console.len().saturating_sub(count));
    }
}

impl Ide {
    /// How the program gets a terminal. Without one it would read the
    /// messages that are meant for the debugger.
    pub(super) fn terminal_way(&self, adapter: &Adapter) -> Option<Way> {
        way_of(adapter, self.services.system.holds_programs())
    }

    /// Starts `adapter`, and before it the program it is to attach to.
    pub(super) fn start_adapter(&self, adapter: &Adapter, launch: &mut LaunchSpec, way: Option<Way>) -> Result<Started, String> {
        let processes = &self.services.processes;
        let size = self.program_size(&self.debug.terminal);
        let failed = |error: ProcessError| format!("could not start {}: {error}", adapter.id);

        if way == Some(Way::Shared) {
            let serving = processes.spawn_serving_pty(&adapter.command, size).map_err(failed)?;
            return Ok(Started { child: serving.connection, terminal: Some((serving.terminal, size)) });
        }

        let mut terminal = None;
        launch.in_terminal = way == Some(Way::Asked);

        if way == Some(Way::Held) {
            let pty = processes.spawn_pty(&held_program(launch), size).map_err(|error| error.to_string())?;
            (launch.attach, launch.owned) = (Some(pty.id()), true);
            terminal = Some((pty, size));
        }

        // Without an adapter the terminal is dropped, which ends the program.
        let child = if adapter.serves { processes.spawn_serving(&adapter.command) } else { processes.spawn(&adapter.command) };
        Ok(Started { child: child.map_err(failed)?, terminal })
    }

    /// Shows the terminal of the session that starts, in the console until
    /// the program pauses. Delve's greeting stands in its first line.
    pub(super) fn open_debug_terminal(&mut self, (pty, size): (SharedPty, PtySize), way: Option<Way>) {
        let session = self.term_on(pty, size);
        self.debug.terminal.open(session, usize::from(way == Some(Way::Shared)));
        self.debug.ui.view = DebugView::Console;
        self.debug.ui.until_stop = true;
    }

    /// The debugger wants the program to be started in a terminal.
    pub(super) fn start_debuggee(&mut self, request: TerminalRequest) {
        let spec = CommandSpec { cwd: request.cwd, env: request.env, ..CommandSpec::new(request.program).args(request.args) };
        let size = self.program_size(&self.debug.terminal);
        let started = self.services.processes.spawn_pty(&spec, size).map_err(|error| error.to_string());
        let id = started.as_ref().map(|pty| pty.id()).map_err(String::as_str);
        self.with_session(|session| session.started_in_terminal(request.seq, id));

        if let Ok(pty) = started {
            self.open_debug_terminal((pty, size), Some(Way::Asked));
        }
    }

    /// The breakpoints are set: a program that was held may run.
    pub(super) fn release_debuggee(&self) {
        if let Some(session) = &self.debug.terminal.session {
            session.release();
        }
    }

    /// Windows stops a program once when a debugger attaches, before it
    /// has done anything; one that was held goes on.
    pub(super) fn skip_attach_stop(&mut self, stop: &StopInfo) -> bool {
        let held = self.debug.active.as_mut().is_some_and(|active| stop.description.contains(ATTACHED) && std::mem::take(&mut active.held));

        if held {
            self.with_session(|session| session.step(StepKind::Continue, stop.thread_id));
        }

        held
    }

    /// A debugger that could not get hold of the program in its terminal
    /// starts it again without one. False when something else failed.
    pub(super) fn retry_without_terminal(&mut self, events: &[DapEvent]) -> bool {
        let reason = events.iter().find_map(|event| match event {
            DapEvent::Failed { command, message } if command == "launch" => Some(message.clone()),
            _ => None,
        });
        reason.is_some_and(|reason| self.start_without_terminal(&reason))
    }

    /// The same for an adapter that ended while it started the program.
    pub(super) fn start_without_terminal(&mut self, reason: &str) -> bool {
        let by_terminal = self.debug.active.as_ref().is_some_and(|active| matches!(active.way, Some(Way::Held | Way::Asked)));
        let Some(config) = self.debug.last.clone().filter(|_| by_terminal) else {
            return false;
        };
        self.kill_debug();
        let started = self.launch_debugger(config, false);
        self.debug.print(&format!("The program runs without a terminal and cannot be typed to: {reason}"));
        self.status_of(started);
        true
    }

    /// Takes what the program wrote, and its end.
    pub(super) fn drain_debug_terminal(&mut self) {
        // Looked at first: the last output was written before the end.
        let Some(ended) = self.debug.terminal.session.as_mut().map(|session| session.notice_end()) else {
            return;
        };
        let taken = self.take_turns(|ide| ide.debug.take_written());
        self.debug.show_screen();

        if self.debug.stop.as_ref().is_some_and(|stop| stop.description == "panic") {
            self.describe_panic();
        }

        if let Some(code) = ended.filter(|_| taken) {
            self.debug.close_terminal(code);
            let farewell = self.debug.farewell.take();
            farewell.into_iter().for_each(|text| self.debug.print(&text));
            self.request_redraw();
        }
    }

    /// Ends the program in the terminal, and says so behind its last line.
    pub(super) fn end_debuggee(&mut self, farewell: String) {
        match &self.debug.terminal.session {
            Some(session) => {
                session.kill();
                self.debug.farewell = Some(farewell);
            }
            None => self.debug.print(&farewell),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{event, respond, services, started, SOURCE};
    use super::*;
    use crate::console::tests::until;
    use crate::ide::Focus;
    use crate::services::{TestSystem, ThreadBackground};
    use aide_process::{MockProcessHost, MockPty, MockRun};
    use aide_runner::{RunConfig, Toolchain};
    use aide_ui::{InputEvent, KeyPress, Modifiers};
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};

    type Ptys = Arc<Mutex<Vec<Arc<MockPty>>>>;

    fn asking(text: &str) -> MockRun {
        MockRun { lasts: true, ..MockRun::ok(text) }
    }

    fn host() -> MockProcessHost {
        MockProcessHost::new().installed("lldb-dap").on("lldb-dap", MockRun::lasting())
    }

    /// A session with LLDB on Windows whose program asks for a number.
    fn held() -> (Ide, Ptys) {
        let host = host().on("/w/app one", asking("Hello\nNumber: "));
        let ptys = host.ptys.clone();
        let mut services = services(host);
        services.system = Arc::new(TestSystem { holds_programs: true, ..Default::default() });
        services.background = Arc::new(ThreadBackground);
        let mut ide = started(services);
        respond(&mut ide, 1, json!({}));
        event(&mut ide, "initialized", Value::Null);
        until(&mut ide, |ide| ide.debug.terminal.cursor.is_some());
        (ide, ptys)
    }

    fn console(ide: &Ide) -> Vec<&str> {
        ide.debug.console.iter().map(String::as_str).collect()
    }

    #[test]
    fn a_program_gets_its_terminal_as_its_debugger_allows() {
        let way = |program: &str, holds| {
            let command = [program.to_string()];
            way_of(&super::super::choose_adapter(Some(&command), Toolchain::File, &MockProcessHost::new()).unwrap(), holds)
        };
        assert_eq!((way("lldb-dap", false), way("C:\\LLVM\\bin\\lldb-dap.exe", true)), (Some(Way::Asked), Some(Way::Held)));
        assert_eq!((way("gdb", false), way("python", true)), (None, None));
        assert_eq!(way_of(&Adapter::delve_at("/go/bin/dlv"), true), Some(Way::Shared));
    }

    #[test]
    fn a_held_program_runs_once_the_breakpoints_are_set_and_is_typed_to() {
        let (mut ide, ptys) = held();
        let program = ptys.lock().unwrap()[0].clone();
        assert!(program.was_released());
        event(&mut ide, "stopped", json!({ "reason": "exception", "threadId": 9, "description": "Exception 0x80000003 encountered at address 0x7f" }));
        assert!(ide.debug.stop.is_none(), "the stop of the attaching is skipped");
        assert_eq!(console(&ide), ["Debugging app with lldb-dap", "Hello", "Number:"]);
        ide.focus = Focus::Panel("debug".into());
        ide.handle_input(InputEvent::Key(KeyPress { key: aide_ui::Key::Char('7'), modifiers: Modifiers::NONE, text: Some("7".into()) }));
        ide.handle_input(InputEvent::Key(KeyPress { key: aide_ui::Key::Enter, modifiers: Modifiers::NONE, text: None }));
        assert_eq!(program.typed(), "7\r");
        assert!(ide.debug.terminal.send_text("8\n") && program.typed() == "7\r8\r");
        event(&mut ide, "stopped", json!({ "reason": "breakpoint", "threadId": 9 }));
        assert_eq!((ide.debug.phase(), ide.debug.ui.view), ("stopped", DebugView::Variables), "the variables are shown when it pauses");
    }

    #[test]
    fn messages_stand_where_they_came_and_the_end_behind_all() {
        let (mut ide, ptys) = held();
        event(&mut ide, "output", json!({ "category": "console", "output": "loaded a library\n" }));
        assert_eq!(console(&ide)[1..], ["Hello", "loaded a library", "Number:"]);
        assert_eq!(ide.debug.terminal.cursor, Some((3, 8)));
        ide.debug.written(b"5\r\n");
        ide.debug.print("logged");

        for number in 0..40 {
            ide.debug.written(format!("line {number}\r\n").as_bytes());
        }

        ide.debug.show_screen();
        assert_eq!(console(&ide)[1..6], ["Hello", "loaded a library", "Number: 5", "logged", "line 0"]);
        event(&mut ide, "exited", json!({ "exitCode": 3 }));
        event(&mut ide, "terminated", Value::Null);
        assert_eq!((ide.debug.phase(), ptys.lock().unwrap()[0].was_killed()), ("inactive", true));
        until(&mut ide, |ide| ide.debug.is_over());
        assert_eq!(console(&ide)[44..], ["line 39", "Debug session of app finished (exit code 3)"]);
        assert!(!ide.debug.terminal.send_text("x"));
    }

    #[test]
    fn delve_shares_its_terminal_and_its_greeting_is_left_out() {
        let served = MockRun { stderr: "DAP server listening at: 127.0.0.1:0\nNumber: ".into(), ..MockRun::lasting() };
        let host = MockProcessHost::new().installed("dlv").on("dlv dap", served);
        let mut services = services(host);
        services.background = Arc::new(ThreadBackground);
        let mut ide = Ide::new(services);
        let mut config = RunConfig::new("demo", aide_runner::Action::Run, Toolchain::Go).step(CommandSpec::new("/w/demo"));
        (config.program, config.source) = (Some("/w/demo".into()), Some("/w".into()));
        ide.debug_config(config).unwrap();
        until(&mut ide, |ide| ide.debug.console.len() > 1);
        assert_eq!((console(&ide), ide.debug.terminal.cursor), (vec!["Debugging demo with dlv", "Number:"], Some((1, 8))));
        ide.kill_debug();
    }

    #[test]
    fn lldb_asks_for_a_terminal_where_programs_are_not_held() {
        let host = host().on("lldb-launcher", asking("Number: "));
        let ptys = host.ptys.clone();
        let mut services = services(host);
        services.background = Arc::new(ThreadBackground);
        let mut ide = started(services);
        respond(&mut ide, 1, json!({}));
        let arguments = json!({ "args": ["lldb-launcher", "--launch-target", "/w/app"], "cwd": "/w" });
        ide.debug_message(&json!({ "type": "request", "seq": 4, "command": "runInTerminal", "arguments": arguments }));
        until(&mut ide, |ide| ide.debug.terminal.cursor.is_some());
        assert_eq!((console(&ide)[1..].to_vec(), ptys.lock().unwrap().len()), (vec!["Number:"], 1));
        ide.kill_debug();
    }

    #[test]
    fn a_debugger_that_cannot_use_the_terminal_starts_the_program_without() {
        let mut ide = started(services(host()));
        respond(&mut ide, 1, json!({}));
        ide.debug_message(&json!({ "type": "response", "request_seq": 2, "success": false, "message": "attach is not allowed" }));
        assert_eq!(ide.debug.phase(), "starting");
        assert!(console(&ide)[1].ends_with("cannot be typed to: attach is not allowed"), "{:?}", console(&ide));
        respond(&mut ide, 1, json!({}));
        ide.debug_message(&json!({ "type": "response", "request_seq": 2, "success": false, "message": "no such file" }));
        assert_eq!((ide.debug.phase(), ide.debug.breakpoints[SOURCE].len()), ("inactive", 1), "it is tried once");
    }
}
