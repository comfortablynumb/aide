use crate::error::WorkspaceError;
use crate::paths::{extension_of, file_name_of};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IndentStyle {
    Tabs,
    #[default]
    Spaces,
}

/// Declarative language definition, the content of a `language.toml`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct LanguageConfig {
    pub language: LanguageSection,
    #[serde(default)]
    pub indent: IndentSection,
    #[serde(default)]
    pub format: FormatSection,
    #[serde(default)]
    pub editor: EditorSection,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct LanguageSection {
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    /// Exact file names handled by this language, e.g. `Makefile`.
    #[serde(default)]
    pub file_names: Vec<String>,
    #[serde(default)]
    pub grammar: Option<String>,
    #[serde(default)]
    pub lsp: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct IndentSection {
    #[serde(default)]
    pub style: IndentStyle,
    #[serde(default = "default_width")]
    pub width: usize,
}

impl Default for IndentSection {
    fn default() -> Self {
        Self { style: IndentStyle::Spaces, width: default_width() }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
pub struct FormatSection {
    #[serde(default)]
    /// Reformat with the language server when the user saves.
    pub on_save: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
pub struct EditorSection {
    #[serde(default)]
    pub rulers: Vec<usize>,
    #[serde(default)]
    pub trim_trailing_whitespace: bool,
    #[serde(default)]
    pub comment_line: Option<String>,
    #[serde(default)]
    pub auto_pairs: Vec<String>,
}

fn default_width() -> usize {
    4
}

impl LanguageConfig {
    pub fn parse(source: &str, origin: &str) -> Result<Self, WorkspaceError> {
        toml::from_str(source).map_err(|error| WorkspaceError::config(origin, error))
    }

    pub fn name(&self) -> &str {
        &self.language.name
    }

    fn handles(&self, path: &str) -> bool {
        let name = file_name_of(path);
        let extension = extension_of(path);

        self.language.file_names.iter().any(|candidate| candidate == name) || (!extension.is_empty() && self.language.extensions.contains(&extension))
    }
}

/// Known languages; later registrations override earlier ones by name.
#[derive(Debug, Default, Clone)]
pub struct LanguageRegistry {
    languages: Vec<LanguageConfig>,
}

impl LanguageRegistry {
    pub fn register(&mut self, config: LanguageConfig) {
        self.languages.retain(|existing| existing.name() != config.name());
        self.languages.push(config);
    }

    pub fn get(&self, name: &str) -> Option<&LanguageConfig> {
        self.languages.iter().find(|config| config.name() == name)
    }

    pub fn for_path(&self, path: &str) -> Option<&LanguageConfig> {
        self.languages.iter().rev().find(|config| config.handles(path))
    }

    pub fn all(&self) -> &[LanguageConfig] {
        &self.languages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GO: &str = r#"
[language]
name = "go"
extensions = ["go"]
grammar = "tree-sitter-go"
lsp = "gopls"

[indent]
style = "tabs"
width = 4

[format]
on_save = true

[editor]
rulers = [100]
trim_trailing_whitespace = true
comment_line = "//"
auto_pairs = ["()", "[]", "{}", "\"\"", "``"]
"#;

    #[test]
    fn parses_plan_example() {
        let config = LanguageConfig::parse(GO, "go/language.toml").unwrap();
        assert_eq!(config.name(), "go");
        assert_eq!(config.indent.style, IndentStyle::Tabs);
        assert_eq!(config.editor.auto_pairs.len(), 5);
        assert!(config.format.on_save);
    }

    #[test]
    fn resolves_language_by_extension_and_name() {
        let mut registry = LanguageRegistry::default();
        registry.register(LanguageConfig::parse(GO, "go").unwrap());
        registry.register(LanguageConfig::parse("[language]\nname = \"make\"\nfile_names = [\"Makefile\"]\n", "make").unwrap());
        assert_eq!(registry.for_path("/w/cmd/main.GO").unwrap().name(), "go");
        assert_eq!(registry.for_path("/w/Makefile").unwrap().name(), "make");
        assert!(registry.for_path("/w/readme.md").is_none());
    }

    #[test]
    fn reports_invalid_toml_with_origin() {
        let error = LanguageConfig::parse("[language]\n", "bad.toml").unwrap_err();
        assert!(error.to_string().contains("bad.toml"));
    }
}
