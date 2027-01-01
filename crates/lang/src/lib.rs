//! The contract every language bundle implements: a `language.toml`, a
//! Tree-sitter grammar, entry-point detection and a language server launch.

mod servers;

use aide_syntax::{run_query_in, Grammar, GrammarSource, QueryCaptureInfo, Tree};
use aide_text::Rope;
use aide_workspace::LanguageConfig;
use serde::Serialize;
use std::sync::Arc;

pub use servers::{known_servers, language_id, project_files, server_called, KnownServer, Package};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Main,
    Test,
}

/// A runnable thing found in a file: gets a gutter Run/Debug icon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryPoint {
    pub kind: EntryKind,
    pub name: String,
    /// Zero-based line of the function name.
    pub line: usize,
}

/// How to start a language server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerSpec {
    pub command: String,
    pub args: Vec<String>,
    /// LSP `languageId` sent in `textDocument/didOpen`.
    pub language_id: String,
    /// Extensions of files it reads besides those of the language.
    pub also_reads: Vec<String>,
}

/// A parsed file handed to entry-point detection.
pub struct ParsedFile<'a> {
    pub path: &'a str,
    pub grammar: &'a Grammar,
    pub tree: &'a Tree,
    pub rope: &'a Rope,
    /// Only this part of the file is looked at (bytes); `None` is all.
    pub range: Option<std::ops::Range<usize>>,
}

impl ParsedFile<'_> {
    /// Runs a query and returns its captures; empty when the query is invalid.
    pub fn captures(&self, query: &str) -> Vec<QueryCaptureInfo> {
        match self.grammar.query(query) {
            Ok(query) => run_query_in(&query, self.tree, self.rope, self.range.clone()),
            Err(_) => Vec::new(),
        }
    }

    /// Source text of a capture.
    pub fn text(&self, capture: &QueryCaptureInfo) -> String {
        self.rope.byte_slice(capture.byte_range.clone()).to_string()
    }
}

/// One language bundle. Built-in bundles and plugins implement the same trait.
pub trait LanguageSupport: Send + Sync {
    /// Content of the bundle's `language.toml`.
    fn config_toml(&self) -> &'static str;
    fn grammar(&self) -> GrammarSource<'static>;
    fn entry_points(&self, file: &ParsedFile<'_>) -> Vec<EntryPoint>;
    fn server(&self) -> Option<ServerSpec>;

    fn config(&self) -> LanguageConfig {
        LanguageConfig::parse(self.config_toml(), "built-in language.toml").expect("built-in language.toml is valid")
    }
}

pub type SharedLanguage = Arc<dyn LanguageSupport>;
