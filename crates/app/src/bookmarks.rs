//! Bookmarks: lines marked to come back to. They move with the text and
//! are kept with the project's session.

use crate::debug::shift_line;
use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem};
use crate::run::Location;
use aide_text::{Change, RopeExt};
use aide_workspace::relative_to;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The marked lines of each file, counted from 1 and in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmarks(BTreeMap<String, Vec<usize>>);

impl Bookmarks {
    pub fn is_marked(&self, path: &str, line: usize) -> bool {
        self.0.get(path).is_some_and(|lines| lines.contains(&line))
    }

    /// Marks a line, or takes its mark away; returns whether it has one.
    pub fn toggle(&mut self, path: &str, line: usize) -> bool {
        let lines = self.0.entry(path.to_string()).or_default();

        match lines.binary_search(&line) {
            Ok(index) => drop(lines.remove(index)),
            Err(index) => lines.insert(index, line),
        }

        let marked = lines.contains(&line);
        self.0.retain(|_, lines| !lines.is_empty());
        marked
    }

    /// Every bookmark, by file and line.
    pub fn all(&self) -> Vec<(&str, usize)> {
        self.0.iter().flat_map(|(path, lines)| lines.iter().map(move |line| (path.as_str(), *line))).collect()
    }

    fn follow(&mut self, path: &str, changes: &[Change]) {
        if let Some(lines) = self.0.get_mut(path) {
            lines.iter_mut().for_each(|line| *line = changes.iter().fold(*line, shift_line));
            lines.dedup();
        }
    }

    /// The same bookmarks with their paths changed; those of files for
    /// which there is no other path are left out.
    pub fn renamed(&self, path: impl Fn(&str) -> Option<String>) -> Self {
        Self(self.0.iter().filter_map(|(file, lines)| Some((path(file)?, lines.clone()))).collect())
    }
}

impl Ide {
    pub(crate) fn bookmarks_follow(&mut self, path: &str, changes: &[Change]) {
        self.history.bookmarks.follow(path, changes);
    }

    /// The file of the active tab and the line of its caret, from 1.
    fn caret_place(&self) -> Option<(String, usize)> {
        let path = self.editors.active_document()?.path.clone()?;
        Some((path, self.caret_line() + 1))
    }

    /// Marks the line of the caret, or takes its mark away.
    pub fn toggle_bookmark(&mut self) -> Result<bool, String> {
        let (path, line) = self.caret_place().ok_or("no saved file is open")?;
        let marked = self.history.bookmarks.toggle(&path, line);
        self.set_status(format!("Bookmark {} line {line}", if marked { "set on" } else { "removed from" }));
        self.request_redraw();
        Ok(marked)
    }

    /// Goes to the bookmark after or before the caret, through all files.
    pub fn go_to_bookmark(&mut self, forward: bool) -> Result<(), String> {
        let here = self.caret_place().unwrap_or_default();
        let here = (here.0.as_str(), here.1);
        let all = self.history.bookmarks.all();
        let next = match forward {
            true => all.iter().find(|mark| **mark > here).or(all.first()),
            false => all.iter().rev().find(|mark| **mark < here).or(all.last()),
        };
        let (path, line) = next.map(|(path, line)| (path.to_string(), *line)).ok_or("there are no bookmarks")?;
        self.open_location(&Location { path, line, column: 1 }).map_err(|error| error.to_string())
    }

    /// The rows of the list of bookmarks; those of open files show their
    /// line.
    pub(crate) fn bookmark_items(&self, query: &str) -> Vec<PopupItem> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or("");
        let wanted = query.to_lowercase();
        let text = |path: &str, line: usize| {
            let rope = self.editors.find_path(path).and_then(|index| self.editors.document(index))?.rope();
            (line <= rope.line_count()).then(|| crate::util::truncate(rope.line_text(line - 1).trim(), 60))
        };
        let item = |(path, line): (&str, usize)| PopupItem {
            label: format!("{}:{line}", relative_to(path, root)),
            detail: text(path, line).unwrap_or_default(),
            action: PopupAction::Jump(Location { path: path.to_string(), line, column: 1 }),
        };
        let matches = |item: &PopupItem| item.label.to_lowercase().contains(&wanted) || item.detail.to_lowercase().contains(&wanted);
        self.history.bookmarks.all().into_iter().map(item).filter(matches).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.txt", "one\ntwo\nthree\n").with_file("/w/b.txt", "b\nbb\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide
    }

    #[test]
    fn bookmarks_follow_the_text_and_are_visited_in_turn() {
        let mut ide = ide();
        ide.go_to_line("2").unwrap();
        assert_eq!(ide.toggle_bookmark(), Ok(true));
        ide.open_file("/w/b.txt").unwrap();
        ide.toggle_bookmark().unwrap();
        ide.open_file("/w/a.txt").unwrap();
        ide.edit(EditorAction::SetCursor { offset: 0, extend: false });
        ide.edit(EditorAction::Insert("zero\n".into()));
        ide.lsp_sync();
        assert_eq!(ide.history.bookmarks.all(), [("/w/a.txt", 3), ("/w/b.txt", 1)]);
        let items: Vec<(String, String)> = ide.bookmark_items("").into_iter().map(|item| (item.label, item.detail)).collect();
        assert_eq!(items, [("a.txt:3".into(), "two".into()), ("b.txt:1".into(), "b".into())]);
        assert_eq!(ide.bookmark_items("TWO").len(), 1);

        ide.go_to_bookmark(true).unwrap();
        assert_eq!(ide.caret_place(), Some(("/w/a.txt".into(), 3)));
        ide.go_to_bookmark(true).unwrap();
        assert_eq!(ide.caret_place(), Some(("/w/b.txt".into(), 1)));
        ide.go_to_bookmark(true).unwrap();
        assert_eq!(ide.caret_place(), Some(("/w/a.txt".into(), 3)), "after the last comes the first");
        assert_eq!(ide.toggle_bookmark(), Ok(false));
        ide.go_to_bookmark(false).unwrap();
        ide.toggle_bookmark().unwrap();
        assert!(ide.go_to_bookmark(true).is_err());
    }

    #[test]
    fn bookmarks_come_back_with_the_project() {
        let mut ide = ide();
        ide.toggle_bookmark().unwrap();
        ide.save_session();
        assert!(ide.services.fs.read_to_string("/w/.aide/session.json").unwrap().contains("\"a.txt\""), "kept relative to the project");
        ide.history.bookmarks = Bookmarks::default();
        ide.load_session();
        assert!(ide.history.bookmarks.is_marked("/w/a.txt", 1));
    }
}
