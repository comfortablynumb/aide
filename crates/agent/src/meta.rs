//! The five meta-tools that front the whole catalogue.

use aide_tools::{Catalog, Level, ToolError, ToolInfo};
use serde_json::{json, Value};

pub const SEARCH_LIMIT: usize = 25;

/// Definitions returned by `tools/list`.
pub fn definitions() -> Value {
    let strings = |description: &str| json!({ "type": "array", "items": { "type": "string" }, "description": description });

    json!([
        tool("list_toolsets", "Lists the IDE's toolsets with a one-line description and tool count. Start here.", json!({}), &[]),
        tool(
            "describe_toolsets",
            "Lists the tools of the given toolsets: name, description and level (read, edit, execute, system).",
            json!({ "toolsets": strings("Toolset names from list_toolsets.") }),
            &["toolsets"],
        ),
        tool(
            "describe_tools",
            "Returns the full JSON input schema of the given tools. Call before call_tool.",
            json!({ "tools": strings("Qualified tool names, e.g. `text.apply_edits`.") }),
            &["tools"],
        ),
        tool(
            "search_tools",
            "Finds tools by keywords across names and descriptions.",
            json!({ "query": { "type": "string" }, "limit": { "type": "integer", "minimum": 1 } }),
            &["query"],
        ),
        tool(
            "call_tool",
            "Runs one IDE tool. `arguments` must follow the schema from describe_tools.",
            json!({ "tool": { "type": "string", "description": "Qualified tool name." }, "arguments": { "type": "object" } }),
            &["tool"],
        ),
    ])
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required },
    })
}

pub fn list_toolsets(catalog: &Catalog) -> Value {
    json!(catalog.toolsets)
}

pub fn describe_toolsets(catalog: &Catalog, arguments: &Value) -> Result<Value, ToolError> {
    let mut described = Vec::new();

    for name in string_list(arguments, "toolsets", "describe_toolsets")? {
        let toolset = catalog.toolset(&name).ok_or_else(|| ToolError::failed(format!("unknown toolset `{name}`")))?;
        let tools: Vec<Value> = catalog.tools_in(&name).map(summary).collect();
        described.push(json!({ "name": toolset.name, "description": toolset.description, "tools": tools }));
    }

    Ok(json!(described))
}

pub fn describe_tools(catalog: &Catalog, arguments: &Value) -> Result<Value, ToolError> {
    let mut described = Vec::new();

    for name in string_list(arguments, "tools", "describe_tools")? {
        let info = catalog.get(&name).ok_or_else(|| ToolError::UnknownTool(name.clone()))?;
        described.push(json!(info));
    }

    Ok(json!(described))
}

pub fn search_tools(catalog: &Catalog, arguments: &Value) -> Result<Value, ToolError> {
    let query = arguments.get("query").and_then(Value::as_str).ok_or_else(|| invalid("search_tools", "`query` must be a string"))?;
    let limit = arguments.get("limit").and_then(Value::as_u64).map(|limit| limit as usize).unwrap_or(SEARCH_LIMIT);
    Ok(json!(catalog.search(query).into_iter().take(limit).map(summary).collect::<Vec<_>>()))
}

/// Checks a `call_tool` request and returns the tool name and arguments.
pub fn checked_call(catalog: &Catalog, arguments: &Value, max_level: Level) -> Result<(String, Value), ToolError> {
    let name = arguments.get("tool").and_then(Value::as_str).ok_or_else(|| invalid("call_tool", "`tool` must be a string"))?;
    let info = catalog.get(name).ok_or_else(|| ToolError::UnknownTool(name.to_string()))?;

    if info.level > max_level {
        let message = format!("`{name}` needs the {:?} level, but this server allows at most {max_level:?}", info.level);
        return Err(ToolError::failed(message.to_lowercase()));
    }

    Ok((name.to_string(), arguments.get("arguments").cloned().unwrap_or(Value::Null)))
}

fn summary(info: &ToolInfo) -> Value {
    json!({ "name": info.name, "description": info.description, "level": info.level })
}

fn invalid(tool: &str, reason: &str) -> ToolError {
    ToolError::InvalidArguments { tool: tool.to_string(), reason: reason.to_string() }
}

fn string_list(arguments: &Value, key: &str, tool: &str) -> Result<Vec<String>, ToolError> {
    let items = arguments.get(key).and_then(Value::as_array).ok_or_else(|| invalid(tool, &format!("`{key}` must be an array of strings")))?;
    Ok(items.iter().filter_map(Value::as_str).map(str::to_string).collect())
}
