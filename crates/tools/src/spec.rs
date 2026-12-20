use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How much a tool can affect; drives the approval policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Observes state only.
    Read,
    /// Changes buffers, files or IDE state.
    Edit,
    /// Runs programs.
    Execute,
    /// Installs software or changes configuration outside the workspace.
    System,
}

/// Arguments of tools that take none.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
pub struct NoArgs {}

/// Description of a tool, given at registration.
#[derive(Debug, Clone)]
pub struct ToolSpec {
    /// Qualified name, `toolset.tool`.
    pub name: String,
    /// Human title for the command palette; `None` hides it there.
    pub title: Option<String>,
    pub description: String,
    pub level: Level,
}

impl ToolSpec {
    pub fn new(name: impl Into<String>, level: Level, description: impl Into<String>) -> Self {
        Self { name: name.into(), title: None, description: description.into(), level }
    }

    /// Also lists the tool in the command palette under `title`.
    pub fn command(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolInfo {
    pub name: String,
    pub title: Option<String>,
    pub description: String,
    pub level: Level,
    pub input_schema: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolsetInfo {
    pub name: String,
    pub description: String,
    pub tool_count: usize,
}
