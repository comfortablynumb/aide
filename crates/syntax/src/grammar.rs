use crate::error::SyntaxError;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tree_sitter::{Language, Parser, Query};

/// Inputs needed to register a grammar.
pub struct GrammarSource<'a> {
    pub name: &'a str,
    pub language: Language,
    pub highlights_query: &'a str,
}

/// A compiled grammar with its highlight query. Shared across threads.
pub struct Grammar {
    name: String,
    language: Language,
    highlights: Query,
    /// Extra queries, compiled once: compiling one takes milliseconds,
    /// and they run after every edit.
    compiled: Mutex<HashMap<String, Arc<Query>>>,
}

impl Grammar {
    pub fn new(source: GrammarSource<'_>) -> Result<Self, SyntaxError> {
        let mut parser = Parser::new();
        parser.set_language(&source.language).map_err(|error| SyntaxError::IncompatibleGrammar { name: source.name.to_string(), reason: error.to_string() })?;
        let highlights = compile_query(source.name, &source.language, source.highlights_query)?;

        Ok(Self { name: source.name.to_string(), language: source.language, highlights, compiled: Mutex::default() })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn language(&self) -> &Language {
        &self.language
    }

    pub fn highlights(&self) -> &Query {
        &self.highlights
    }

    /// Capture names of the highlight query, e.g. `function.method`.
    pub fn scope_names(&self) -> &[&str] {
        self.highlights.capture_names()
    }

    /// Compiles an extra query (entry points, indents, ...) for this grammar.
    pub fn compile_query(&self, source: &str) -> Result<Query, SyntaxError> {
        compile_query(&self.name, &self.language, source)
    }

    /// An extra query, compiled the first time it is asked for.
    pub fn query(&self, source: &str) -> Result<Arc<Query>, SyntaxError> {
        let cached = self.compiled.lock().ok().and_then(|compiled| compiled.get(source).cloned());

        if let Some(query) = cached {
            return Ok(query);
        }

        let query = Arc::new(self.compile_query(source)?);

        if let Ok(mut compiled) = self.compiled.lock() {
            compiled.insert(source.to_string(), query.clone());
        }

        Ok(query)
    }
}

fn compile_query(name: &str, language: &Language, source: &str) -> Result<Query, SyntaxError> {
    Query::new(language, source).map_err(|error| SyntaxError::InvalidQuery { name: name.to_string(), reason: error.to_string() })
}
