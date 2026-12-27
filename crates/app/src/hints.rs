//! Inlay hints: parameter names and inferred types the language server
//! reports, drawn between the characters of a line without being part of
//! the text.

use crate::ide::Ide;
use crate::refresh::Refresh;
use aide_editor::{offset_for_visual_column, visual_column, Document, View};
use aide_lsp::{InlayHint, LspPosition, LspRange, Request};
use aide_text::{Change, Point, Rope, RopeExt};
use std::collections::BTreeMap;

/// A hint shown before the character at `offset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub offset: usize,
    pub label: String,
}

impl Hint {
    fn width(&self) -> usize {
        self.label.chars().count()
    }
}

#[derive(Default)]
pub struct HintState {
    by_path: BTreeMap<String, Vec<Hint>>,
    refresh: Refresh,
}

impl HintState {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Moves hints with the text around them; hints inside replaced text go.
pub fn shift_hints(hints: &mut Vec<Hint>, changes: &[Change]) {
    for change in changes {
        hints.retain(|hint| hint.offset <= change.start_char || hint.offset >= change.old_end_char.max(change.start_char + 1));

        for hint in hints.iter_mut().filter(|hint| hint.offset > change.start_char) {
            hint.offset = hint.offset + change.new_end_char - change.old_end_char;
        }
    }
}

/// The hints whose offsets lie in `start..=end`, of a list sorted by offset.
pub fn hints_between(hints: &[Hint], start: usize, end: usize) -> &[Hint] {
    let first = hints.partition_point(|hint| hint.offset < start);
    let last = hints.partition_point(|hint| hint.offset <= end);
    &hints[first..last.max(first)]
}

/// One line of text with its hints, for converting between char columns
/// and screen cells.
pub struct HintedLine<'a> {
    pub text: &'a str,
    /// Offset of the first char of the line.
    pub start: usize,
    pub hints: &'a [Hint],
    pub tab_width: usize,
}

impl HintedLine<'_> {
    /// Screen cell of char `column`; hints at or before it push it right.
    pub fn cell(&self, column: usize) -> usize {
        let pushed: usize = self.hints.iter().filter(|hint| hint.offset - self.start <= column).map(Hint::width).sum();
        visual_column(self.text, column, self.tab_width) + pushed
    }

    /// Char column under screen `cell`; a cell inside a hint gives the
    /// column the hint sits at.
    pub fn column(&self, cell: usize) -> usize {
        let mut pushed = 0;

        for hint in self.hints {
            let column = hint.offset - self.start;
            let begins = visual_column(self.text, column, self.tab_width) + pushed;

            if cell < begins {
                break;
            }

            if cell < begins + hint.width() {
                return column;
            }

            pushed += hint.width();
        }

        offset_for_visual_column(self.text, cell - pushed, self.tab_width)
    }

    /// Where each hint goes in the tab-expanded line: (cell before any
    /// hint is inserted, label).
    pub fn inserts(&self) -> Vec<(usize, &str)> {
        self.hints.iter().map(|hint| (visual_column(self.text, hint.offset - self.start, self.tab_width), hint.label.as_str())).collect()
    }
}

/// Whether the hints of `line` are shown: always, except in a view that
/// wraps lines when they would push text over its edge.
pub(crate) fn has_room(view: &View, rope: &Rope, line: usize, hints: &[Hint]) -> bool {
    let Some(wrap) = view.wrap else {
        return true;
    };
    let width: usize = hints.iter().map(Hint::width).sum();
    !view.rows_of(rope, line).is_wrapped() && view.cell_of(rope, Point::new(line, rope.line_len(line))) + width <= wrap.width
}

impl Ide {
    /// Hints to draw for `document`: none when the setting is off.
    pub(crate) fn hints_of(&self, document: &Document) -> &[Hint] {
        let hints = document.path.as_ref().filter(|_| document.settings.inlay_hints).and_then(|path| self.hints.by_path.get(path));
        hints.map(Vec::as_slice).unwrap_or_default()
    }

    /// Hints of line `line` of the active editor, for a [`HintedLine`].
    pub(crate) fn line_hints(&self, line: usize) -> &[Hint] {
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return &[];
        };
        let rope = document.rope();
        let start = rope.line_start(line);
        let hints = hints_between(self.hints_of(document), start, start + rope.line_len(line));

        if hints.is_empty() || has_room(view, rope, line, hints) {
            hints
        } else {
            &[]
        }
    }

    pub(crate) fn hints_follow(&mut self, path: &str, changes: &[Change]) {
        if let Some(hints) = self.hints.by_path.get_mut(path) {
            shift_hints(hints, changes);
        }
    }

    /// Asks for the hints of the whole file, one request at a time.
    pub(crate) fn request_hints(&mut self, path: &str) {
        let Some(index) = self.editors.find_path(path) else {
            return;
        };
        let Some(document) = self.editors.document(index).filter(|document| document.settings.inlay_hints && !document.is_large()) else {
            return;
        };
        let language = document.language.clone().unwrap_or_default();

        if !self.hints.refresh.may_ask(path, self.lsp.host_of(&language)) {
            return;
        }

        let rope = document.rope();
        let range = LspRange { start: LspPosition { line: 0, character: 0 }, end: LspPosition::from_offset(rope, rope.len_chars()) };
        let params = aide_lsp::inlay_hints(path, range);

        if self.lsp_request(index, Request::InlayHints, params, false).is_some() {
            self.hints.refresh.sent(path);
        }
    }

    pub(crate) fn store_hints(&mut self, path: &str, hints: &[InlayHint]) {
        if self.hints.refresh.answered(path) {
            return self.request_hints(path);
        }

        let Some(document) = self.editors.find_path(path).and_then(|index| self.editors.document(index)) else {
            return;
        };
        let rope = document.rope();
        let mut hints: Vec<Hint> = hints.iter().map(|hint| Hint { offset: hint.position.to_offset(rope), label: hint.label.clone() }).collect();
        hints.sort_by_key(|hint| hint.offset);
        self.hints.by_path.insert(path.to_string(), hints);
        self.request_redraw();
    }

    /// A server that cannot give hints is not asked again.
    pub(crate) fn hints_failed(&mut self, path: &str, language: &str, unsupported: bool) {
        self.hints.refresh.failed(path, language, unsupported);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;

    fn hint(offset: usize, label: &str) -> Hint {
        Hint { offset, label: label.to_string() }
    }

    #[test]
    fn cells_and_columns_account_for_hints_and_tabs() {
        let hints = [hint(12, "a: "), hint(15, "b: ")];
        let line = HintedLine { text: "\tf(1, 2)", start: 10, hints: &hints, tab_width: 4 };
        assert_eq!([line.cell(0), line.cell(1), line.cell(2), line.cell(3), line.cell(5)], [0, 4, 8, 9, 14]);
        assert_eq!([line.column(0), line.column(4), line.column(5), line.column(6), line.column(8), line.column(9), line.column(14)], [0, 1, 2, 2, 2, 3, 5]);
        assert_eq!(line.inserts(), [(5, "a: "), (8, "b: ")]);
    }

    #[test]
    fn hints_are_found_by_line_and_follow_edits() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "f(1);\ng(2);\n")));
        ide.open_file("/w/a.c").unwrap();
        ide.hints.by_path.insert("/w/a.c".into(), vec![hint(2, "x: "), hint(8, "y: ")]);
        assert_eq!(ide.line_hints(1), [hint(8, "y: ")]);
        ide.edit(EditorAction::Insert("  ".into()));
        ide.lsp_sync();
        assert_eq!(ide.hints.by_path["/w/a.c"], [hint(4, "x: "), hint(10, "y: ")]);
    }

    #[test]
    fn hints_inside_replaced_text_are_dropped() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "abcdefghij\n")));
        ide.open_file("/w/a.c").unwrap();
        ide.hints.by_path.insert("/w/a.c".into(), vec![hint(1, "a"), hint(4, "b"), hint(9, "c")]);
        let selection = serde_json::json!({ "selections": [{ "start": { "line": 1, "column": 3 }, "end": { "line": 1, "column": 7 } }] });
        ide.run_command("editor.set_selection", selection).unwrap();
        ide.edit(EditorAction::Insert("X".into()));
        ide.lsp_sync();
        assert_eq!(ide.hints.by_path["/w/a.c"], [hint(1, "a"), hint(6, "c")]);
    }

    #[test]
    fn the_setting_turns_hints_off() {
        let fs = MemoryFs::new().with_file("/w/a.c", "f(1);\n").with_file("/w/.aide/settings.toml", "[editor]\ninlay_hints = false\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.c").unwrap();
        ide.hints.by_path.insert("/w/a.c".into(), vec![hint(2, "x: ")]);
        assert!(ide.hints_of(ide.editors.active_document().unwrap()).is_empty());
    }
}
