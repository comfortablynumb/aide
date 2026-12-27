//! Replace in Files: the matches are listed first, then a dialog asks,
//! then every file is rewritten. Files open in a tab are edited there, so
//! that it can be undone; the others are written to disk.

use crate::find::{FileSearch, Query};
use crate::form::{Field, Form, FormButton, FormEvent, FormKind};
use crate::ide::Ide;
use crate::replace::replacement_of;
use crate::util::count_of;
use aide_text::Edit;
use regex::Regex;
use serde::Serialize;
use std::ops::Range;

/// Matches looked for at most. Past it nothing is replaced: it would
/// change some files and not others.
pub(crate) const REPLACE_LIMIT: usize = 100_000;

/// What to do with the matches once the search ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacing {
    query: Query,
    replacement: String,
    /// Ask in a dialog first.
    asks: bool,
}

/// What was replaced.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Replaced {
    pub matches: usize,
    pub files: usize,
    /// Files that could not be read or written, and why.
    pub failed: Vec<String>,
}

/// The byte ranges to replace in `text` and what comes in their place.
/// Lines are looked at one by one, as the search does.
fn line_edits(text: &str, pattern: &Regex, with: (&Query, &str)) -> Vec<(Range<usize>, String)> {
    let mut edits = Vec::new();
    let mut start = 0;

    for whole in text.split_inclusive('\n') {
        let line = whole.strip_suffix('\n').map_or(whole, |line| line.strip_suffix('\r').unwrap_or(line));
        edits.extend(pattern.captures_iter(line).filter_map(|found| {
            let hit = found.get(0).filter(|hit| !hit.is_empty())?;
            Some((start + hit.start()..start + hit.end(), replacement_of(&found, with)))
        }));
        start += whole.len();
    }

    edits
}

pub(crate) fn with_edits(text: &str, edits: &[(Range<usize>, String)]) -> String {
    let mut result = String::with_capacity(text.len());
    let mut at = 0;

    for (range, new) in edits {
        result.push_str(&text[at..range.start]);
        result.push_str(new);
        at = range.end;
    }

    result.push_str(&text[at..]);
    result
}

impl Ide {
    /// Looks for what is to be replaced. When the search ends a dialog
    /// asks, unless `asks` is false: then [`Ide::replace_found`] follows.
    pub fn search_to_replace(&mut self, search: &FileSearch, (replacement, asks): (&str, bool)) -> Result<(), String> {
        if search.query.text.is_empty() {
            return Err("type what to find first".to_string());
        }

        self.search_project(&FileSearch { limit: REPLACE_LIMIT, ..search.clone() })?;
        self.find.replacing = Some(Replacing { query: search.query.clone(), replacement: replacement.to_string(), asks });
        Ok(())
    }

    /// The search ended: asks whether to replace what it found.
    pub(crate) fn ask_to_replace(&mut self) {
        let Some(replacing) = self.find.replacing.clone().filter(|replacing| replacing.asks && !self.find.results.matches.is_empty()) else {
            return;
        };
        let found = &self.find.results;

        if found.truncated {
            self.find.replacing = None;
            return self.set_status(format!("Nothing was replaced: there are more than {REPLACE_LIMIT} matches. Narrow the search"));
        }

        let mut form = Form::new(FormKind::ReplaceFiles, "Replace in Files?");
        let what = format!("{} in {}", count_of(found.matches.len(), "match", "es"), count_of(found.files, "file", "s"));
        let (from, to) = (crate::util::truncate(&replacing.query.text, 25), crate::util::truncate(&replacing.replacement, 25));
        form.set_fields(vec![Field::heading(&format!("Replace {what}"))]);
        // Not in the heading, which is drawn in capitals.
        form.note = format!("\"{from}\" becomes \"{to}\". Undo does not reach files that are not open.");
        form.buttons = vec![FormButton { key: "cancel", label: "Cancel", primary: false }, FormButton { key: "replace", label: "Replace All", primary: true }];
        self.show_form(form);
    }

    pub(crate) fn replace_form_event(&mut self, event: FormEvent) {
        let FormEvent::Button(button) = event else {
            return;
        };
        self.modals.form = None;

        if button != "replace" {
            self.find.replacing = None;
            return;
        }

        if let Err(error) = self.replace_found() {
            self.set_status(error);
        }
    }

    /// Replaces what the last search for a replacement found.
    pub fn replace_found(&mut self) -> Result<Replaced, String> {
        let replacing = self.find.replacing.take().ok_or("there is nothing to replace")?;

        if self.find.results.truncated {
            return Err(format!("nothing was replaced: there are more than {REPLACE_LIMIT} matches"));
        }

        let pattern = replacing.query.compile()?;
        let mut paths: Vec<String> = self.find.results.matches.iter().map(|usage| usage.location.path.clone()).collect();
        paths.dedup();
        let mut done = Replaced::default();

        for path in paths {
            match self.replace_in(&path, &pattern, (&replacing.query, &replacing.replacement)) {
                Ok(count) => {
                    done.matches += count;
                    done.files += usize::from(count > 0);
                }
                Err(error) => done.failed.push(format!("{path}: {error}")),
            }
        }

        self.report_replaced(&done);
        Ok(done)
    }

    fn report_replaced(&mut self, done: &Replaced) {
        let failed = done.failed.first().map(|first| format!("; {} not written ({first})", count_of(done.failed.len(), "file", "s"))).unwrap_or_default();
        let (matches, files) = (count_of(done.matches, "match", "es"), count_of(done.files, "file", "s"));
        self.set_status(format!("Replaced {matches} in {files}{failed}"));
        self.lsp_sync();
        self.vcs_refresh();
        self.request_redraw();
    }

    fn replace_in(&mut self, path: &str, pattern: &Regex, with: (&Query, &str)) -> Result<usize, String> {
        if let Some(index) = self.editors.find_path(path) {
            return self.replace_in_tab(index, pattern, with);
        }

        let (text, encoding) = self.read_file(path).map_err(|error| error.to_string())?;
        let edits = line_edits(&text, pattern, with);

        if !edits.is_empty() {
            let (bytes, _) = encoding.encode_or_utf8(&with_edits(&text, &edits));
            self.keep_version(path, crate::local_history::Reason::Replaced);
            self.services.fs.write(path, &bytes).map_err(|error| error.to_string())?;
        }

        Ok(edits.len())
    }

    fn replace_in_tab(&mut self, index: usize, pattern: &Regex, with: (&Query, &str)) -> Result<usize, String> {
        let rope = self.editors.document(index).ok_or("the tab is gone")?.rope();
        let edits: Vec<Edit> = line_edits(&rope.to_string(), pattern, with)
            .into_iter()
            .map(|(range, new)| Edit::new(rope.byte_to_char(range.start), rope.byte_to_char(range.end), new))
            .collect();
        let count = edits.len();

        if count > 0 {
            self.apply_edits_to_tab(index, edits).map_err(|error| error.to_string())?;
        }

        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::PopupMode;
    use crate::services::test_services;
    use aide_ui::{InputEvent, Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.txt", "cat a\ncat b\n").with_file("/w/b.txt", "a cat\r\nno\r\nCat ñ").with_file("/w/c.md", "cat\n");
        let mut ide = Ide::new(test_services(fs));
        ide.services.fs.write("/w/old.txt", b"\xF1 cat").unwrap();
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide
    }

    fn read(ide: &Ide, path: &str) -> String {
        ide.services.fs.read_to_string(path).unwrap()
    }

    fn press(ide: &mut Ide, key: Key, text: Option<&str>) {
        ide.dispatch_input(InputEvent::Key(KeyPress { key, modifiers: Modifiers::NONE, text: text.map(str::to_string) }));
    }

    #[test]
    fn the_prompt_searches_asks_and_replaces() {
        let mut ide = ide();
        ide.run_command("search.replace_in_path", serde_json::Value::Null).unwrap();
        assert_eq!(ide.popup.as_ref().map(|popup| popup.mode), Some(PopupMode::ReplaceInFiles));

        for text in ["cat", "cow", "txt"] {
            press(&mut ide, Key::Char('x'), Some(text));
            press(&mut ide, Key::Tab, None);
        }

        assert_eq!((ide.search.replacement.as_str(), ide.search.mask.as_str()), ("cow", "txt"));
        press(&mut ide, Key::Enter, None);
        ide.tick();
        assert_eq!(read(&ide, "/w/b.txt"), "a cat\r\nno\r\nCat ñ", "nothing changes before the answer");
        let form = ide.modals.form.as_ref().unwrap();
        assert_eq!(form.fields[0].label, "Replace 5 matches in 3 files");
        assert!(form.note.starts_with("\"cat\" becomes \"cow\"."), "{}", form.note);
        press(&mut ide, Key::Enter, None);
        assert_eq!(ide.status, "Replaced 5 matches in 3 files");
        assert_eq!((read(&ide, "/w/b.txt").as_str(), read(&ide, "/w/c.md").as_str()), ("a cow\r\nno\r\ncow ñ", "cat\n"));
        assert_eq!(ide.services.fs.read("/w/old.txt").unwrap(), b"\xF1 cow", "stored as it was");
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "cow a\ncow b\n");
        assert_eq!(read(&ide, "/w/a.txt"), "cat a\ncat b\n", "an open file is edited in its tab");
        ide.edit(aide_editor::EditorAction::Undo);
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "cat a\ncat b\n");
    }

    #[test]
    fn cancelling_leaves_the_files_alone() {
        let mut ide = ide();
        let search = FileSearch { query: Query::plain("cat"), ..FileSearch::default() };
        ide.search_to_replace(&search, ("cow", true)).unwrap();
        ide.tick();
        press(&mut ide, Key::Escape, None);
        assert!(ide.modals.form.is_none());
        assert_eq!(read(&ide, "/w/c.md"), "cat\n");
        assert!(ide.search_to_replace(&FileSearch::default(), ("x", true)).is_err(), "nothing to look for");
        ide.search_project(&search).unwrap();
        ide.tick();
        assert!(ide.modals.form.is_none() && ide.replace_found().is_err(), "a plain search asks nothing");
    }

    #[test]
    fn groups_are_put_in_line_by_line() {
        let query = Query { text: r"^(\w+)\s+(\w+)$".into(), regex: true, ..Query::default() };
        let text = "a b\r\nc\nd  e";
        let edits = line_edits(text, &query.compile().unwrap(), (&query, "$2 $1"));
        assert_eq!(with_edits(text, &edits), "b a\r\nc\ne d");
    }
}
