//! Semantic highlighting: the language server's classification of names
//! (parameters, macros, types, enum members) drawn over the tree-sitter
//! colours.

use crate::ide::Ide;
use crate::refresh::{Later, Refresh};
use aide_editor::{visual_column, Document};
use aide_lsp::{LspPosition, Request, SemanticToken};
use aide_text::{Change, RopeExt};
use serde_json::json;
use std::collections::BTreeMap;

/// A classified stretch of text, in char offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    /// Theme scope it is drawn with.
    pub scope: &'static str,
}

#[derive(Default)]
pub struct SemanticState {
    by_path: BTreeMap<String, Vec<Token>>,
    refresh: Refresh,
    /// Edited files, asked about again when typing rests.
    later: Later,
}

/// How long typing must rest before the server is asked for the colours
/// of the edited file again.
const REST_MS: u64 = 250;

/// Theme scope of a token type; `None` leaves the tree-sitter colour.
pub fn scope_for(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "namespace" => "namespace",
        "type" | "class" | "struct" | "interface" | "enum" | "typeParameter" | "concept" => "type.user",
        "parameter" => "variable.parameter",
        "enumMember" => "constant",
        "macro" => "function.macro",
        "function" | "method" => "function",
        "property" => "property",
        _ => return None,
    })
}

/// Moves tokens with the text; tokens an edit touches are dropped (the
/// tree-sitter colour shows until the server answers again).
pub fn shift_tokens(tokens: &mut Vec<Token>, changes: &[Change]) {
    for change in changes {
        tokens.retain(|token| token.end < change.start_char || token.start > change.old_end_char);

        for token in tokens.iter_mut().filter(|token| token.start > change.old_end_char) {
            token.start = token.start + change.new_end_char - change.old_end_char;
            token.end = token.end + change.new_end_char - change.old_end_char;
        }
    }
}

/// A coloured cell range of one tab-expanded line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRange {
    pub start: usize,
    pub end: usize,
    pub scope: &'static str,
}

/// Converts the positions of a server, which come line after line, to
/// char offsets: the line is looked up once, and in a line of plain
/// ASCII (nearly all code) a column is its own offset.
struct LineOffsets<'a> {
    rope: &'a aide_text::Rope,
    /// The line looked up last: its number, start and ASCII length.
    line: Option<(usize, usize, Option<usize>)>,
}

impl<'a> LineOffsets<'a> {
    fn new(rope: &'a aide_text::Rope) -> Self {
        Self { rope, line: None }
    }

    fn offset(&mut self, position: LspPosition) -> usize {
        if position.line >= self.rope.len_lines() {
            return self.rope.len_chars();
        }

        if self.line.is_none_or(|(line, _, _)| line != position.line) {
            let slice = self.rope.line(position.line);
            let ascii = (slice.len_bytes() == slice.len_chars()).then(|| self.rope.line_len(position.line));
            self.line = Some((position.line, self.rope.line_to_char(position.line), ascii));
        }

        match self.line {
            Some((_, start, Some(length))) => start + position.character.min(length),
            _ => position.to_offset(self.rope),
        }
    }
}

impl Ide {
    fn tokens_of(&self, document: &Document) -> &[Token] {
        let tokens = document.path.as_ref().filter(|_| document.settings.semantic_highlighting).and_then(|path| self.semantic.by_path.get(path));
        tokens.map(Vec::as_slice).unwrap_or_default()
    }

    /// Semantic colours of line `line`, in cells of the tab-expanded text.
    pub(crate) fn line_token_cells(&self, document: &Document, line: usize) -> Vec<CellRange> {
        let tokens = self.tokens_of(document);

        if tokens.is_empty() {
            return Vec::new();
        }

        let rope = document.rope();
        let (start, text) = (rope.line_start(line), rope.line_text(line));
        let end = start + text.chars().count();
        let first = tokens.partition_point(|token| token.end <= start);
        let tab_width = document.settings.indent_width.max(1);
        let cell = |offset: usize| visual_column(&text, offset.clamp(start, end) - start, tab_width);
        tokens[first..]
            .iter()
            .take_while(|token| token.start < end)
            .map(|token| CellRange { start: cell(token.start), end: cell(token.end), scope: token.scope })
            .collect()
    }

    pub(crate) fn tokens_follow(&mut self, path: &str, changes: &[Change]) {
        if let Some(tokens) = self.semantic.by_path.get_mut(path) {
            shift_tokens(tokens, changes);
        }

        // The shifted colours serve while typing goes on.
        let due = self.services.clock.now_ms() + REST_MS;
        self.semantic.later.defer(path, due);
    }

    /// Asks for the colours of the files whose typing has rested.
    pub(crate) fn tokens_tick(&mut self) {
        let now = self.services.clock.now_ms();

        for path in self.semantic.later.take_due(now) {
            self.request_tokens(&path);
            self.request_problems(&path);
        }
    }

    /// Milliseconds until [`Ide::tokens_tick`] has something to do.
    pub(crate) fn tokens_wait(&self) -> Option<u64> {
        self.semantic.later.wait(self.services.clock.now_ms())
    }

    /// Asks for the semantic tokens of a file, one request at a time.
    pub(crate) fn request_tokens(&mut self, path: &str) {
        let Some(index) = self.editors.find_path(path) else {
            return;
        };
        let document = self.editors.document(index).filter(|document| document.settings.semantic_highlighting && !document.is_large());
        let Some(language) = document.and_then(|document| document.language.clone()) else {
            return;
        };

        if !self.semantic.refresh.may_ask(path, self.lsp.host_of(&language)) {
            return;
        }

        let params = json!({ "textDocument": aide_lsp::text_document(path) });

        if self.lsp_request(index, Request::SemanticTokens, params, false).is_some() {
            self.semantic.refresh.sent(path);
        }
    }

    pub(crate) fn store_tokens(&mut self, path: &str, tokens: &[SemanticToken]) {
        if self.semantic.refresh.answered(path) {
            return self.request_tokens(path);
        }

        let Some(document) = self.editors.find_path(path).and_then(|index| self.editors.document(index)) else {
            return;
        };
        let mut lines = LineOffsets::new(document.rope());
        let convert = |token: &SemanticToken| {
            let scope = scope_for(&token.kind)?;
            let start = lines.offset(token.start);
            let end = lines.offset(LspPosition { line: token.start.line, character: token.start.character + token.length });
            Some(Token { start, end, scope })
        };
        let mut tokens: Vec<Token> = tokens.iter().filter_map(convert).collect();
        tokens.sort_by_key(|token| token.start);
        self.semantic.by_path.insert(path.to_string(), tokens);
        self.request_redraw();
    }

    pub(crate) fn tokens_failed(&mut self, path: &str, language: &str, unsupported: bool) {
        self.semantic.refresh.failed(path, language, unsupported);
    }

    pub(crate) fn clear_server_views(&mut self) {
        self.semantic = SemanticState::default();
        self.lsp.asked_problems = Refresh::default();
        self.hints.clear();
        self.clear_lenses();
    }

    /// Asks again for everything the server draws into the editor of `path`.
    pub(crate) fn refresh_server_views(&mut self, path: &str) {
        self.request_hints(path);
        self.request_tokens(path);
    }

    pub(crate) fn refresh_server_views_of_open_files(&mut self) {
        let paths: Vec<String> = self.editors.document_tabs().into_iter().filter_map(|index| self.editors.document(index)?.path.clone()).collect();

        for path in paths {
            self.refresh_server_views(&path);
        }

        self.request_problems_of_open_files();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;

    fn token(start: usize, end: usize) -> Token {
        Token { start, end, scope: "variable.parameter" }
    }

    #[test]
    fn server_positions_become_offsets_also_past_wide_characters() {
        let rope = aide_text::Rope::from_str("let a = 1;\nlet s = \"\u{1F600} é\"; x\nend");
        let mut lines = LineOffsets::new(&rope);

        for (line, character) in [(0, 0), (0, 4), (0, 99), (1, 3), (1, 12), (1, 17), (2, 2), (9, 0)] {
            let position = LspPosition { line, character };
            assert_eq!(lines.offset(position), position.to_offset(&rope), "{line}:{character}");
        }
    }

    #[test]
    fn colours_are_asked_for_again_once_typing_rests() {
        let mut ide = ide("int f(int a);\n");
        ide.tokens_follow("/w/a.c", &[]);
        ide.tokens_follow("/w/a.c", &[]);
        assert!(ide.tokens_wait().is_some_and(|wait| wait <= REST_MS));
        ide.semantic.later.defer("/w/a.c", 0);
        ide.tokens_tick();
        assert_eq!(ide.tokens_wait(), None);
    }

    fn ide(text: &str) -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", text)));
        ide.open_file("/w/a.c").unwrap();
        ide
    }

    #[test]
    fn server_tokens_become_cell_ranges_of_their_line() {
        let mut ide = ide("int a;\n\tf(count);\n");
        let tokens = [
            SemanticToken { start: LspPosition { line: 1, character: 1 }, length: 1, kind: "function".into() },
            SemanticToken { start: LspPosition { line: 1, character: 3 }, length: 5, kind: "parameter".into() },
            SemanticToken { start: LspPosition { line: 0, character: 4 }, length: 1, kind: "variable".into() },
        ];
        ide.store_tokens("/w/a.c", &tokens);
        let document = ide.editors.active_document().unwrap();
        assert!(ide.line_token_cells(document, 0).is_empty(), "plain variables keep the tree-sitter colour");
        let cells = ide.line_token_cells(document, 1);
        assert_eq!(cells, [CellRange { start: 4, end: 5, scope: "function" }, CellRange { start: 6, end: 11, scope: "variable.parameter" }]);
    }

    #[test]
    fn tokens_move_with_edits_and_touched_ones_go() {
        let mut ide = ide("ab cd ef\n");
        ide.semantic.by_path.insert("/w/a.c".into(), vec![token(0, 2), token(3, 5), token(6, 8)]);
        let selection = serde_json::json!({ "selections": [{ "start": { "line": 1, "column": 5 }, "end": { "line": 1, "column": 5 } }] });
        ide.run_command("editor.set_selection", selection).unwrap();
        ide.edit(EditorAction::Insert("xx".into()));
        ide.lsp_sync();
        assert_eq!(ide.semantic.by_path["/w/a.c"], [token(0, 2), token(8, 10)]);
    }
}
