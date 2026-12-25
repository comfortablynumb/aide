//! Replacing text in the active file, and the matches shown while a
//! find prompt is open.

use crate::find::Query;
use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::settle::Settle;
use crate::tabs::DocId;
use aide_editor::EditorAction;
use aide_text::{Edit, Selection, SelectionSet};
use regex::{Captures, Regex};

/// The matches highlighted in the editor, until Escape is pressed.
pub struct FindMarks {
    pub pattern: Regex,
    /// How many there were when they were last looked for; `None` in a
    /// file too large to count in at every key.
    pub count: Option<usize>,
    /// The lines they are on, for the scroll bar, and the text these were
    /// looked for in.
    pub lines: Vec<u32>,
    source: Option<(DocId, u64)>,
    pub(crate) settle: Settle,
}

/// Counts the matches in `text` and finds the lines they begin on.
fn look_for(pattern: &Regex, text: &str) -> (usize, Vec<u32>) {
    let (mut count, mut lines, mut line, mut seen) = (0, Vec::new(), 0, 0);

    for hit in pattern.find_iter(text).filter(|hit| !hit.is_empty()) {
        line += text[seen..hit.start()].matches('\n').count() as u32;
        seen = hit.start();
        count += 1;

        if lines.last() != Some(&line) {
            lines.push(line);
        }
    }

    (count, lines)
}

/// What goes in place of a match; in a regular expression `$1` stands
/// for its first group.
pub(crate) fn replacement_of(found: &Captures, (query, replacement): (&Query, &str)) -> String {
    if !query.regex {
        return replacement.to_string();
    }

    let mut text = String::new();
    found.expand(replacement, &mut text);
    text
}

impl Ide {
    /// Highlights what the open find prompt would find and counts it.
    pub(crate) fn preview_find(&mut self) {
        let Some(popup) = self.popup.as_ref().filter(|popup| matches!(popup.mode, PopupMode::Find | PopupMode::Replace)) else {
            return;
        };
        let query = self.search.query(&popup.query);
        self.mark_matches(&query);
    }

    pub(crate) fn mark_matches(&mut self, query: &Query) {
        let pattern = query.compile().ok().filter(|_| !query.text.is_empty());
        self.find.marks = pattern.map(|pattern| FindMarks { pattern, count: None, lines: Vec::new(), source: None, settle: Settle::default() });
        self.refresh_marks();
        self.request_redraw();
    }

    /// Looks for the marked matches again when another text is in view;
    /// while somebody types, once they pause.
    pub(crate) fn refresh_marks(&mut self) {
        let now = self.services.clock.now_ms();
        let active = self.editors.active.and_then(|index| Some((self.editors.tabs.get(index)?.doc, self.editors.document(index)?)));
        let source = active.map(|(doc, document)| (doc, document.buffer().version()));
        let Some(marks) = self.find.marks.as_mut() else {
            return;
        };

        if marks.source == source {
            return marks.settle.done();
        }

        if let Some(((known, _), (doc, version))) = marks.source.zip(source) {
            if known == doc && marks.settle.waits(version, now) {
                return;
            }
        }

        let text = active.filter(|(_, document)| !document.is_large()).map(|(_, document)| document.rope().to_string());
        let found = text.map(|text| look_for(&marks.pattern, &text));
        marks.count = found.as_ref().map(|(count, _)| *count);
        marks.lines = found.map(|(_, lines)| lines).unwrap_or_default();
        marks.source = source;
        marks.settle.done();
    }

    /// `12 matches`, for the find prompts.
    pub(crate) fn find_count(&self) -> Option<String> {
        let count = self.find.marks.as_ref()?.count?;
        Some(format!("{count} match{}", if count == 1 { "" } else { "es" }))
    }

    /// Enter or a button of the Replace prompt.
    pub(crate) fn replace_from_prompt(&mut self, all: bool) {
        let Some(popup) = self.popup.as_ref().filter(|popup| popup.mode == PopupMode::Replace) else {
            return;
        };
        let (query, replacement) = (self.search.query(&popup.query), self.search.replacement.to_string());
        let done = match all {
            true => self.replace_all(&query, &replacement).map(|count| {
                self.close_popup();
                self.set_status(format!("Replaced {count} match{}", if count == 1 { "" } else { "es" }));
            }),
            false => self.replace_next(&query, &replacement).map(|_| self.preview_find()),
        };

        if let Err(error) = done {
            self.set_status(error);
        }
    }

    /// Replaces every match in the active file, as one edit to undo, and
    /// returns how many there were.
    pub fn replace_all(&mut self, query: &Query, replacement: &str) -> Result<usize, String> {
        if query.text.is_empty() {
            return Err("type what to find first".to_string());
        }

        let pattern = query.compile()?;
        let index = self.editors.active.ok_or("no file is open")?;
        let rope = self.editors.document(index).ok_or("no file is open")?.rope();
        let text = rope.to_string();
        let edits: Vec<Edit> = pattern
            .captures_iter(&text)
            .filter_map(|found| {
                let hit = found.get(0).filter(|hit| !hit.is_empty())?;
                Some(Edit::new(rope.byte_to_char(hit.start()), rope.byte_to_char(hit.end()), replacement_of(&found, (query, replacement))))
            })
            .collect();
        let count = edits.len();
        self.find.last = Some(query.clone());

        if count > 0 {
            self.apply_edits_to_tab(index, edits).map_err(|error| error.to_string())?;
        }

        Ok(count)
    }

    /// Replaces the match that is selected, if one is, and selects the
    /// next. Returns whether one was replaced.
    pub fn replace_next(&mut self, query: &Query, replacement: &str) -> Result<bool, String> {
        if query.text.is_empty() {
            return Err("type what to find first".to_string());
        }

        let pattern = query.compile()?;
        let edit = self.selected_match(&pattern, (query, replacement));
        let replaced = edit.is_some();

        if let Some((index, edit)) = edit.and_then(|edit| Some((self.editors.active?, edit))) {
            let after = edit.start + edit.text.chars().count();
            self.apply_edits_to_tab(index, vec![edit]).map_err(|error| error.to_string())?;
            self.edit(EditorAction::SetSelections(SelectionSet::single(Selection::cursor(after))));
        }

        self.find_in_file(query, true)?;
        Ok(replaced)
    }

    /// The edit that replaces the selection when it is a match.
    fn selected_match(&self, pattern: &Regex, with: (&Query, &str)) -> Option<Edit> {
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        let (rope, selection) = (document.rope(), view.selections.primary());
        let text = rope.to_string();
        let found = pattern.captures_at(&text, rope.char_to_byte(selection.start()))?;
        let hit = found.get(0)?;
        let same = hit.start() == rope.char_to_byte(selection.start()) && hit.end() == rope.char_to_byte(selection.end()) && !hit.is_empty();
        same.then(|| Edit::new(selection.start(), selection.end(), replacement_of(&found, with)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::{Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.txt", "cat dog cat\nCat ñ cat\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide
    }

    fn text(ide: &Ide) -> String {
        ide.editors.active_document().unwrap().buffer().text()
    }

    fn press(ide: &mut Ide, key: Key, modifiers: Modifiers) {
        ide.dispatch_input(aide_ui::InputEvent::Key(KeyPress { key, modifiers, text: None }));
    }

    fn type_text(ide: &mut Ide, text: &str) {
        ide.dispatch_input(aide_ui::InputEvent::Key(KeyPress { key: Key::Char('x'), modifiers: Modifiers::NONE, text: Some(text.into()) }));
    }

    #[test]
    fn replacing_all_is_one_edit() {
        let mut ide = ide();
        assert_eq!(ide.replace_all(&Query::plain("cat"), "$1bird"), Ok(4));
        assert_eq!(text(&ide), "$1bird dog $1bird\n$1bird ñ $1bird\n", "plain text is taken as it is");
        ide.edit(EditorAction::Undo);
        assert_eq!(text(&ide), "cat dog cat\nCat ñ cat\n");
        let query = Query { text: "^(\\w+) (\\S+)".into(), regex: true, ..Query::default() };
        assert_eq!(ide.replace_all(&query, "$2 $1"), Ok(2));
        assert_eq!(text(&ide), "dog cat cat\nñ Cat cat\n");
        assert!(ide.replace_all(&Query::plain(""), "x").is_err());
    }

    #[test]
    fn the_prompt_replaces_one_at_a_time_or_all() {
        let mut ide = ide();
        ide.run_command("search.replace", serde_json::Value::Null).unwrap();
        type_text(&mut ide, "cat");
        assert_eq!(ide.find_count().as_deref(), Some("4 matches"));
        press(&mut ide, Key::Tab, Modifiers::NONE);
        type_text(&mut ide, "cow");
        press(&mut ide, Key::Enter, Modifiers::NONE);
        assert_eq!(text(&ide), "cat dog cat\nCat ñ cat\n", "first the match is shown");
        press(&mut ide, Key::Enter, Modifiers::NONE);
        assert_eq!((text(&ide).as_str(), ide.popup.is_some()), ("cow dog cat\nCat ñ cat\n", true));
        press(&mut ide, Key::Enter, Modifiers::CTRL);
        assert_eq!((text(&ide).as_str(), ide.popup.is_none()), ("cow dog cow\ncow ñ cow\n", true));
        assert!(!ide.search.editing_replacement);
    }

    #[test]
    fn matches_stay_highlighted_until_escape() {
        let mut ide = ide();
        ide.run_command("search.find", serde_json::Value::Null).unwrap();
        type_text(&mut ide, "cat");
        press(&mut ide, Key::Enter, Modifiers::NONE);
        assert!(ide.popup.is_none() && ide.find.marks.is_some());
        press(&mut ide, Key::Escape, Modifiers::NONE);
        assert!(ide.find.marks.is_none());
    }
}
