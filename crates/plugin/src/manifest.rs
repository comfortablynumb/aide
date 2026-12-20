use crate::PluginError;
use serde::{Deserialize, Serialize};

/// What a plugin may do. Anything not listed in its manifest is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Capability {
    #[serde(rename = "selection.read")]
    SelectionRead,
    #[serde(rename = "selection.write")]
    SelectionWrite,
    #[serde(rename = "buffer.read")]
    BufferRead,
    #[serde(rename = "status")]
    Status,
}

impl Capability {
    pub fn name(self) -> &'static str {
        match self {
            Capability::SelectionRead => "selection.read",
            Capability::SelectionWrite => "selection.write",
            Capability::BufferRead => "buffer.read",
            Capability::Status => "status",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandDecl {
    pub id: String,
    /// Name shown in Search Everywhere.
    pub title: String,
}

/// The contents of `plugin.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// Module file next to the manifest: `.wasm`, or `.wat` text.
    pub wasm: String,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    /// Commands, passed to `aide_run` by their position in this list.
    #[serde(default, rename = "command")]
    pub commands: Vec<CommandDecl>,
}

impl Manifest {
    pub fn parse(source: &str) -> Result<Self, PluginError> {
        let manifest: Manifest = toml::from_str(source).map_err(|error| PluginError::Manifest(error.message().to_string()))?;
        let plain = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');

        if !plain(&manifest.name) || manifest.commands.iter().any(|command| !plain(&command.id)) {
            return Err(PluginError::Manifest("names and command ids may only contain letters, digits, `-` and `_`".into()));
        }

        if manifest.wasm.contains(['/', '\\']) || manifest.wasm.starts_with('.') {
            return Err(PluginError::Manifest("`wasm` must name a file next to the manifest".into()));
        }

        Ok(manifest)
    }

    pub fn allows(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    pub fn command_index(&self, id: &str) -> Option<usize> {
        self.commands.iter().position(|command| command.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
name = "text-tools"
version = "0.1.0"
wasm = "text_tools.wasm"
capabilities = ["selection.read", "selection.write"]

[[command]]
id = "upper"
title = "Uppercase Selection"
"#;

    #[test]
    fn parses_a_manifest() {
        let manifest = Manifest::parse(SOURCE).unwrap();
        assert_eq!((manifest.name.as_str(), manifest.command_index("upper"), manifest.command_index("x")), ("text-tools", Some(0), None));
        assert!(manifest.allows(Capability::SelectionWrite) && !manifest.allows(Capability::Status));
    }

    #[test]
    fn rejects_unknown_capabilities_and_paths() {
        assert!(Manifest::parse(&SOURCE.replace("selection.write", "fs.write")).is_err());
        assert!(Manifest::parse(&SOURCE.replace("text_tools.wasm", "../evil.wasm")).is_err());
        assert!(Manifest::parse(&SOURCE.replace("text-tools", "text tools")).is_err());
    }
}
