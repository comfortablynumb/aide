use aide_editor::{apply_action, Document, DocumentConfig, EditorAction as A, Motion, View};
use aide_text::{Selection, SelectionSet};
use aide_workspace::EditorSettings;

struct Editor {
    doc: Document,
    view: View,
}

impl Editor {
    fn new(text: &str) -> Self {
        let settings = EditorSettings { comment_line: Some("//".into()), ..EditorSettings::default() };
        let doc = Document::new(text, DocumentConfig { settings, ..DocumentConfig::default() });
        Self { doc, view: View::default() }
    }

    fn at(text: &str, offset: usize) -> Self {
        let mut editor = Self::new(text);
        editor.run(A::SetCursor { offset, extend: false });
        editor
    }

    fn run(&mut self, action: A) -> &mut Self {
        apply_action(&mut self.doc, &mut self.view, action);
        self
    }

    fn type_str(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.run(A::Insert(c.to_string()));
        }

        self
    }

    fn text(&self) -> String {
        self.doc.buffer().text()
    }

    fn cursors(&self) -> Vec<usize> {
        self.view.selections.items().iter().map(|selection| selection.head).collect()
    }
}

#[test]
fn typing_and_auto_pairs() {
    let mut editor = Editor::new("");
    editor.type_str("foo(");
    assert_eq!(editor.text(), "foo()");
    assert_eq!(editor.cursors(), vec![4]);
    editor.type_str("\"a");
    assert_eq!(editor.text(), "foo(\"a\")");
    editor.type_str("\")");
    assert_eq!(editor.text(), "foo(\"a\")");
    assert_eq!(editor.cursors(), vec![8]);
}

#[test]
fn backspace_removes_empty_pair_and_indent_stop() {
    let mut editor = Editor::new("");
    editor.type_str("(").run(A::Backspace);
    assert_eq!(editor.text(), "");
    let mut editor = Editor::at("        x", 8);
    editor.run(A::Backspace);
    assert_eq!(editor.text(), "    x");
}

#[test]
fn typing_over_selection_surrounds_with_pair() {
    let mut editor = Editor::new("word");
    editor.run(A::SelectAll).run(A::Insert("(".into()));
    assert_eq!(editor.text(), "(word)");
    assert_eq!(editor.view.selections.primary(), Selection::new(1, 5));
}

#[test]
fn newline_indents_and_opens_blocks() {
    let mut editor = Editor::at("    fn a() {}", 12);
    editor.run(A::Newline);
    assert_eq!(editor.text(), "    fn a() {\n        \n    }");
    assert_eq!(editor.cursors(), vec![21]);
    let mut editor = Editor::at("  let x;", 8);
    editor.run(A::Newline);
    assert_eq!(editor.text(), "  let x;\n  ");
}

#[test]
fn multi_cursor_typing_and_undo() {
    let mut editor = Editor::new("a\nb\nc");
    editor.run(A::AddCursorBelow).run(A::AddCursorBelow);
    assert_eq!(editor.cursors(), vec![0, 2, 4]);
    editor.run(A::Insert("- ".into()));
    assert_eq!(editor.text(), "- a\n- b\n- c");
    assert_eq!(editor.cursors(), vec![2, 6, 10]);
    editor.run(A::Undo);
    assert_eq!(editor.text(), "a\nb\nc");
    assert_eq!(editor.cursors(), vec![0, 2, 4]);
    editor.run(A::Redo);
    assert_eq!(editor.text(), "- a\n- b\n- c");
}

#[test]
fn add_next_occurrence_then_replace_all() {
    let mut editor = Editor::at("foo bar foo baz foo", 1);
    editor.run(A::AddNextOccurrence).run(A::AddNextOccurrence).run(A::AddNextOccurrence);
    assert_eq!(editor.view.selections.len(), 3);
    editor.run(A::Insert("x".into()));
    assert_eq!(editor.text(), "x bar x baz x");
    let mut editor = Editor::at("ab ab ab", 0);
    editor.run(A::SelectAllOccurrences);
    assert_eq!(editor.view.selections.len(), 3);
}

#[test]
fn movement_and_selection() {
    let mut editor = Editor::at("hello world\nsecond", 0);
    editor.run(A::Move { motion: Motion::WordRight, extend: true });
    assert_eq!(editor.view.selections.primary(), Selection::new(0, 5));
    editor.run(A::Move { motion: Motion::Right, extend: false });
    assert_eq!(editor.cursors(), vec![5]);
    editor.run(A::Move { motion: Motion::LineEnd, extend: false }).run(A::Move { motion: Motion::Down, extend: false });
    assert_eq!(editor.cursors(), vec![18]);
    editor.run(A::Move { motion: Motion::Up, extend: false });
    assert_eq!(editor.cursors(), vec![11]);
    editor.run(A::Move { motion: Motion::DocumentEnd, extend: true });
    assert_eq!(editor.view.selections.primary(), Selection::new(11, 18));
}

#[test]
fn line_commands() {
    let mut editor = Editor::at("one\ntwo\nthree", 5);
    editor.run(A::DuplicateLine);
    assert_eq!(editor.text(), "one\ntwo\ntwo\nthree");
    assert_eq!(editor.cursors(), vec![9]);
    editor.run(A::MoveLinesUp);
    assert_eq!(editor.text(), "one\ntwo\ntwo\nthree");
    editor.run(A::MoveLinesDown).run(A::MoveLinesDown);
    assert_eq!(editor.text(), "one\ntwo\nthree\ntwo");
    assert_eq!(editor.cursors(), vec![15]);
    editor.run(A::DeleteLine);
    assert_eq!(editor.text(), "one\ntwo\nthree");
    editor.run(A::SetCursor { offset: 0, extend: false }).run(A::DeleteLine);
    assert_eq!(editor.text(), "two\nthree");
}

#[test]
fn indent_outdent_and_tab() {
    let mut editor = Editor::new("a\nb\n\nc");
    editor.run(A::SelectAll).run(A::Tab);
    assert_eq!(editor.text(), "    a\n    b\n\n    c");
    editor.run(A::Outdent);
    assert_eq!(editor.text(), "a\nb\n\nc");
    let mut editor = Editor::at("ab", 2);
    editor.run(A::Tab);
    assert_eq!(editor.text(), "ab  ");
}

#[test]
fn toggles_line_comments() {
    let mut editor = Editor::new("  a\n    b\n\n  c");
    editor.run(A::SelectAll).run(A::ToggleLineComment);
    assert_eq!(editor.text(), "  // a\n  //   b\n\n  // c");
    editor.run(A::ToggleLineComment);
    assert_eq!(editor.text(), "  a\n    b\n\n  c");
}

#[test]
fn paste_distributes_lines_across_cursors() {
    let mut editor = Editor::new("\n");
    editor.run(A::SetSelections(SelectionSet::from_vec(vec![Selection::cursor(0), Selection::cursor(1)])));
    editor.run(A::Paste("x\ny".into()));
    assert_eq!(editor.text(), "x\ny");
    editor.run(A::Paste("(".into()));
    assert_eq!(editor.text(), "x(\ny(");
}

#[test]
fn word_deletion() {
    let mut editor = Editor::at("alpha beta gamma", 10);
    editor.run(A::DeleteWordLeft);
    assert_eq!(editor.text(), "alpha  gamma");
    editor.run(A::DeleteWordRight);
    assert_eq!(editor.text(), "alpha ");
    editor.run(A::Delete);
    assert_eq!(editor.text(), "alpha ");
}

#[test]
fn highlights_survive_edits() {
    let grammar = aide_syntax::Grammar::new(aide_syntax::GrammarSource {
        name: "rust",
        language: tree_sitter_rust::LANGUAGE.into(),
        highlights_query: tree_sitter_rust::HIGHLIGHTS_QUERY,
    })
    .unwrap();
    let config = DocumentConfig { grammar: Some(std::sync::Arc::new(grammar)), ..DocumentConfig::default() };
    let mut doc = Document::new("fn main() {}\n", config);
    let mut view = View::default();
    apply_action(&mut doc, &mut view, A::Insert("// note\n".into()));
    let first = aide_editor::display_line(&doc, 0);
    assert_eq!(first.runs[0].scope, "comment");
    let second = aide_editor::display_line(&doc, 1);
    assert!(second.runs.iter().any(|run| run.text == "fn" && run.scope == "keyword"));
    assert!(doc.syntax_issues(5).is_empty());
    assert_eq!(doc.take_changes().len(), 1);
}

#[test]
fn a_data_file_is_coloured_without_a_grammar() {
    use aide_editor::display_line;
    let config = DocumentConfig { path: Some("/w/package.json".into()), ..DocumentConfig::default() };
    let doc = Document::new("{\n\t\"name\": \"aide\", \"size\": 3\n}\n", config);
    assert_eq!(doc.language.as_deref(), Some("json"));
    let runs: Vec<(String, String)> = display_line(&doc, 1).runs.into_iter().map(|run| (run.text, run.scope)).collect();
    let expected =
        [("    ", ""), ("\"name\"", "property"), (": ", ""), ("\"aide\"", "string"), (", ", ""), ("\"size\"", "property"), (": ", ""), ("3", "number")];
    assert_eq!(runs, expected.map(|(text, scope)| (text.to_string(), scope.to_string())));
    let plain = Document::new("a: 1\n", DocumentConfig { path: Some("/w/notes.txt".into()), ..DocumentConfig::default() });
    assert_eq!((plain.language.clone(), display_line(&plain, 0).runs.len()), (None, 1));
}
