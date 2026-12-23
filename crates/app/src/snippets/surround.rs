//! Surround With: puts an `if`, a loop or the like around whole lines.
//! What to choose from are snippets that have a place for the selection.

use super::{Entry, Library};
use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem};
use aide_editor::{EditorAction, Snippet};
use aide_text::RopeExt;

const BUILTIN: &str = include_str!("surround.toml");
const SELECTED: &str = "TM_SELECTED_TEXT";

/// Takes the indentation that all lines share off them, and puts `lead`
/// before every line but the first; empty lines stay empty.
fn reindented(text: &str, lead: &str) -> String {
    let blank = |line: &&str| line.trim().is_empty();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let shared = text.lines().filter(|line| !blank(line)).map(indent).min().unwrap_or(0);
    let place = |(index, line): (usize, &str)| match (blank(&line), index) {
        (true, _) => String::new(),
        (false, 0) => line[shared..].to_string(),
        (false, _) => format!("{lead}{}", &line[shared..]),
    };
    text.lines().enumerate().map(place).collect::<Vec<_>>().join("\n")
}

/// The tabs before the place of the selection in a body.
fn lead_of(body: &str) -> &str {
    let before = body.find(SELECTED).map_or("", |at| body[..at].trim_end_matches(['$', '{']));
    let line = before.rsplit('\n').next().unwrap_or_default();

    if line.chars().all(|c| c == '\t') {
        line
    } else {
        ""
    }
}

impl Ide {
    /// Reads the ones of AIDE each time: it is a rare action, so nothing
    /// is kept for it.
    fn surround_entries(&self) -> Vec<(String, Entry)> {
        let mut own = Library::default();
        let language = self.snippet_language();
        // A test makes sure that this one is well formed.
        let _ = own.add(BUILTIN);
        let from_user = self.snippet_library().of(&language).filter(|(_, entry)| entry.body.contains(SELECTED));
        let mut entries: Vec<(String, Entry)> = from_user.map(|(name, entry)| (name.clone(), entry.clone())).collect();
        let added = own.of(&language).filter(|(name, _)| !entries.iter().any(|(known, _)| known == *name)).map(|(name, entry)| (name.clone(), entry.clone()));
        let mut added: Vec<(String, Entry)> = added.collect();
        // The one used most is a single Enter away.
        added.sort_by_key(|(name, _)| name != "if");
        entries.extend(added);
        entries
    }

    /// Rows of the Surround With popup.
    pub(crate) fn surround_items(&self, query: &str) -> Vec<PopupItem> {
        let matches = |(name, entry): &(String, Entry)| [name, &entry.description].iter().any(|text| aide_workspace::fuzzy_score(query, text).is_some());
        let item = |(name, entry): (String, Entry)| PopupItem { label: name.clone(), detail: entry.description, action: PopupAction::Surround(name) };
        self.surround_entries().into_iter().filter(matches).map(item).collect()
    }

    /// Puts `name` around the selected lines, or around the line of the
    /// caret, and goes to the first place to fill in.
    pub fn surround_with(&mut self, name: &str) -> Result<(), String> {
        let entry = self.surround_entries().into_iter().find(|(known, _)| known == name).map(|(_, entry)| entry);
        let entry = entry.ok_or_else(|| format!("nothing called `{name}` can surround code of this file"))?;
        let (document, view) = self.editors.active_document().zip(self.editors.active_view()).ok_or("no file is open")?;
        let (rope, selection) = (document.rope(), view.selections.primary());
        let (first, last) = (rope.offset_to_point(selection.start()).line, rope.offset_to_point(selection.end()));
        // A selection that ends before a line does not take that line.
        let last = if last.column == 0 && last.line > first { last.line - 1 } else { last.line };
        let start = rope.line_start(first);
        let text = rope.slice(start..rope.line_end(last)).to_string();

        if text.trim().is_empty() {
            return Err("select the lines to surround first".to_string());
        }

        let indent = rope.line_text(first).chars().take_while(|c| c.is_whitespace()).count();
        let (from, to) = (start + indent, rope.line_end(last));
        let inner = reindented(&text, lead_of(&entry.body));
        let snippet = Snippet::parse(&entry.body, &|variable| if variable == SELECTED { Some(inner.clone()) } else { self.snippet_variable(variable, "") });
        self.edit(EditorAction::SetCursor { offset: from, extend: false });
        self.edit(EditorAction::SetCursor { offset: to, extend: true });
        self.edit(EditorAction::InsertSnippet { snippet, typed: 0 });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    #[test]
    fn an_if_is_the_first_choice() {
        let first = |file: &str| ide(file, "x\n").surround_items("").first().map(|item| item.label.clone());
        assert_eq!((first("a.rs").as_deref(), first("a.py").as_deref()), (Some("if"), Some("if")));
    }

    fn ide(name: &str, text: &str) -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file(&format!("/w/{name}"), text)));
        ide.open_folder("/w").unwrap();
        ide.open_file(&format!("/w/{name}")).unwrap();
        ide
    }

    fn text(ide: &Ide) -> String {
        ide.editors.active_document().unwrap().buffer().text()
    }

    #[test]
    fn the_list_is_well_formed_and_every_entry_takes_the_selection() {
        let mut library = Library::default();
        library.add(BUILTIN).unwrap();

        for (name, entry) in library.0.values().flatten() {
            let shown = Snippet::parse(&entry.body, &|_| Some("CODE".into())).preview();
            assert!(shown.contains("CODE") && !shown.contains('$') && !entry.description.is_empty(), "{name}: {shown}");
        }
    }

    #[test]
    fn the_selected_lines_go_inside_with_their_shape() {
        let mut ide = ide("a.rs", "fn a() {\n    let x = 1;\n\n    if x > 0 {\n        b(\"$x\");\n    }\n}\n");
        ide.edit(EditorAction::SetCursor { offset: 15, extend: false });
        ide.edit(EditorAction::SetCursor { offset: 62, extend: true });
        ide.surround_with("if").unwrap();
        let inside = "        let x = 1;\n\n        if x > 0 {\n            b(\"$x\");\n        }\n    }\n}\n";
        assert_eq!(text(&ide), format!("fn a() {{\n    if condition {{\n{inside}"));
        ide.edit(EditorAction::Undo);
        assert!(text(&ide).starts_with("fn a() {\n    let x"), "one step to undo");
    }

    #[test]
    fn without_a_selection_the_line_of_the_caret_is_taken() {
        let mut ide = ide("a.py", "def f():\n    g()\n");
        ide.edit(EditorAction::SetCursor { offset: 14, extend: false });
        ide.run_command("editor.surround_with", serde_json::json!({ "name": "try" })).unwrap();
        assert_eq!(text(&ide), "def f():\n    try:\n        g()\n    except Exception as error:\n        raise\n");
        ide.edit(EditorAction::SetCursor { offset: text(&ide).len(), extend: false });
        assert!(ide.surround_with("for").is_err() && ide.surround_with("loop").is_err());
    }

    #[test]
    fn a_snippet_of_the_user_with_a_place_for_the_selection_is_offered() {
        let mut ide = ide("a.rs", "x();\ny();\n");
        ide.services.fs.write("/user/snippets.toml", b"[\"rust\".time]\ndescription = \"timer\"\nbody = \"time! {\\n\\t$TM_SELECTED_TEXT\\n}\"\n").unwrap();
        ide.snippets_saved("/user/snippets.toml");
        ide.edit(EditorAction::SetCursor { offset: 0, extend: false });
        ide.edit(EditorAction::SetCursor { offset: 5, extend: true });
        ide.run_command("editor.surround_with", serde_json::Value::Null).unwrap();
        assert_eq!(ide.popup.as_ref().unwrap().items[0].label, "time");
        assert!(ide.surround_items("loop").iter().any(|item| item.label == "while"));
        ide.close_popup();
        ide.surround_with("time").unwrap();
        assert_eq!(text(&ide), "time! {\n    x();\n}\ny();\n", "the line after the selection is not in it");
    }
}
