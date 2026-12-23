use crate::types::{self, ExceptionStops, Frame, LaunchSpec, Scope, SourceBreakpoint, StepKind, Thread, Variable, VerifiedBreakpoint};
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
}

impl DebugSession {
    /// Starts the handshake by sending `initialize`.
    pub fn new(outbox: Box<dyn DapOutbox>, launch: LaunchSpec) -> Self {
        let mut session = Self { outbox, seq: 0, pending: BTreeMap::new(), launch, phase: Phase::Starting, filters: Vec::new(), stops_at_functions: false };
        let arguments = json!({
            "clientID": "aide",
            "clientName": "AIDE",
            "adapterID": session.launch.adapter_id,
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path",
            "supportsRunInTerminalRequest": false,
            "supportsVariableType": true,
        });
        session.request(Sent::Initialize, "initialize", arguments);
        session
    }

    pub fn phase(&self) -> Phase {
        self.phase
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
        let list: Vec<Value> = breakpoints.iter().map(SourceBreakpoint::to_json).collect();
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
        let started = self.launch.attach.is_none();
        self.request(Sent::Other("disconnect"), "disconnect", json!({ "terminateDebuggee": started }));
    }

    /// Processes one message from the adapter.
    pub fn handle(&mut self, message: &Value) -> Vec<DapEvent> {
        match message.get("type").and_then(Value::as_str) {
            Some("event") => self.event(message.get("event").and_then(Value::as_str).unwrap_or_default(), message.get("body").unwrap_or(&Value::Null)),
            Some("response") => self.response(message),
            Some("request") => {
                self.refuse(message);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Reverse requests such as `runInTerminal` are not supported.
    fn refuse(&mut self, message: &Value) {
        self.seq += 1;
        let command = message.get("command").cloned().unwrap_or(Value::Null);
        self.outbox.send(
            json!({ "seq": self.seq, "type": "response", "request_seq": message.get("seq"), "success": false, "command": command, "message": "not supported" }),
        );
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
            Sent::Evaluate(expression) => vec![DapEvent::Evaluated { result: Ok(evaluated(&expression, body)), expression }],
            Sent::SetVariable { container, name } => {
                let text = |key: &str| body.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
                let reference = body.get("variablesReference").and_then(Value::as_i64).unwrap_or(0);
                vec![DapEvent::VariableSet { container, variable: Variable { name, value: text("value"), type_name: text("type"), reference } }]
            }
            Sent::Other(command) => self.acknowledged(command),
        }
    }

    fn read_capabilities(&mut self, body: &Value) {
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

fn evaluated(expression: &str, body: &Value) -> Variable {
    let text = |key: &str| body.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    Variable {
        name: expression.to_string(),
        value: text("result"),
        type_name: text("type"),
        reference: body.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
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
        let launch =
            LaunchSpec { adapter_id: "lldb-dap".into(), program: "/w/app".into(), args: vec!["x".into()], cwd: Some("/w".into()), mode: None, attach: None };
        let mut session = DebugSession::new(Box::new(sent.clone()), launch);
        assert!(ok(&mut session, &sent, json!({ "supportsConfigurationDoneRequest": true })).is_empty());
        assert_eq!(sent.last()["arguments"]["program"], "/w/app");
        assert_eq!(event(&mut session, "initialized", Value::Null), [DapEvent::Initialized]);
        (session, sent)
    }

    #[test]
    fn handshake_launches_then_configures() {
        let (mut session, sent) = started();
        session.set_breakpoints("/w/main.c", &[SourceBreakpoint::at(5), SourceBreakpoint { line: 9, condition: Some("i > 2".into()), log_message: None }]);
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
    fn a_variable_gets_a_new_value() {
        let (mut session, sent) = started();
        session.set_variable(40, "limit", "25");
        assert_eq!(
            (sent.last()["command"].clone(), sent.last()["arguments"].clone()),
            (json!("setVariable"), json!({ "variablesReference": 40, "name": "limit", "value": "25" }))
        );
        let events = ok(&mut session, &sent, json!({ "value": "25", "type": "int" }));
        let variable = Variable { name: "limit".into(), value: "25".into(), type_name: "int".into(), reference: 0 };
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
                variables: vec![Variable { name: "total".into(), value: "4.5".into(), type_name: "double".into(), reference: 0 }]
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
