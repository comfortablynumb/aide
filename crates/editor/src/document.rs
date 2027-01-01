use crate::reparse::Reparse;
use aide_syntax::{highlight_range, syntax_errors, Grammar, HighlightSpan, Lexical, SyntaxIssue, Tree};
use aide_text::{Buffer, Change, EditSelections, HistoryState, LineEnding, Rope, SelectionSet, TextError, Transaction};
use aide_workspace::{EditorSettings, Encoding, Indent};
use std::ops::Range;
use std::sync::Arc;

/// Files larger than this (in bytes) are edited without a syntax tree.
/// Above this size a file is "large": features that process the whole
/// file after every edit are left out so that typing stays instant.
pub const LARGE_FILE_BYTES: usize = 2 * 1024 * 1024;
pub const SYNTAX_SIZE_LIMIT: usize = 4 * 1024 * 1024;

/// Everything needed to open a document.
#[derive(Default)]
pub struct DocumentConfig {
    pub path: Option<String>,
    pub language: Option<String>,
    pub settings: EditorSettings,
    pub grammar: Option<Arc<Grammar>>,
}

/// A buffer plus what is derived from it: syntax tree and pending changes
/// for language servers. Several views may show one document.
pub struct Document {
    pub path: Option<String>,
    pub language: Option<String>,
    pub settings: EditorSettings,
    /// How the file is stored; it is saved the same way.
    pub encoding: Encoding,
    /// The indentation found in the text or chosen, in place of the one
    /// of the settings.
    indent: Option<Indent>,
    /// The file is an image: the text is empty and stays that way.
    picture: bool,
    pub(crate) buffer: Buffer,
    pub(crate) grammar: Option<Arc<Grammar>>,
    /// The format of a data file coloured line by line, when there is no
    /// grammar for it.
    pub(crate) lexical: Option<Lexical>,
    pub(crate) tree: Option<Tree>,
    pub(crate) reparse: Reparse,
    pub(crate) syntax_version: u64,
    outbox: Vec<Change>,
}

/// The language that was given, or the one the text is coloured as.
fn named(language: Option<String>, lexical: Option<Lexical>) -> Option<String> {
    language.or(lexical.map(|lexical| lexical.name().to_string()))
}

impl Document {
    pub fn new(text: &str, config: DocumentConfig) -> Self {
        let buffer = Buffer::from_text(text);
        let grammar = config.grammar.filter(|_| text.len() <= SYNTAX_SIZE_LIMIT);
        let lexical = config.path.as_deref().filter(|_| grammar.is_none()).and_then(Lexical::for_path);
        let language = named(config.language, lexical);
        let (path, settings) = (config.path, config.settings);
        let (encoding, reparse) = (Encoding::default(), Reparse::default());
        let mut document = Self {
            path,
            language,
            settings,
            encoding,
            indent: None,
            picture: false,
            buffer,
            grammar,
            lexical,
            tree: None,
            reparse,
            syntax_version: 0,
            outbox: Vec::new(),
        };
        document.first_parse();
        document
    }

    /// Stands for an image file, which has no text to change or save.
    pub fn of_picture(config: DocumentConfig) -> Self {
        Self { picture: true, ..Self::new("", config) }
    }

    pub fn is_picture(&self) -> bool {
        self.picture
    }

    /// Takes other settings; an indentation of the file's own stays.
    pub fn set_settings(&mut self, settings: EditorSettings) {
        self.settings = settings;
        self.set_indent(self.indent);
    }

    pub fn set_indent(&mut self, indent: Option<Indent>) {
        self.indent = indent;

        if let Some(indent) = indent {
            (self.settings.indent_style, self.settings.indent_width) = (indent.style, indent.width);
        }
    }

    /// Ends the lines in another way when saving; false if they end so.
    pub fn set_line_ending(&mut self, ending: LineEnding) -> bool {
        let changes = self.buffer.line_ending() != ending;

        if changes {
            self.buffer.set_line_ending(ending);
            self.buffer.mark_unsaved();
        }

        changes
    }

    /// See [`LARGE_FILE_BYTES`].
    pub fn is_large(&self) -> bool {
        self.buffer.rope().len_bytes() > LARGE_FILE_BYTES
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn rope(&self) -> &Rope {
        self.buffer.rope()
    }

    pub fn grammar(&self) -> Option<&Arc<Grammar>> {
        self.grammar.as_ref()
    }

    /// Changes what language the text counts as; its colours stay.
    pub fn set_language(&mut self, language: Option<String>) {
        self.language = named(language, self.lexical);
    }

    pub fn lexical(&self) -> Option<Lexical> {
        self.lexical
    }

    /// Colours an SQL file as `dialect`; other files are left alone.
    pub fn set_sql_dialect(&mut self, dialect: aide_syntax::SqlDialect) {
        if self.lexical.is_some_and(|lexical| lexical.sql_dialect().is_some()) {
            self.lexical = Some(Lexical::Sql(dialect));
        }
    }

    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// Applies an edit, reparses incrementally and queues the changes.
    pub fn edit(&mut self, transaction: &Transaction, selections: EditSelections) -> Result<(), TextError> {
        if self.picture {
            return Err(TextError::NotText);
        }

        let changes = self.buffer.apply(transaction, selections)?;
        self.after_changes(changes);
        Ok(())
    }

    pub fn undo(&mut self) -> Option<SelectionSet> {
        let reverted = self.buffer.undo()?;
        self.after_changes(reverted.changes);
        Some(reverted.selections)
    }

    pub fn redo(&mut self) -> Option<SelectionSet> {
        let reverted = self.buffer.redo()?;
        self.after_changes(reverted.changes);
        Some(reverted.selections)
    }

    /// Leaves nothing to undo or redo.
    pub fn forget_history(&mut self) {
        self.buffer.restore_history(HistoryState::default());
    }

    pub fn break_undo_group(&mut self) {
        self.buffer.break_undo_group();
    }

    /// What is written to the file and how it is stored: as it was, or as
    /// UTF-8 when that has no place for one of the characters.
    pub fn bytes_for_save(&self) -> (Vec<u8>, Encoding) {
        self.encoding.encode_or_utf8(&self.buffer.text_for_save())
    }

    pub fn mark_saved(&mut self) {
        self.buffer.mark_saved();
    }

    pub fn mark_unsaved(&mut self) {
        self.buffer.mark_unsaved();
    }

    /// Changes made since the last [`Document::take_changes`], oldest first.
    pub fn pending_changes(&self) -> &[Change] {
        &self.outbox
    }

    /// Changes made since the last call, in replay order (for LSP sync).
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.outbox)
    }

    /// Highlight spans for a byte range; empty without a grammar.
    pub fn highlights(&self, byte_range: Range<usize>) -> Vec<HighlightSpan> {
        match (&self.grammar, &self.tree) {
            (Some(grammar), Some(tree)) => highlight_range(grammar, tree, self.rope(), byte_range),
            _ => Vec::new(),
        }
    }

    pub fn scope_name(&self, scope: u32) -> &str {
        self.grammar.as_ref().and_then(|grammar| grammar.scope_names().get(scope as usize).copied()).unwrap_or("")
    }

    /// Parser-level errors (the instant validation layer).
    pub fn syntax_issues(&self, limit: usize) -> Vec<SyntaxIssue> {
        self.tree.as_ref().map(|tree| syntax_errors(tree, limit)).unwrap_or_default()
    }

    fn after_changes(&mut self, changes: Vec<Change>) {
        self.reparse_after(&changes);
        self.outbox.extend(changes);
    }
}
