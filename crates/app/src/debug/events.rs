//! What the IDE does with the debug adapter's messages.

use super::tree::{self, Filling, TreeKind};
use super::{Loading, StopInfo, VarRow};
use crate::ide::Ide;
use aide_dap::{DapEvent, Frame, Scope, Variable};
use aide_process::StreamEvent;
use serde_json::Value;

impl Ide {
    /// Applies messages from the adapter's reader threads.
    pub(crate) fn drain_debug_events(&mut self) {
        while let Ok((generation, event)) = self.debug.inbox.try_recv() {
            if generation != self.debug.generation {
                continue;
            }

            match event {
                StreamEvent::Message(message) => self.debug_message(&message),
                StreamEvent::Stderr(line) => self.debug.print(&line),
                StreamEvent::Closed => self.adapter_closed(),
            }

            self.request_redraw();
        }

        self.drain_debug_terminal();
    }

    /// The adapter's process is gone. One that never answered could not
    /// start at all, which deserves more than "exited".
    fn adapter_closed(&mut self) {
        let silent = self.debug.active.as_ref().filter(|active| !active.answered).map(|active| active.adapter.clone());

        match silent {
            Some(adapter) if self.offer_for_silent_adapter(&adapter) => self.end_debug("could not start"),
            Some(adapter) => self.end_debug(&format!(
                "could not start: {adapter} exited before answering. Run `{adapter}` in a terminal to see why \
                 (often a library it needs is missing, e.g. the Python runtime of LLDB), or set another `adapter` under [debug] in settings.toml"
            )),
            None if self.debug.phase() == "starting" && self.start_without_terminal("the debugger ended while it started it") => {}
            None => self.end_debug("ended: the debug adapter exited"),
        }
    }

    pub(crate) fn debug_message(&mut self, message: &Value) {
        let events = match &mut self.debug.active {
            Some(active) => {
                active.answered = true;
                active.session.handle(message)
            }
            None => return,
        };

        if self.retry_without_terminal(&events) {
            return;
        }

        for event in events {
            self.debug_event(event);
        }
    }

    fn debug_event(&mut self, event: DapEvent) {
        match event {
            DapEvent::Initialized => self.configure_debugger(),
            DapEvent::Stopped { thread_id, reason, description } => self.debug_stopped(StopInfo { thread_id, reason, description }),
            DapEvent::Continued => self.debug.clear_stop(),
            DapEvent::Output { category, text } if category != "telemetry" => self.debug.print(&text),
            DapEvent::Output { .. } => {}
            DapEvent::Exited { code } => self.debug.exit_code = Some(code),
            DapEvent::Terminated => self.end_debug("finished"),
            DapEvent::Breakpoints { path, breakpoints } => {
                self.debug.verified.insert(path, breakpoints);
            }
            DapEvent::Threads(threads) => self.debug.threads = threads,
            DapEvent::Stack { frames, .. } => self.debug_stack(frames),
            DapEvent::Scopes { scopes, .. } => self.debug_scopes(scopes),
            DapEvent::Variables { reference, variables } => self.debug_variables(reference, variables),
            DapEvent::Evaluated { expression, result } => self.debug_evaluated(expression, result),
            DapEvent::VariableSet { container, variable } => self.variable_was_set(container, variable),
            DapEvent::DataFound { label, id } => self.data_found(label, id),
            DapEvent::DataBreakpoints(verdicts) => self.data_verdict(&verdicts),
            DapEvent::Memory(result) => self.memory_arrived(result),
            DapEvent::Code(result) => self.code_arrived(result),
            DapEvent::RunInTerminal(request) => self.start_debuggee(request),
            DapEvent::Failed { command, message } => self.debug_failed(&command, &message),
        }
    }

    /// Sends every breakpoint, then lets the program run.
    fn configure_debugger(&mut self) {
        self.send_all_breakpoints();
        self.send_exception_stops();
        self.with_session(aide_dap::DebugSession::configuration_done);
        self.release_debuggee();
    }

    fn debug_stopped(&mut self, stop: StopInfo) {
        if self.skip_attach_stop(&stop) {
            return;
        }

        self.debug.ui.show_stop();
        let thread = stop.thread_id;
        self.set_status(format!("Paused: {}", if stop.description.is_empty() { &stop.reason } else { &stop.description }));
        let debug = &mut self.debug;
        debug.clear_stop();
        debug.last_thread = thread;
        debug.stop = Some(stop);
        debug.stops += 1;
        debug.loading = Loading { stack: true, scopes: true, locals: true };
        self.with_session(|session| {
            session.threads();
            session.stack_trace(thread);
        });
        self.clear_run_to_cursor();
        self.dock.show("debug");
    }

    fn debug_stack(&mut self, frames: Vec<Frame>) {
        self.debug.loading.stack = false;
        let with_source = frames.iter().position(|frame| frame.path.is_some());
        let stepped = self.debug.stop.as_ref().is_some_and(|stop| stop.reason == "step");
        self.debug.frames = frames;

        if stepped && with_source != Some(0) && self.step_through_sourceless() {
            return;
        }

        self.debug.step_through = 0;
        self.describe_panic();

        if self.stopped_in_break_thread() {
            return self.show_first_thread();
        }

        match self.frame_to_show(&self.debug.frames) {
            Some(index) => self.select_frame(index),
            None => self.debug.loading = Loading::default(),
        }
    }

    /// Windows pauses a program by a thread of its own that hits a
    /// breakpoint; what the program was doing is in the other threads.
    fn stopped_in_break_thread(&self) -> bool {
        const BREAKPOINT: &str = "0x80000003";
        let debug = &self.debug;
        let paused = debug.stop.as_ref().is_some_and(|stop| stop.description.contains(BREAKPOINT));
        paused && debug.frames.iter().all(|frame| frame.path.is_none()) && self.oldest_other_thread().is_some()
    }

    /// The thread the program began with, as far as the debugger tells:
    /// it numbers them (`Thread 1`), but lists them in any order.
    fn oldest_other_thread(&self) -> Option<i64> {
        let number = |name: &str| name.rsplit(' ').next().and_then(|last| last.parse::<u32>().ok()).unwrap_or(u32::MAX);
        let others = self.debug.threads.iter().filter(|thread| thread.id != self.debug.last_thread);
        others.min_by_key(|thread| number(&thread.name)).map(|thread| thread.id)
    }

    fn show_first_thread(&mut self) {
        let first = self.oldest_other_thread();

        if let Some(stop) = &mut self.debug.stop {
            (stop.reason, stop.description) = ("pause".to_string(), "paused".to_string());
        }

        if let Some(Err(error)) = first.map(|first| self.select_thread(first)) {
            self.set_status(error);
        }
    }

    /// "Step Into" landed in code without source: steps on, so that the
    /// function behind a jump table is reached; after a few tries it
    /// steps back out. False when there is nothing left to try.
    fn step_through_sourceless(&mut self) -> bool {
        let left = self.debug.step_through;
        let thread = self.debug.last_thread;

        if left == 0 {
            return false;
        }

        self.debug.step_through = left - 1;
        let kind = if left == 1 { aide_dap::StepKind::Out } else { aide_dap::StepKind::Into };
        self.with_session(|session| session.step(kind, thread));
        true
    }

    /// Shows a frame of the paused thread: its source line and variables.
    pub fn select_frame(&mut self, index: usize) {
        let Some(frame) = self.debug.frames.get(index).cloned() else {
            return;
        };
        self.debug.forget_rows();
        self.debug.frame = index;
        self.debug.ui.reveal_frame(index);
        self.debug.loading.scopes = true;
        self.debug.loading.locals = true;

        if let Some(location) = self.debug.execution_point() {
            let _ = self.open_location(&location);
        }

        self.with_session(|session| session.scopes(frame.id));
        self.evaluate_watches();
        self.refresh_low();
    }

    fn debug_scopes(&mut self, scopes: Vec<Scope>) {
        let first = scopes.iter().position(|scope| !scope.expensive && scope.reference > 0);
        let row = |scope: Scope| VarRow {
            depth: 0,
            expanded: false,
            changed: false,
            variable: Variable { name: scope.name, reference: scope.reference, ..Default::default() },
        };
        self.debug.rows = scopes.into_iter().map(row).collect();
        self.debug.loading.scopes = false;
        self.debug.loading.locals = first.is_some();

        if let Some(index) = first {
            self.toggle_variable(index);
        }

        self.load_registers();
    }

    /// Expands or collapses a row of the variables tree.
    pub fn toggle_variable(&mut self, index: usize) {
        self.toggle_tree_row(TreeKind::Variables, index);
    }

    /// Expands or collapses a row of the variables or the watches tree.
    pub fn toggle_tree_row(&mut self, kind: TreeKind, index: usize) {
        let rows = self.debug.rows_mut(kind);
        let Some(row) = rows.get_mut(index).filter(|row| row.variable.reference > 0) else {
            return;
        };
        row.expanded = !row.expanded;
        let (expanded, reference) = (row.expanded, row.variable.reference);

        if expanded {
            self.with_session(|session| session.variables(reference));
        } else {
            tree::collapse(rows, index);
        }
    }

    fn debug_variables(&mut self, reference: i64, variables: Vec<Variable>) {
        if self.registers_arrived(reference, &variables) {
            return;
        }

        let debug = &mut self.debug;
        debug.loading.locals = false;
        let variables = tree::merge_repeated(variables);

        if debug.tool_refs.remove(&reference) {
            debug.fetched.insert(reference, variables.clone());
        }

        let prefix = debug.variables_prefix();
        let filling = Filling { prefix: &prefix, memory: &debug.memory, reference, variables: variables.clone() };
        let wanted = match tree::fill(&mut debug.rows, filling) {
            Some(wanted) => Some(wanted),
            None => tree::fill(&mut debug.watch_rows, Filling { prefix: super::WATCH_PREFIX, memory: &debug.memory, reference, variables }),
        };
        self.with_session(|session| {
            for reference in wanted.into_iter().flatten() {
                session.variables(reference);
            }
        });
        self.refresh_inline_values();
    }

    /// The adapter changed a variable: its row shows the new value.
    fn variable_was_set(&mut self, container: i64, variable: Variable) {
        let rows = &mut self.debug.rows;
        let found = (0..rows.len()).find(|index| {
            let parent = tree::parent_of(rows, *index).map(|parent| rows[parent].variable.reference);
            parent == Some(container) && rows[*index].variable.name == variable.name
        });

        if let Some(index) = found {
            tree::collapse(rows, index);
            let row = &mut rows[index];
            row.variable.value = variable.value;
            row.variable.reference = variable.reference;
            row.expanded = false;
            row.changed = true;
        }

        self.evaluate_watches();
        self.refresh_inline_values();
    }

    fn debug_failed(&mut self, command: &str, message: &str) {
        self.debug.loading = Loading::default();
        self.debug.tool_refs.clear();
        self.debug.print(&format!("{command} failed: {message}"));
        self.set_status(format!("Debugger: {message}"));
        self.offer_after_failure(message);
    }
}
