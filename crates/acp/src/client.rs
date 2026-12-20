use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const PROTOCOL_VERSION: u64 = 1;
const METHOD_NOT_FOUND: i64 = -32601;
const INTERNAL_ERROR: i64 = -32603;

/// Where the client's messages go (the agent's standard input).
pub trait AcpOutbox {
    fn send(&self, message: Value);
}

/// An MCP server the agent should connect to, started as a child process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerSpec {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermissionOption {
    pub id: String,
    pub name: String,
    /// `allow_once`, `allow_always`, `reject_once` or `reject_always`.
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanEntry {
    pub content: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AcpEvent {
    /// The session exists; prompts can be sent.
    Ready,
    Message(String),
    Thought(String),
    /// A tool call started or changed; empty fields mean "unchanged".
    ToolCall {
        id: String,
        title: String,
        status: String,
    },
    Plan(Vec<PlanEntry>),
    /// The agent asks before acting; answer with `respond_permission`.
    Permission {
        request: Value,
        title: String,
        options: Vec<PermissionOption>,
    },
    /// The agent wants a file's text; answer with `reply` or `reply_error`.
    ReadFile {
        request: Value,
        path: String,
        line: Option<usize>,
        limit: Option<usize>,
    },
    WriteFile {
        request: Value,
        path: String,
        content: String,
    },
    TurnEnded {
        stop_reason: String,
    },
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    Initialize,
    NewSession,
    Prompt,
}

/// One conversation with an agent.
pub struct AgentClient {
    outbox: Box<dyn AcpOutbox>,
    next_id: u64,
    pending: BTreeMap<u64, Sent>,
    session: Option<String>,
    cwd: String,
    mcp_servers: Vec<McpServerSpec>,
    busy: bool,
}

fn text_of(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn number_of(value: &Value, key: &str) -> Option<usize> {
    value.get(key).and_then(Value::as_u64).map(|number| number as usize)
}

impl AgentClient {
    /// Starts the handshake by sending `initialize`.
    pub fn new(outbox: Box<dyn AcpOutbox>, cwd: &str, mcp_servers: Vec<McpServerSpec>) -> Self {
        let mut client = Self { outbox, next_id: 0, pending: BTreeMap::new(), session: None, cwd: cwd.to_string(), mcp_servers, busy: false };
        let params = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "clientCapabilities": { "fs": { "readTextFile": true, "writeTextFile": true }, "terminal": false },
            "clientInfo": { "name": "aide", "title": "AIDE", "version": env!("CARGO_PKG_VERSION") },
        });
        client.request(Sent::Initialize, "initialize", params);
        client
    }

    pub fn is_ready(&self) -> bool {
        self.session.is_some()
    }

    /// True while the agent works on a prompt.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    fn request(&mut self, sent: Sent, method: &str, params: Value) {
        self.next_id += 1;
        self.pending.insert(self.next_id, sent);
        self.outbox.send(json!({ "jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params }));
    }

    /// Sends a user message; false when the agent is not ready or is busy.
    pub fn prompt(&mut self, text: &str) -> bool {
        let Some(session) = self.session.clone().filter(|_| !self.busy) else {
            return false;
        };
        self.busy = true;
        self.request(Sent::Prompt, "session/prompt", json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] }));
        true
    }

    /// Asks the agent to stop working on the current prompt.
    pub fn cancel(&mut self) {
        if let Some(session) = self.session.as_ref().filter(|_| self.busy) {
            self.outbox.send(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session } }));
        }
    }

    /// Answers a request of the agent.
    pub fn reply(&self, request: &Value, result: Value) {
        self.outbox.send(json!({ "jsonrpc": "2.0", "id": request, "result": result }));
    }

    pub fn reply_error(&self, request: &Value, message: &str) {
        self.outbox.send(json!({ "jsonrpc": "2.0", "id": request, "error": { "code": INTERNAL_ERROR, "message": message } }));
    }

    /// Answers a permission request with the chosen option, or cancels it.
    pub fn respond_permission(&self, request: &Value, option: Option<&str>) {
        let outcome = match option {
            Some(id) => json!({ "outcome": "selected", "optionId": id }),
            None => json!({ "outcome": "cancelled" }),
        };
        self.reply(request, json!({ "outcome": outcome }));
    }

    /// Processes one message from the agent.
    pub fn handle(&mut self, message: &Value) -> Vec<AcpEvent> {
        let method = message.get("method").and_then(Value::as_str);
        let params = message.get("params").unwrap_or(&Value::Null);

        match (method, message.get("id")) {
            (Some(method), Some(id)) => self.agent_request(method, id, params),
            (Some("session/update"), None) => update_event(params.get("update").unwrap_or(&Value::Null)).into_iter().collect(),
            (Some(_), None) => Vec::new(),
            (None, Some(id)) => self.response(id, message),
            (None, None) => Vec::new(),
        }
    }

    fn agent_request(&mut self, method: &str, id: &Value, params: &Value) -> Vec<AcpEvent> {
        let request = id.clone();

        match method {
            "session/request_permission" => vec![AcpEvent::Permission { request, title: permission_title(params), options: permission_options(params) }],
            "fs/read_text_file" => {
                vec![AcpEvent::ReadFile { request, path: text_of(params, "path"), line: number_of(params, "line"), limit: number_of(params, "limit") }]
            }
            "fs/write_text_file" => vec![AcpEvent::WriteFile { request, path: text_of(params, "path"), content: text_of(params, "content") }],
            _ => {
                self.outbox.send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": METHOD_NOT_FOUND, "message": format!("{method} is not supported") } }));
                Vec::new()
            }
        }
    }

    fn response(&mut self, id: &Value, message: &Value) -> Vec<AcpEvent> {
        let Some(sent) = id.as_u64().and_then(|id| self.pending.remove(&id)) else {
            return Vec::new();
        };

        if let Some(error) = message.get("error") {
            self.busy = false;
            return vec![AcpEvent::Failed(error_text(sent, error))];
        }

        let result = message.get("result").unwrap_or(&Value::Null);

        match sent {
            Sent::Initialize => {
                let servers: Vec<Value> =
                    self.mcp_servers.iter().map(|server| json!({ "name": server.name, "command": server.command, "args": server.args, "env": [] })).collect();
                self.request(Sent::NewSession, "session/new", json!({ "cwd": self.cwd, "mcpServers": servers }));
                Vec::new()
            }
            Sent::NewSession => match result.get("sessionId").and_then(Value::as_str) {
                Some(session) => {
                    self.session = Some(session.to_string());
                    vec![AcpEvent::Ready]
                }
                None => vec![AcpEvent::Failed("the agent did not open a session".into())],
            },
            Sent::Prompt => {
                self.busy = false;
                vec![AcpEvent::TurnEnded { stop_reason: text_of(result, "stopReason") }]
            }
        }
    }
}

fn error_text(sent: Sent, error: &Value) -> String {
    let message = text_of(error, "message");
    let detail =
        error.get("data").map(|data| data.as_str().map_or_else(|| data.to_string(), str::to_string)).filter(|data| !data.is_empty() && *data != "null");
    let what = match sent {
        Sent::Initialize => "the agent refused the connection",
        Sent::NewSession => "the agent could not open a session (it may need to be signed in: run it once in a terminal)",
        Sent::Prompt => "the agent failed",
    };
    format!("{what}: {message}{}", detail.map(|detail| format!(" ({detail})")).unwrap_or_default())
}

fn permission_title(params: &Value) -> String {
    let call = params.get("toolCall").unwrap_or(&Value::Null);
    Some(text_of(call, "title")).filter(|title| !title.is_empty()).unwrap_or_else(|| "The agent asks for permission".to_string())
}

fn permission_options(params: &Value) -> Vec<PermissionOption> {
    let options = params.get("options").and_then(Value::as_array);
    options
        .into_iter()
        .flatten()
        .map(|option| PermissionOption { id: text_of(option, "optionId"), name: text_of(option, "name"), kind: text_of(option, "kind") })
        .collect()
}

/// Text of a content block, or of a list of them.
fn content_text(content: &Value) -> String {
    match content {
        Value::Array(blocks) => blocks.iter().map(content_text).collect(),
        other => other.get("text").and_then(Value::as_str).unwrap_or_default().to_string(),
    }
}

fn update_event(update: &Value) -> Option<AcpEvent> {
    let content = update.get("content").unwrap_or(&Value::Null);

    match update.get("sessionUpdate").and_then(Value::as_str)? {
        "agent_message_chunk" => Some(AcpEvent::Message(content_text(content))),
        "agent_thought_chunk" => Some(AcpEvent::Thought(content_text(content))),
        "tool_call" | "tool_call_update" => {
            Some(AcpEvent::ToolCall { id: text_of(update, "toolCallId"), title: text_of(update, "title"), status: text_of(update, "status") })
        }
        "plan" => {
            let entries = update.get("entries").and_then(Value::as_array);
            Some(AcpEvent::Plan(
                entries.into_iter().flatten().map(|entry| PlanEntry { content: text_of(entry, "content"), status: text_of(entry, "status") }).collect(),
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct Recorder(Rc<RefCell<Vec<Value>>>);

    impl AcpOutbox for Recorder {
        fn send(&self, message: Value) {
            self.0.borrow_mut().push(message);
        }
    }

    impl Recorder {
        fn last(&self) -> Value {
            self.0.borrow().last().cloned().unwrap()
        }
    }

    fn respond(client: &mut AgentClient, sent: &Recorder, result: Value) -> Vec<AcpEvent> {
        client.handle(&json!({ "jsonrpc": "2.0", "id": sent.last()["id"], "result": result }))
    }

    fn update(client: &mut AgentClient, update: Value) -> Vec<AcpEvent> {
        client.handle(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s1", "update": update } }))
    }

    fn ready() -> (AgentClient, Recorder) {
        let sent = Recorder::default();
        let server = McpServerSpec { name: "aide".into(), command: "/bin/aide".into(), args: vec!["mcp".into()] };
        let mut client = AgentClient::new(Box::new(sent.clone()), "/w", vec![server]);
        assert_eq!(sent.last()["params"]["clientCapabilities"]["fs"]["writeTextFile"], true);
        assert!(respond(&mut client, &sent, json!({ "protocolVersion": 1 })).is_empty());
        assert_eq!(sent.last()["params"], json!({ "cwd": "/w", "mcpServers": [{ "name": "aide", "command": "/bin/aide", "args": ["mcp"], "env": [] }] }));
        assert!(!client.prompt("too early"));
        assert_eq!(respond(&mut client, &sent, json!({ "sessionId": "s1" })), [AcpEvent::Ready]);
        (client, sent)
    }

    #[test]
    fn a_prompt_streams_updates_until_the_turn_ends() {
        let (mut client, sent) = ready();
        assert!(client.prompt("fix it"));
        assert_eq!(sent.last()["params"], json!({ "sessionId": "s1", "prompt": [{ "type": "text", "text": "fix it" }] }));
        assert!(client.is_busy() && !client.prompt("again"));
        assert_eq!(
            update(&mut client, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "On it" } })),
            [AcpEvent::Message("On it".into())]
        );
        let call = update(&mut client, json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Read main.c", "status": "pending" }));
        assert_eq!(call, [AcpEvent::ToolCall { id: "t1".into(), title: "Read main.c".into(), status: "pending".into() }]);
        let plan = update(&mut client, json!({ "sessionUpdate": "plan", "entries": [{ "content": "Read", "status": "completed", "priority": "high" }] }));
        assert_eq!(plan, [AcpEvent::Plan(vec![PlanEntry { content: "Read".into(), status: "completed".into() }])]);
        assert!(update(&mut client, json!({ "sessionUpdate": "something_new" })).is_empty());
        let prompt_id = sent.0.borrow().iter().rev().find(|message| message["method"] == "session/prompt").unwrap()["id"].clone();
        let ended = client.handle(&json!({ "jsonrpc": "2.0", "id": prompt_id, "result": { "stopReason": "end_turn" } }));
        assert_eq!(ended, [AcpEvent::TurnEnded { stop_reason: "end_turn".into() }]);
        assert!(!client.is_busy());
    }

    #[test]
    fn agent_requests_become_events_and_get_answers() {
        let (mut client, sent) = ready();
        let read =
            client.handle(&json!({ "jsonrpc": "2.0", "id": 5, "method": "fs/read_text_file", "params": { "sessionId": "s1", "path": "/w/a.c", "line": 3 } }));
        assert_eq!(read, [AcpEvent::ReadFile { request: json!(5), path: "/w/a.c".into(), line: Some(3), limit: None }]);
        client.reply(&json!(5), json!({ "content": "x" }));
        assert_eq!(sent.last(), json!({ "jsonrpc": "2.0", "id": 5, "result": { "content": "x" } }));
        let ask = client.handle(&json!({ "jsonrpc": "2.0", "id": "p1", "method": "session/request_permission", "params": { "toolCall": { "toolCallId": "t1", "title": "Write a.c" }, "options": [{ "optionId": "yes", "name": "Allow", "kind": "allow_once" }] } }));
        let AcpEvent::Permission { request, title, options } = &ask[0] else { panic!("expected a permission request") };
        assert_eq!((title.as_str(), options[0].id.as_str()), ("Write a.c", "yes"));
        client.respond_permission(request, Some("yes"));
        assert_eq!(sent.last()["result"], json!({ "outcome": { "outcome": "selected", "optionId": "yes" } }));
        client.respond_permission(request, None);
        assert_eq!(sent.last()["result"]["outcome"]["outcome"], "cancelled");
        client.handle(&json!({ "jsonrpc": "2.0", "id": 9, "method": "terminal/create", "params": {} }));
        assert_eq!(sent.last()["error"]["code"], METHOD_NOT_FOUND);
    }

    #[test]
    fn errors_are_reported_and_free_the_client() {
        let (mut client, sent) = ready();
        client.prompt("go");
        let failed =
            client.handle(&json!({ "jsonrpc": "2.0", "id": sent.last()["id"], "error": { "code": -32000, "message": "rate limited", "data": "retry later" } }));
        assert_eq!(failed, [AcpEvent::Failed("the agent failed: rate limited (retry later)".into())]);
        assert!(!client.is_busy());
        client.cancel();
        assert_ne!(sent.last()["method"], "session/cancel");
    }
}
