use serde::Serialize;
use serde_json::{json, Value};

/// What to debug.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchSpec {
    /// Adapter id sent in `initialize`, e.g. `lldb-dap`.
    pub adapter_id: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    /// Environment variables the program gets besides those of AIDE.
    pub env: Vec<(String, String)>,
    /// Delve's launch mode (`debug`, `exec`); other adapters have none.
    pub mode: Option<String>,
    /// Attach to this running process instead of starting `program`.
    pub attach: Option<u32>,
    /// The process to attach to was started for this: it ends with the
    /// session.
    pub owned: bool,
    /// The adapter asks for a terminal and has the program run there.
    pub in_terminal: bool,
    /// Commands LLDB runs before anything else.
    pub init_commands: Vec<String>,
}

/// A program the adapter wants to have started in a terminal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TerminalRequest {
    /// Number of the request, for the answer.
    pub seq: u64,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
}

impl TerminalRequest {
    /// Reads the request; `None` when it names no program.
    pub(crate) fn read(message: &Value) -> Option<Self> {
        let arguments = message.get("arguments")?;
        let mut args = list(arguments, "args").filter_map(Value::as_str).map(str::to_string);
        let program = args.next()?;
        let variables = arguments.get("env").and_then(Value::as_object).into_iter().flatten();
        let env = variables.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string()))).collect();
        let cwd = Some(text(arguments, "cwd")).filter(|cwd| !cwd.is_empty());
        Some(Self { seq: message.get("seq").and_then(Value::as_u64).unwrap_or(0), program, args: args.collect(), cwd, env })
    }
}

/// Where to stop although no line has a breakpoint; each adapter gets
/// what it knows of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExceptionStops {
    /// Functions a panic runs through.
    pub functions: &'static [&'static str],
    /// Ids of the adapters' own exception filters.
    pub filters: &'static [&'static str],
}

impl LaunchSpec {
    /// Whether Delve is the adapter.
    pub(crate) fn is_delve(&self) -> bool {
        self.adapter_id == "dlv"
    }

    /// The request that starts debugging.
    pub(crate) fn command(&self) -> &'static str {
        if self.attach.is_some() {
            "attach"
        } else {
            "launch"
        }
    }

    pub(crate) fn arguments(&self) -> Value {
        let mut arguments = self.start_arguments();

        if !self.init_commands.is_empty() {
            arguments["initCommands"] = json!(self.init_commands);
        }

        arguments
    }

    fn start_arguments(&self) -> Value {
        match (self.attach, &self.mode) {
            (Some(pid), Some(mode)) => return json!({ "mode": mode, "processId": pid, "stopOnEntry": false, "showRegisters": true }),
            (Some(pid), None) => return json!({ "pid": pid, "stopOnEntry": false }),
            (None, _) => {}
        }

        let mut arguments = json!({ "program": self.program, "args": self.args, "cwd": self.cwd, "stopOnEntry": false });

        if !self.env.is_empty() {
            arguments["env"] = self.env.iter().map(|(name, value)| (name.clone(), json!(value))).collect::<serde_json::Map<_, _>>().into();
        }

        if self.in_terminal {
            arguments["runInTerminal"] = json!(true);
        }

        if let Some(mode) = &self.mode {
            arguments["mode"] = json!(mode);
            arguments["showRegisters"] = json!(true);
        }

        arguments
    }
}

/// A breakpoint the user placed; `line` is 1-based.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceBreakpoint {
    pub line: usize,
    /// Stop only when this expression is true.
    pub condition: Option<String>,
    /// Log this message instead of stopping (`{expr}` is interpolated).
    pub log_message: Option<String>,
    /// Stop only from this many passes over the line on.
    pub hits: Option<u32>,
}

impl SourceBreakpoint {
    pub fn at(line: usize) -> Self {
        Self { line, condition: None, log_message: None, hits: None }
    }

    /// Whether it stops only sometimes, or only logs.
    pub fn is_special(&self) -> bool {
        self.condition.is_some() || self.log_message.is_some() || self.hits.is_some()
    }

    /// `compares`: a plain count means "exactly" to this adapter, which
    /// wants an operator for "from then on".
    pub(crate) fn to_json(&self, compares: bool) -> Value {
        let mut value = json!({ "line": self.line });

        if let Some(condition) = &self.condition {
            value["condition"] = json!(condition);
        }

        if let Some(message) = &self.log_message {
            value["logMessage"] = json!(message);
        }

        if let Some(hits) = self.hits {
            value["hitCondition"] = json!(if compares { format!(">= {hits}") } else { hits.to_string() });
        }

        value
    }
}

/// The adapter's verdict on one requested breakpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifiedBreakpoint {
    pub line: usize,
    pub verified: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Thread {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    /// Source file, when the frame has one.
    pub path: Option<String>,
    /// 1-based line.
    pub line: usize,
    pub column: usize,
    /// Where in the machine code it is, when the adapter tells.
    pub instruction: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Scope {
    pub name: String,
    /// Handle for fetching the scope's variables.
    pub reference: i64,
    pub expensive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub type_name: String,
    /// Non-zero when the value has children to fetch.
    pub reference: i64,
    /// Where in memory it is, or what it points to.
    pub memory: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Continue,
    Over,
    Into,
    Out,
    Pause,
}

impl StepKind {
    pub(crate) fn command(self) -> &'static str {
        match self {
            StepKind::Continue => "continue",
            StepKind::Over => "next",
            StepKind::Into => "stepIn",
            StepKind::Out => "stepOut",
            StepKind::Pause => "pause",
        }
    }
}

pub(crate) fn text(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

pub(crate) fn int(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

pub(crate) fn list<'a>(body: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    body.get(key).and_then(Value::as_array).into_iter().flatten()
}

pub(crate) fn threads(body: &Value) -> Vec<Thread> {
    list(body, "threads").map(|thread| Thread { id: int(thread, "id"), name: text(thread, "name") }).collect()
}

/// What the adapter calls a place in memory.
pub(crate) fn reference(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_string)
}

/// Path of a frame's source file; none for disassembly-only frames, which
/// adapters mark with a `sourceReference`.
pub(crate) fn source_path(source: Option<&Value>) -> Option<String> {
    let source = source?;

    if int(source, "sourceReference") != 0 {
        return None;
    }

    source.get("path").and_then(Value::as_str).map(|path| path.replace('\\', "/"))
}

pub(crate) fn frames(body: &Value) -> Vec<Frame> {
    list(body, "stackFrames")
        .map(|frame| Frame {
            id: int(frame, "id"),
            name: text(frame, "name"),
            path: source_path(frame.get("source")),
            line: int(frame, "line").max(0) as usize,
            column: int(frame, "column").max(0) as usize,
            instruction: reference(frame, "instructionPointerReference"),
        })
        .collect()
}

pub(crate) fn scopes(body: &Value) -> Vec<Scope> {
    list(body, "scopes")
        .map(|scope| Scope {
            name: text(scope, "name"),
            reference: int(scope, "variablesReference"),
            expensive: scope.get("expensive").and_then(Value::as_bool).unwrap_or(false),
        })
        .collect()
}

pub(crate) fn variables(body: &Value) -> Vec<Variable> {
    list(body, "variables")
        .map(|variable| Variable {
            name: text(variable, "name"),
            value: text(variable, "value"),
            type_name: text(variable, "type"),
            reference: int(variable, "variablesReference"),
            memory: reference(variable, "memoryReference"),
        })
        .collect()
}

pub(crate) fn verified(body: &Value) -> Vec<VerifiedBreakpoint> {
    list(body, "breakpoints")
        .map(|breakpoint| VerifiedBreakpoint {
            line: int(breakpoint, "line").max(0) as usize,
            verified: breakpoint.get("verified").and_then(Value::as_bool).unwrap_or(false),
            message: text(breakpoint, "message"),
        })
        .collect()
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[test]
    fn delve_mode_is_sent_only_when_set() {
        let mut spec = LaunchSpec { adapter_id: "dlv".into(), program: "/w/cmd".into(), mode: Some("debug".into()), ..Default::default() };
        assert!(spec.arguments().get("initCommands").is_none());
        spec.init_commands = vec!["settings list".into()];
        assert_eq!(spec.arguments()["initCommands"], json!(["settings list"]));
        assert_eq!(spec.arguments()["mode"], "debug");
        spec.mode = None;
        assert!(spec.arguments().get("mode").is_none());
    }
}
