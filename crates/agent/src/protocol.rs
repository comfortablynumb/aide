use crate::caller::ToolCaller;
use crate::meta;
use aide_tools::{Catalog, Level, ToolError};
use serde_json::{json, Value};
use std::sync::Arc;

/// Newest protocol revision this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
const SUPPORTED_VERSIONS: &[&str] = &[PROTOCOL_VERSION, "2025-03-26", "2024-11-05"];
const INSTRUCTIONS: &str = "AIDE exposes every IDE feature as a tool, grouped in toolsets. \
Use list_toolsets, then describe_toolsets and describe_tools to find a tool and its schema, \
and call_tool to run it. Lines and columns are 1-based. ui.screenshot shows the window.";

/// JSON-RPC handler of the Model Context Protocol, independent of transport.
pub struct McpServer {
    catalog: Arc<Catalog>,
    caller: Arc<dyn ToolCaller>,
    max_level: Level,
}

impl McpServer {
    pub fn new(catalog: Arc<Catalog>, caller: Arc<dyn ToolCaller>, max_level: Level) -> Self {
        Self { catalog, caller, max_level }
    }

    /// Handles one JSON-RPC message; notifications yield no response.
    pub fn handle(&self, message: &Value) -> Option<Value> {
        let id = message.get("id").cloned().filter(|id| !id.is_null());
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return id.map(|id| error_response(id, -32600, "invalid request: no method"));
        };
        let id = id?;
        let params = message.get("params").cloned().unwrap_or(Value::Null);

        Some(match method {
            "initialize" => result_response(id, self.initialize(&params)),
            "ping" => result_response(id, json!({})),
            "tools/list" => result_response(id, json!({ "tools": meta::definitions() })),
            "tools/call" => result_response(id, self.call(&params)),
            _ => error_response(id, -32601, &format!("method not found: {method}")),
        })
    }

    fn initialize(&self, params: &Value) -> Value {
        let requested = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION);
        let version = if SUPPORTED_VERSIONS.contains(&requested) { requested } else { PROTOCOL_VERSION };

        json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "aide", "title": "AIDE", "version": env!("CARGO_PKG_VERSION") },
            "instructions": INSTRUCTIONS,
        })
    }

    fn call(&self, params: &Value) -> Value {
        let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
        let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);

        match self.run_meta(name, &arguments) {
            Ok(value) => json!({ "content": [content_block(&value)], "isError": false }),
            Err(error) => json!({ "content": [{ "type": "text", "text": error.to_string() }], "isError": true }),
        }
    }

    fn run_meta(&self, name: &str, arguments: &Value) -> Result<Value, ToolError> {
        match name {
            "list_toolsets" => Ok(meta::list_toolsets(&self.catalog)),
            "describe_toolsets" => meta::describe_toolsets(&self.catalog, arguments),
            "describe_tools" => meta::describe_tools(&self.catalog, arguments),
            "search_tools" => meta::search_tools(&self.catalog, arguments),
            "call_tool" => {
                let (tool, arguments) = meta::checked_call(&self.catalog, arguments, self.max_level)?;
                self.caller.call(&tool, arguments)
            }
            other => Err(ToolError::UnknownTool(other.to_string())),
        }
    }
}

/// Images travel as image content; everything else as JSON text.
fn content_block(value: &Value) -> Value {
    if value.get("type").and_then(Value::as_str) == Some("image") && value.get("data").is_some() {
        return value.clone();
    }

    let text = match value {
        Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    json!({ "type": "text", "text": text })
}

fn result_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub(crate) fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_tools::{ToolInfo, ToolsetInfo};
    use std::sync::Mutex;

    struct Recorder(Mutex<Vec<String>>);

    impl ToolCaller for Recorder {
        fn call(&self, tool: &str, arguments: Value) -> Result<Value, ToolError> {
            self.0.lock().unwrap().push(tool.to_string());
            Ok(json!({ "ran": tool, "with": arguments }))
        }
    }

    fn info(name: &str, level: Level) -> ToolInfo {
        ToolInfo { name: name.into(), title: None, description: format!("does {name}"), level, input_schema: json!({ "type": "object" }) }
    }

    fn server(max_level: Level) -> (McpServer, Arc<Recorder>) {
        let catalog = Catalog {
            toolsets: vec![ToolsetInfo { name: "text".into(), description: "Text buffers".into(), tool_count: 1 }],
            tools: vec![info("text.get_text", Level::Read), info("build.run", Level::Execute)],
        };
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        (McpServer::new(Arc::new(catalog), recorder.clone(), max_level), recorder)
    }

    fn call(server: &McpServer, name: &str, arguments: Value) -> Value {
        let request = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": arguments } });
        server.handle(&request).unwrap()["result"].clone()
    }

    #[test]
    fn initialize_negotiates_the_version() {
        let (server, _) = server(Level::Execute);
        let old = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } });
        assert_eq!(server.handle(&old).unwrap()["result"]["protocolVersion"], "2024-11-05");
        let unknown = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } });
        assert_eq!(server.handle(&unknown).unwrap()["result"]["protocolVersion"], PROTOCOL_VERSION);
    }

    #[test]
    fn lists_only_the_meta_tools() {
        let (server, _) = server(Level::Execute);
        let response = server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap();
        let names: Vec<&str> = response["result"]["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["list_toolsets", "describe_toolsets", "describe_tools", "search_tools", "call_tool"]);
    }

    #[test]
    fn notifications_get_no_response_and_unknown_methods_fail() {
        let (server, _) = server(Level::Execute);
        assert!(server.handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let response = server.handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "nope" })).unwrap();
        assert_eq!(response["error"]["code"], -32601);
    }

    #[test]
    fn discovers_and_calls_tools() {
        let (server, recorder) = server(Level::Execute);
        let described = call(&server, "describe_toolsets", json!({ "toolsets": ["text"] }));
        assert!(described["content"][0]["text"].as_str().unwrap().contains("text.get_text"));
        let found = call(&server, "search_tools", json!({ "query": "build" }));
        assert!(found["content"][0]["text"].as_str().unwrap().contains("build.run"));
        let ran = call(&server, "call_tool", json!({ "tool": "text.get_text", "arguments": { "path": "a.rs" } }));
        assert_eq!(ran["isError"], false);
        assert_eq!(*recorder.0.lock().unwrap(), ["text.get_text"]);
    }

    #[test]
    fn refuses_tools_above_the_allowed_level() {
        let (server, recorder) = server(Level::Edit);
        let refused = call(&server, "call_tool", json!({ "tool": "build.run" }));
        assert_eq!(refused["isError"], true);
        assert!(recorder.0.lock().unwrap().is_empty());
        assert_eq!(call(&server, "call_tool", json!({ "tool": "no.such" }))["isError"], true);
    }
}
