use crate::low::{self, Abilities, DataBreakpoint, Instruction, Memory};
use crate::types::{self, ExceptionStops, Frame, LaunchSpec, Scope, SourceBreakpoint, StepKind, TerminalRequest, Thread, Variable, VerifiedBreakpoint};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Where the client's messages go (the adapter's standard input).
pub trait DapOutbox {
    fn send(&self, message: Value);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Handshake and launch are in progress.
    Starting,
    Running,
    Stopped,
    Ended,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DapEvent {
    /// The adapter accepts breakpoints now; answer with breakpoints and
    /// then `configuration_done`.
    Initialized,
    Stopped {
        thread_id: i64,
        reason: String,
        description: String,
    },
    Continued,
    Output {
        category: String,
        text: String,
    },
    Exited {
        code: i64,
    },
    Terminated,
    Breakpoints {
        path: String,
        breakpoints: Vec<VerifiedBreakpoint>,
    },
    Threads(Vec<Thread>),
    Stack {
        thread_id: i64,
        frames: Vec<Frame>,
    },
    Scopes {
        frame_id: i64,
        scopes: Vec<Scope>,
    },
    Variables {
        reference: i64,
        variables: Vec<Variable>,
    },
    Evaluated {
        expression: String,
        result: Result<Variable, String>,
    },
    /// The adapter changed a variable; `variable` is its new state.
    VariableSet {
        /// Reference of the scope or structure the variable belongs to.
        container: i64,
        variable: Variable,
    },
    /// The adapter's id for the data `label` names, or why it has none.
    DataFound {
        label: String,
        id: Result<String, String>,
    },
    /// The verdict on the data breakpoints, in the order they were sent.
    DataBreakpoints(Vec<VerifiedBreakpoint>),
    Memory(Result<Memory, String>),
    Code(Result<Vec<Instruction>, String>),
    /// The program is to be started in a terminal; answer with
    /// `started_in_terminal`.
    RunInTerminal(TerminalRequest),
    /// A request failed; `command` names it.
    Failed {
        command: String,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Sent {
    Initialize,
    Launch,
    SetBreakpoints(String),
    Threads,
    StackTrace(i64),
    Scopes(i64),
    Variables(i64),
    Evaluate(String),
    SetVariable { container: i64, name: String },
    DataInfo(String),
    DataBreakpoints,
    Memory(u64),
    Code,
    Other(&'static str),
}

/// One debugging session with an adapter.
pub struct DebugSession {
    outbox: Box<dyn DapOutbox>,
    seq: u64,
    pending: BTreeMap<u64, Sent>,
    launch: LaunchSpec,
    phase: Phase,
    /// Exception filters the adapter offers, and whether it can stop at
    /// functions by name.
    filters: Vec<String>,
    stops_at_functions: bool,
    abilities: Abilities,
}

impl DebugSession {
    /// Starts the handshake by sending `initialize`.
    pub fn new(outbox: Box<dyn DapOutbox>, launch: LaunchSpec) -> Self {
        let mut session = Self {
            outbox,
            seq: 0,
            pending: BTreeMap::new(),
            launch,
            phase: Phase::Starting,
            filters: Vec::new(),
            stops_at_functions: false,
            abilities: Abilities::default(),
        };
        let arguments = json!({
            "clientID": "aide",
            "clientName": "AIDE",
            "adapterID": session.launch.adapter_id,
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path",
            "supportsRunInTerminalRequest": session.launch.in_terminal,
            "supportsVariableType": true,
            "supportsMemoryReferences": true,
        });
        session.request(Sent::Initialize, "initialize", arguments);
        session
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn abilities(&self) -> Abilities {
        self.abilities
    }

    /// Records that the owner asked for the end of the session.
    pub fn mark_ended(&mut self) {
        self.phase = Phase::Ended;
    }

    fn request(&mut self, sent: Sent, command: &str, arguments: Value) {
        self.seq += 1;
        self.pending.insert(self.seq, sent);
        self.outbox.send(json!({ "seq": self.seq, "type": "request", "command": command, "arguments": arguments }));
    }

    /// Replaces the breakpoints of one source file.
    pub fn set_breakpoints(&mut self, path: &str, breakpoints: &[SourceBreakpoint]) {
        let list: Vec<Value> = breakpoints.iter().map(|breakpoint| breakpoint.to_json(self.launch.is_delve())).collect();
        let arguments = json!({ "source": { "path": path }, "breakpoints": list, "sourceModified": false });
        self.request(Sent::SetBreakpoints(path.to_string()), "setBreakpoints", arguments);
    }

    /// Stops at panics and exceptions, as far as the adapter can; what
    /// was asked for before is replaced.
    pub fn stop_at_exceptions(&mut self, stops: &ExceptionStops) {
        if self.stops_at_functions {
            let functions: Vec<Value> = stops.functions.iter().map(|name| json!({ "name": name })).collect();
            self.request(Sent::Other("setFunctionBreakpoints"), "setFunctionBreakpoints", json!({ "breakpoints": functions }));
        }

        if !self.filters.is_empty() {
            let filters: Vec<&String> = self.filters.iter().filter(|id| stops.filters.contains(&id.as_str())).collect();
            self.request(Sent::Other("setExceptionBreakpoints"), "setExceptionBreakpoints", json!({ "filters": filters }));
        }
    }

    /// Ends the configuration phase; the program starts running.
    pub fn configuration_done(&mut self) {
        self.request(Sent::Other("configurationDone"), "configurationDone", json!({}));
    }

    pub fn step(&mut self, kind: StepKind, thread_id: i64) {
        self.request(Sent::Other(kind.command()), kind.command(), json!({ "threadId": thread_id }));
    }

    /// Steps over or into one machine instruction.
    pub fn step_instruction(&mut self, kind: StepKind, thread_id: i64) {
        self.request(Sent::Other(kind.command()), kind.command(), json!({ "threadId": thread_id, "granularity": "instruction" }));
    }

    /// Asks what a data breakpoint on a value needs: on the variable
    /// `name` of `container`, or on an expression in the frame.
    pub fn find_data(&mut self, label: &str, (container, name): (Option<i64>, &str), frame_id: Option<i64>) {
        let arguments = match container {
            Some(container) => json!({ "variablesReference": container, "name": name }),
            // LLDB takes the value of an expression for the address.
            None if self.launch.adapter_id.starts_with("lldb") => json!({ "name": format!("&({name})"), "frameId": frame_id }),
            None => json!({ "name": name, "frameId": frame_id }),
        };
        self.request(Sent::DataInfo(label.to_string()), "dataBreakpointInfo", arguments);
    }

    /// Replaces the breakpoints on data.
    pub fn set_data_breakpoints(&mut self, breakpoints: &[DataBreakpoint]) {
        let list: Vec<Value> = breakpoints.iter().map(DataBreakpoint::to_json).collect();
        self.request(Sent::DataBreakpoints, "setDataBreakpoints", json!({ "breakpoints": list }));
    }

    /// Reads memory `offset` bytes from what the adapter calls `reference`,
    /// an address or a name of its own.
    pub fn read_memory(&mut self, reference: &str, (offset, count): (i64, usize)) {
        let address = low::parse_address(reference).unwrap_or(0).saturating_add_signed(offset);
        self.request(Sent::Memory(address), "readMemory", json!({ "memoryReference": reference, "offset": offset, "count": count }));
    }

    /// The machine code around `reference`: `before` instructions above
    /// it, `count` in all.
    pub fn disassemble(&mut self, reference: &str, (before, count): (usize, usize)) {
        let arguments = json!({ "memoryReference": reference, "instructionOffset": -(before as i64), "instructionCount": count, "resolveSymbols": true });
        self.request(Sent::Code, "disassemble", arguments);
    }

    pub fn threads(&mut self) {
        self.request(Sent::Threads, "threads", json!({}));
    }

    pub fn stack_trace(&mut self, thread_id: i64) {
        self.request(Sent::StackTrace(thread_id), "stackTrace", json!({ "threadId": thread_id, "startFrame": 0, "levels": 64 }));
    }

    pub fn scopes(&mut self, frame_id: i64) {
        self.request(Sent::Scopes(frame_id), "scopes", json!({ "frameId": frame_id }));
    }

    pub fn variables(&mut self, reference: i64) {
        self.request(Sent::Variables(reference), "variables", json!({ "variablesReference": reference }));
    }

    /// Evaluates an expression in a frame (`context`: `watch`, `repl` or `hover`).
    pub fn evaluate(&mut self, expression: &str, frame_id: Option<i64>, context: &str) {
        let arguments = json!({ "expression": expression, "frameId": frame_id, "context": context });
        self.request(Sent::Evaluate(expression.to_string()), "evaluate", arguments);
    }

    /// Gives the variable `name` of a scope or structure a new value.
    pub fn set_variable(&mut self, container: i64, name: &str, value: &str) {
        let arguments = json!({ "variablesReference": container, "name": name, "value": value });
        self.request(Sent::SetVariable { container, name: name.to_string() }, "setVariable", arguments);
    }

    /// Ends the session, and the debugged program unless it ran before.
    pub fn disconnect(&mut self) {
        let started = self.launch.attach.is_none() || self.launch.owned;
        self.request(Sent::Other("disconnect"), "disconnect", json!({ "terminateDebuggee": started }));
    }

    /// Processes one message from the adapter.
    pub fn handle(&mut self, message: &Value) -> Vec<DapEvent> {
        match message.get("type").and_then(Value::as_str) {
            Some("event") => self.event(message.get("event").and_then(Value::as_str).unwrap_or_default(), message.get("body").unwrap_or(&Value::Null)),
            Some("response") => self.response(message),
            Some("request") => self.asked(message),
            _ => Vec::new(),
        }
    }

    /// A request of the adapter: only for a terminal, and only when one
    /// was offered to it.
    fn asked(&mut self, message: &Value) -> Vec<DapEvent> {
        let command = message.get("command").and_then(Value::as_str).unwrap_or_default();
        let wanted = self.launch.in_terminal && command == "runInTerminal";

        match TerminalRequest::read(message).filter(|_| wanted) {
            Some(request) => vec![DapEvent::RunInTerminal(request)],
            None => {
                let seq = message.get("seq").and_then(Value::as_u64).unwrap_or(0);
                self.answer((seq, command), Err("not supported"));
                Vec::new()
            }
        }
    }

    /// Answers request `seq` of the adapter.
    fn answer(&mut self, (seq, command): (u64, &str), result: Result<Value, &str>) {
        self.seq += 1;
        let mut answer = json!({ "seq": self.seq, "type": "response", "request_seq": seq, "success": result.is_ok(), "command": command });

        match result {
            Ok(body) => answer["body"] = body,
            Err(message) => answer["message"] = json!(message),
        }

        self.outbox.send(answer);
    }

    /// The program of a [`DapEvent::RunInTerminal`] was started as a
    /// process, or could not be.
    pub fn started_in_terminal(&mut self, seq: u64, process: Result<u32, &str>) {
        self.answer((seq, "runInTerminal"), process.map(|id| json!({ "processId": id })));
    }

    fn event(&mut self, name: &str, body: &Value) -> Vec<DapEvent> {
        let text = |key: &str| body.get(key).and_then(Value::as_str).unwrap_or_default().to_string();

        match name {
            "initialized" => vec![DapEvent::Initialized],
            "stopped" => {
                self.phase = Phase::Stopped;
                vec![DapEvent::Stopped {
                    thread_id: body.get("threadId").and_then(Value::as_i64).unwrap_or(0),
                    reason: text("reason"),
                    description: described(&text("description"), &text("text")),
                }]
            }
            "continued" => {
                self.phase = Phase::Running;
                vec![DapEvent::Continued]
            }
            "output" => vec![DapEvent::Output { category: text("category"), text: text("output") }],
            "exited" => vec![DapEvent::Exited { code: body.get("exitCode").and_then(Value::as_i64).unwrap_or(0) }],
            "terminated" => {
                self.phase = Phase::Ended;
                vec![DapEvent::Terminated]
            }
            _ => Vec::new(),
        }
    }

    fn response(&mut self, message: &Value) -> Vec<DapEvent> {
        let Some(sent) = message.get("request_seq").and_then(Value::as_u64).and_then(|seq| self.pending.remove(&seq)) else {
            return Vec::new();
        };
        let body = message.get("body").unwrap_or(&Value::Null);

        if message.get("success").and_then(Value::as_bool) != Some(true) {
            return self.failure(sent, message, body);
        }

        match sent {
            Sent::Initialize => {
                self.read_capabilities(body);
                let arguments = self.launch.arguments();
                self.request(Sent::Launch, self.launch.command(), arguments);
                Vec::new()
            }
            Sent::Launch => {
                self.phase = if self.phase == Phase::Starting { Phase::Running } else { self.phase };
                Vec::new()
            }
            Sent::SetBreakpoints(path) => vec![DapEvent::Breakpoints { path, breakpoints: types::verified(body) }],
            Sent::Threads => vec![DapEvent::Threads(types::threads(body))],
            Sent::StackTrace(thread_id) => vec![DapEvent::Stack { thread_id, frames: types::frames(body) }],
            Sent::Scopes(frame_id) => vec![DapEvent::Scopes { frame_id, scopes: types::scopes(body) }],
            Sent::Variables(reference) => vec![DapEvent::Variables { reference, variables: types::variables(body) }],
            Sent::Evaluate(expression) => vec![DapEvent::Evaluated { result: Ok(result_of(expression.clone(), body, "result")), expression }],
            Sent::SetVariable { container, name } => {
                vec![DapEvent::VariableSet { container, variable: result_of(name, body, "value") }]
            }
            Sent::DataInfo(label) => vec![DapEvent::DataFound { label, id: low::data_id(body) }],
            Sent::DataBreakpoints => vec![DapEvent::DataBreakpoints(types::verified(body))],
            Sent::Memory(asked) => vec![DapEvent::Memory(Ok(low::memory(body, asked)))],
            Sent::Code => vec![DapEvent::Code(Ok(low::instructions(body)))],
            Sent::Other(command) => self.acknowledged(command),
        }
    }

    fn read_capabilities(&mut self, body: &Value) {
        self.abilities = Abilities::read(body);
        let filters = body.get("exceptionBreakpointFilters").and_then(Value::as_array).into_iter().flatten();
        self.filters = filters.filter_map(|filter| filter.get("filter").and_then(Value::as_str)).map(str::to_string).collect();
        self.stops_at_functions = body.get("supportsFunctionBreakpoints").and_then(Value::as_bool) == Some(true);
    }

    fn acknowledged(&mut self, command: &str) -> Vec<DapEvent> {
        if matches!(command, "continue" | "next" | "stepIn" | "stepOut") {
            self.phase = Phase::Running;
            return vec![DapEvent::Continued];
        }

        Vec::new()
    }

    fn failure(&mut self, sent: Sent, message: &Value, body: &Value) -> Vec<DapEvent> {
        let detail = body.get("error").and_then(|error| error.get("format")).and_then(Value::as_str);
        let text = detail.or_else(|| message.get("message").and_then(Value::as_str)).unwrap_or("request failed").to_string();

        match sent {
            Sent::Evaluate(expression) => vec![DapEvent::Evaluated { expression, result: Err(text) }],
            Sent::DataInfo(label) => vec![DapEvent::DataFound { label, id: Err(text) }],
            Sent::Memory(_) => vec![DapEvent::Memory(Err(text))],
            Sent::Code => vec![DapEvent::Code(Err(text))],
            Sent::Initialize | Sent::Launch => {
                self.phase = Phase::Ended;
                vec![DapEvent::Failed { command: "launch".into(), message: text }, DapEvent::Terminated]
            }
            Sent::SetVariable { name, .. } => vec![DapEvent::Failed { command: format!("set {name}"), message: text }],
            other => vec![DapEvent::Failed { command: format!("{other:?}"), message: text }],
        }
    }
}

/// Why the program stopped: Delve puts the words of a panic beside the
/// description.
fn described(description: &str, text: &str) -> String {
    match (description.is_empty(), text.is_empty() || text == description) {
        (_, true) => description.to_string(),
        (true, false) => text.to_string(),
        (false, false) => format!("{description}: {}", text.trim_matches('"')),
    }
}

/// The value an answer carries under `key`.
fn result_of(name: String, body: &Value, key: &str) -> Variable {
    Variable {
        name,
        value: types::text(body, key),
        type_name: types::text(body, "type"),
        reference: types::int(body, "variablesReference"),
        memory: types::reference(body, "memoryReference"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Sent2(Rc<RefCell<Vec<Value>>>);

    impl DapOutbox for Sent2 {
        fn send(&self, message: Value) {
            self.0.borrow_mut().push(message);
        }
    }

    impl Sent2 {
        fn last(&self) -> Value {
            self.0.borrow().last().cloned().unwrap()
        }

        fn commands(&self) -> Vec<String> {
            self.0.borrow().iter().map(|message| message["command"].as_str().unwrap_or_default().to_string()).collect()
        }
    }

    fn ok(session: &mut DebugSession, sent: &Sent2, body: Value) -> Vec<DapEvent> {
        let last = sent.last();
        session.handle(&json!({ "type": "response", "request_seq": last["seq"], "success": true, "command": last["command"], "body": body }))
    }

    fn event(session: &mut DebugSession, name: &str, body: Value) -> Vec<DapEvent> {
        session.handle(&json!({ "type": "event", "event": name, "body": body }))
    }

    fn started() -> (DebugSession, Sent2) {
        let sent = Sent2::default();
        let launch = LaunchSpec {
            env: vec![],
            adapter_id: "lldb-dap".into(),
            program: "/w/app".into(),
            args: vec!["x".into()],
            cwd: Some("/w".into()),
            ..Default::default()
        };
        let mut session = DebugSession::new(Box::new(sent.clone()), launch);
        assert!(ok(&mut session, &sent, json!({ "supportsConfigurationDoneRequest": true })).is_empty());
        assert_eq!(sent.last()["arguments"]["program"], "/w/app");
        assert_eq!(event(&mut session, "initialized", Value::Null), [DapEvent::Initialized]);
        (session, sent)
    }

    #[test]
    fn handshake_launches_then_configures() {
        let (mut session, sent) = started();
        session.set_breakpoints(
            "/w/main.c",
            &[SourceBreakpoint::at(5), SourceBreakpoint { line: 9, condition: Some("i > 2".into()), log_message: None, hits: None }],
        );
        assert_eq!(sent.last()["arguments"]["breakpoints"], json!([{ "line": 5 }, { "line": 9, "condition": "i > 2" }]));
        let events =
            ok(&mut session, &sent, json!({ "breakpoints": [{ "verified": true, "line": 5 }, { "verified": false, "line": 9, "message": "no code" }] }));
        let expected = vec![
            VerifiedBreakpoint { line: 5, verified: true, message: String::new() },
            VerifiedBreakpoint { line: 9, verified: false, message: "no code".into() },
        ];
        assert_eq!(events, [DapEvent::Breakpoints { path: "/w/main.c".into(), breakpoints: expected }]);
        session.configuration_done();
        assert_eq!(sent.commands(), ["initialize", "launch", "setBreakpoints", "configurationDone"]);
        assert_eq!(session.phase(), Phase::Starting);
    }

    #[test]
    fn exceptions_stop_as_far_as_the_adapter_can() {
        let sent = Sent2::default();
        let mut session = DebugSession::new(Box::new(sent.clone()), LaunchSpec { attach: Some(9), ..Default::default() });
        let filters = json!([{ "filter": "unrecovered-panic" }, { "filter": "cpp_catch" }]);
        ok(&mut session, &sent, json!({ "supportsFunctionBreakpoints": true, "exceptionBreakpointFilters": filters }));
        assert_eq!((sent.last()["command"].clone(), sent.last()["arguments"]["pid"].clone()), (json!("attach"), json!(9)));
        session.stop_at_exceptions(&ExceptionStops { functions: &["rust_panic"], filters: &["unrecovered-panic", "throw"] });
        assert_eq!(sent.commands()[2..], ["setFunctionBreakpoints", "setExceptionBreakpoints"]);
        assert_eq!(sent.last()["arguments"]["filters"], json!(["unrecovered-panic"]));
        session.disconnect();
        assert_eq!(sent.last()["arguments"]["terminateDebuggee"], false, "the program ran before");
        let stopped = event(&mut session, "stopped", json!({ "reason": "exception", "description": "panic", "text": "\"index out of range\"" }));
        assert_eq!(stopped, [DapEvent::Stopped { thread_id: 0, reason: "exception".into(), description: "panic: index out of range".into() }]);
    }

    #[test]
    fn a_program_is_started_in_a_terminal_when_the_adapter_asks() {
        let sent = Sent2::default();
        let mut session = DebugSession::new(Box::new(sent.clone()), LaunchSpec { in_terminal: true, program: "/w/app".into(), ..Default::default() });
        assert_eq!(sent.last()["arguments"]["supportsRunInTerminalRequest"], true);
        ok(&mut session, &sent, json!({}));
        assert_eq!(sent.last()["arguments"]["runInTerminal"], true);
        let arguments = json!({ "kind": "integrated", "cwd": "/w", "args": ["lldb-dap", "--launch-target", "/w/app"], "env": { "A": "1", "B": null } });
        let request = json!({ "type": "request", "seq": 7, "command": "runInTerminal", "arguments": arguments });
        let args = vec!["--launch-target".into(), "/w/app".into()];
        let wanted = TerminalRequest { seq: 7, program: "lldb-dap".into(), args, cwd: Some("/w".into()), env: vec![("A".into(), "1".into())] };
        assert_eq!(session.handle(&request), [DapEvent::RunInTerminal(wanted)]);
        session.started_in_terminal(7, Ok(42));
        assert_eq!(
            (sent.last()["request_seq"].clone(), sent.last()["success"].clone(), sent.last()["body"].clone()),
            (json!(7), json!(true), json!({ "processId": 42 }))
        );
        session.started_in_terminal(7, Err("no such program"));
        assert_eq!((sent.last()["success"].clone(), sent.last()["message"].clone()), (json!(false), json!("no such program")));
    }

    #[test]
    fn a_process_started_for_the_session_ends_with_it_and_no_terminal_is_given_unasked() {
        let sent = Sent2::default();
        let mut session = DebugSession::new(Box::new(sent.clone()), LaunchSpec { attach: Some(9), owned: true, ..Default::default() });
        assert!(session.handle(&json!({ "type": "request", "seq": 1, "command": "runInTerminal", "arguments": { "args": ["sh"] } })).is_empty());
        assert_eq!((sent.last()["success"].clone(), sent.last()["message"].clone()), (json!(false), json!("not supported")));
        session.disconnect();
        assert_eq!(sent.last()["arguments"]["terminateDebuggee"], true);
    }

    #[test]
    fn a_variable_gets_a_new_value() {
        let (mut session, sent) = started();
        session.set_variable(40, "limit", "25");
        assert_eq!(
            (sent.last()["command"].clone(), sent.last()["arguments"].clone()),
            (json!("setVariable"), json!({ "variablesReference": 40, "name": "limit", "value": "25" }))
        );
        let events = ok(&mut session, &sent, json!({ "value": "25", "type": "int" }));
        let variable = Variable { name: "limit".into(), value: "25".into(), type_name: "int".into(), ..Default::default() };
        assert_eq!(events, [DapEvent::VariableSet { container: 40, variable }]);
    }

    #[test]
    fn follows_stops_steps_and_exit() {
        let (mut session, sent) = started();
        let stopped = event(&mut session, "stopped", json!({ "reason": "breakpoint", "threadId": 3, "description": "breakpoint 1.1" }));
        assert_eq!(stopped, [DapEvent::Stopped { thread_id: 3, reason: "breakpoint".into(), description: "breakpoint 1.1".into() }]);
        assert_eq!(session.phase(), Phase::Stopped);
        session.stack_trace(3);
        let frames = ok(
            &mut session,
            &sent,
            json!({ "stackFrames": [{ "id": 11, "name": "mean", "source": { "path": "C:\\w\\stats.c" }, "line": 6, "column": 9 }, { "id": 12, "name": "start", "source": { "path": "app.exe`0x1", "sourceReference": 7 }, "line": 0, "column": 0 }] }),
        );
        let DapEvent::Stack { frames, .. } = &frames[0] else { panic!("expected a stack") };
        assert_eq!((frames[0].path.as_deref(), frames[0].line, frames[1].path.as_deref()), (Some("C:/w/stats.c"), 6, None));
        session.step(StepKind::Over, 3);
        assert_eq!(sent.last()["command"], "next");
        assert_eq!(ok(&mut session, &sent, Value::Null), [DapEvent::Continued]);
        assert_eq!(session.phase(), Phase::Running);
        assert_eq!(event(&mut session, "exited", json!({ "exitCode": 2 })), [DapEvent::Exited { code: 2 }]);
        assert_eq!(event(&mut session, "terminated", Value::Null), [DapEvent::Terminated]);
        assert_eq!(session.phase(), Phase::Ended);
    }

    #[test]
    fn asks_for_data_breakpoints_memory_and_machine_code() {
        let sent = Sent2::default();
        let mut session = DebugSession::new(Box::new(sent.clone()), LaunchSpec { adapter_id: "dlv".into(), ..Default::default() });
        ok(&mut session, &sent, json!({ "supportsDataBreakpoints": true, "supportsDisassembleRequest": true }));
        assert_eq!(session.abilities(), Abilities { data_breakpoints: true, disassemble: true, ..Default::default() });
        session.set_breakpoints("/w/a.go", &[SourceBreakpoint { hits: Some(3), ..SourceBreakpoint::at(1) }]);
        assert_eq!(sent.last()["arguments"]["breakpoints"][0]["hitCondition"], ">= 3");
        assert_eq!(SourceBreakpoint { hits: Some(3), ..SourceBreakpoint::at(1) }.to_json(false)["hitCondition"], "3");
        session.find_data("point.x", (Some(9), "x"), Some(1));
        assert_eq!(sent.last()["arguments"], json!({ "variablesReference": 9, "name": "x" }));
        let found = ok(&mut session, &sent, json!({ "dataId": "a/4", "description": "4 bytes" }));
        assert_eq!(found, [DapEvent::DataFound { label: "point.x".into(), id: Ok("a/4".into()) }]);
        session.set_data_breakpoints(&[DataBreakpoint { id: "a/4".into(), label: "point.x".into() }]);
        assert_eq!(sent.last()["arguments"]["breakpoints"], json!([{ "dataId": "a/4", "accessType": "write" }]));
        session.read_memory("0xf0", (15, 2));
        assert_eq!(sent.last()["arguments"], json!({ "memoryReference": "0xf0", "offset": 15, "count": 2 }));
        assert_eq!(ok(&mut session, &sent, json!({ "data": "AQI=" })), [DapEvent::Memory(Ok(Memory { address: 255, bytes: vec![1, 2] }))]);
        session.disassemble("0x40", (8, 20));
        assert_eq!((sent.last()["arguments"]["instructionOffset"].clone(), sent.last()["arguments"]["instructionCount"].clone()), (json!(-8), json!(20)));
        session.step_instruction(StepKind::Into, 3);
        assert_eq!(sent.last()["arguments"]["granularity"], "instruction");
    }

    #[test]
    fn reads_scopes_variables_and_evaluations() {
        let (mut session, sent) = started();
        session.scopes(11);
        let scopes = ok(&mut session, &sent, json!({ "scopes": [{ "name": "Locals", "variablesReference": 100, "expensive": false }] }));
        assert_eq!(scopes, [DapEvent::Scopes { frame_id: 11, scopes: vec![Scope { name: "Locals".into(), reference: 100, expensive: false }] }]);
        session.variables(100);
        let variables = ok(&mut session, &sent, json!({ "variables": [{ "name": "total", "value": "4.5", "type": "double", "variablesReference": 0 }] }));
        assert_eq!(
            variables,
            [DapEvent::Variables {
                reference: 100,
                variables: vec![Variable { name: "total".into(), value: "4.5".into(), type_name: "double".into(), ..Default::default() }]
            }]
        );
        session.evaluate("total * 2", Some(11), "watch");
        let last = sent.last();
        let failed = session.handle(&json!({ "type": "response", "request_seq": last["seq"], "success": false, "message": "no symbol", "body": { "error": { "format": "use of undeclared identifier" } } }));
        assert_eq!(failed, [DapEvent::Evaluated { expression: "total * 2".into(), result: Err("use of undeclared identifier".into()) }]);
    }

    #[test]
    fn reports_launch_failure_and_refuses_reverse_requests() {
        let sent = Sent2::default();
        let mut session = DebugSession::new(Box::new(sent.clone()), LaunchSpec::default());
        ok(&mut session, &sent, Value::Null);
        let last = sent.last();
        let events = session.handle(&json!({ "type": "response", "request_seq": last["seq"], "success": false, "message": "no such file" }));
        assert_eq!(events, [DapEvent::Failed { command: "launch".into(), message: "no such file".into() }, DapEvent::Terminated]);
        session.handle(&json!({ "type": "request", "seq": 40, "command": "runInTerminal", "arguments": {} }));
        assert_eq!((sent.last()["success"].clone(), sent.last()["request_seq"].clone()), (json!(false), json!(40)));
    }
}
