use aide_text::{Point, Rope, RopeExt};
use serde::Serialize;
use serde_json::Value;

/// Zero-based line and UTF-16 column, as the protocol counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct LspPosition {
    pub line: usize,
    pub character: usize,
}

impl LspPosition {
    pub fn from_offset(rope: &Rope, offset: usize) -> Self {
        let point = rope.offset_to_utf16_point(offset);
        Self { line: point.line, character: point.column }
    }

    pub fn to_offset(self, rope: &Rope) -> usize {
        rope.utf16_point_to_offset(Point::new(self.line, self.character))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct LspRange {
    pub start: LspPosition,
    pub end: LspPosition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Info,
    Hint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub range: LspRange,
    pub severity: DiagnosticSeverity,
    pub message: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TextEdit {
    pub range: LspRange,
    pub text: String,
}

/// What becomes of a file besides the edits to its text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fate {
    #[default]
    Stays,
    /// It is made; the edits are its text.
    IsNew,
    /// It is deleted.
    Goes,
    /// It gets another path.
    MovesTo(String),
}

/// Edits to one file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct FileEdits {
    pub path: String,
    pub edits: Vec<TextEdit>,
    pub fate: Fate,
}

impl FileEdits {
    pub fn new(path: impl Into<String>, edits: Vec<TextEdit>) -> Self {
        Self { path: path.into(), edits, fate: Fate::Stays }
    }

    /// Whether nothing happens to the file.
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.fate == Fate::Stays
    }
}

/// What taking a completion puts into the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Inserts {
    #[default]
    Text,
    /// Text with places to fill in, as the server wrote it.
    Template,
    /// The editor's own snippet with the name of the item.
    Snippet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CompletionItem {
    #[serde(skip)]
    pub inserts: Inserts,
    pub label: String,
    /// Short type or signature shown next to the label.
    pub detail: String,
    /// Lower-case kind name such as `function` or `variable`.
    pub kind: &'static str,
    /// Text to insert when no `edit` is given.
    pub insert_text: String,
    /// Replacement the server asked for, taking precedence over `insert_text`.
    pub edit: Option<TextEdit>,
    pub sort_text: String,
    pub filter_text: String,
    /// Changes elsewhere in the file that come with it: its import.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_edits: Vec<TextEdit>,
    /// The item as the server sent it, when the server has to be asked for
    /// `extra_edits` with it.
    #[serde(skip)]
    pub resolve: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LspLocation {
    pub path: String,
    pub range: LspRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SymbolInfo {
    pub name: String,
    pub kind: &'static str,
    pub detail: String,
    /// Nesting depth, for outline display.
    pub depth: usize,
    pub location: LspLocation,
}

/// A function in a call hierarchy.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CallItem {
    pub name: String,
    pub kind: &'static str,
    pub detail: String,
    /// Where to go: the call for a caller, else the function.
    pub path: String,
    pub range: LspRange,
    /// The item as the server sent it, which it wants back.
    #[serde(skip)]
    pub raw: serde_json::Value,
}

/// A quick fix or refactoring offered at a position.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CodeAction {
    pub title: String,
    /// Kind such as `quickfix` or `refactor.extract`; empty when not given.
    pub kind: String,
    /// Edits to apply directly.
    pub files: Vec<FileEdits>,
    /// A server command to run after (or instead of) the edits; the server
    /// answers it by asking the client to apply an edit.
    pub command: Option<serde_json::Value>,
}

/// The signature of the call being typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignatureInfo {
    pub label: String,
    /// Char range of the active parameter inside `label`.
    pub active: Option<(usize, usize)>,
}

/// Text the server wants shown at a position without it being in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InlayHint {
    pub position: LspPosition,
    /// Label with its padding applied.
    pub label: String,
}

/// A stretch of one line the server classified, e.g. as a parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SemanticToken {
    pub start: LspPosition,
    /// Length in UTF-16 units; tokens never span lines.
    pub length: usize,
    /// Token type from the server's legend, e.g. `parameter` or `macro`.
    pub kind: String,
}
