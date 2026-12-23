//! Where the caret was: going back and forward between places, the files
//! used last, and tabs that were closed.

use crate::ide::Ide;
use crate::popup::{PopupAction, PopupItem};
use crate::run::Location;
use aide_text::RopeExt;
use aide_workspace::{file_name_of, fuzzy_score, relative_to};

/// How many places, files and closed tabs are remembered.
const LIMIT: usize = 50;
/// A jump this close to the place before is no place of its own.
const NEAR_LINES: usize = 3;

#[derive(Default)]
pub struct History {
    /// The marked lines of the project.
    pub bookmarks: crate::bookmarks::Bookmarks,
    back: Vec<Location>,
    forward: Vec<Location>,
    /// Files, the one used last first.
    recent: Vec<String>,
    closed: Vec<Location>,
    /// Set while the history itself moves the caret.
    moving: bool,
}

fn push(places: &mut Vec<Location>, place: Location) {
    if places.last().is_some_and(|last| last.path == place.path && last.line.abs_diff(place.line) < NEAR_LINES) {
        places.pop();
    }

    places.push(place);

    if places.len() > LIMIT {
        places.remove(0);
    }
}

impl History {
    fn used(&mut self, path: &str) {
        if self.recent.first().is_some_and(|first| first == path) {
            return;
        }

        self.recent.retain(|recent| recent != path);
        self.recent.insert(0, path.to_string());
        self.recent.truncate(LIMIT);
    }

    /// Forgets the places: opening a project is no jump.
    pub(crate) fn clear_places(&mut self) {
        self.back.clear();
        self.forward.clear();
    }
}

impl Ide {
    /// Where the caret of the active file is.
    fn place(&self) -> Option<Location> {
        let index = self.editors.active?;
        self.place_in(index)
    }

    fn place_in(&self, index: usize) -> Option<Location> {
        let (document, tab) = (self.editors.document(index)?, self.editors.tabs.get(index)?);
        let point = document.rope().offset_to_point(tab.view.selections.primary().head);
        Some(Location { path: document.path.clone()?, line: point.line + 1, column: point.column + 1 })
    }

    /// Remembers where the caret is; called before it jumps elsewhere.
    pub(crate) fn leave_place(&mut self) {
        if let Some(place) = self.place().filter(|_| !self.history.moving) {
            push(&mut self.history.back, place);
            self.history.forward.clear();
        }
    }

    /// Keeps the list of recent files; the active one is its first.
    pub(crate) fn note_active_file(&mut self) {
        if let Some(path) = self.editors.active_document().and_then(|document| document.path.as_deref()) {
            self.history.used(path);
        }
    }

    /// Goes to the place before the last jump, or forward again. False
    /// when there is none.
    pub fn go_in_history(&mut self, forward: bool) -> bool {
        let here = self.place();
        let history = &mut self.history;
        let (from, to) = if forward { (&mut history.forward, &mut history.back) } else { (&mut history.back, &mut history.forward) };
        let same = |place: &Location| here.as_ref().is_some_and(|here| here.path == place.path && here.line == place.line);

        while let Some(place) = from.pop() {
            if same(&place) {
                continue;
            }

            to.extend(here.clone());
            self.history.moving = true;
            let opened = self.open_location(&place);
            self.history.moving = false;
            return opened.map_err(|error| self.set_status(error.to_string())).is_ok();
        }

        self.set_status(if forward { "There is no place to go forward to" } else { "There is no place to go back to" });
        false
    }

    /// Remembers a tab that is about to be closed.
    pub(crate) fn leave_tab(&mut self, index: usize) {
        if let Some(place) = self.place_in(index).filter(|_| !self.editors.shares_document(index)) {
            self.history.closed.retain(|closed| closed.path != place.path);
            push(&mut self.history.closed, place);
        }
    }

    /// Opens the tab closed last again, with the caret where it was.
    pub fn reopen_closed_tab(&mut self) -> Result<String, String> {
        while let Some(place) = self.history.closed.pop() {
            if self.editors.find_path(&place.path).is_none() && self.open_location(&place).is_ok() {
                return Ok(place.path);
            }
        }

        Err("no closed tab to open again".to_string())
    }

    /// The files used last, but for the one in view, that match `query`.
    pub(crate) fn recent_file_items(&self, query: &str) -> Vec<PopupItem> {
        let active = self.editors.active_document().and_then(|document| document.path.as_deref());
        let root = self.workspace.as_ref().map(|workspace| workspace.root.as_str()).unwrap_or_default();
        let shown = |path: &&String| Some(path.as_str()) != active && fuzzy_score(query, relative_to(path, root)).is_some();
        self.history
            .recent
            .iter()
            .filter(shown)
            .map(|path| PopupItem {
                label: file_name_of(path).to_string(),
                detail: relative_to(path, root).to_string(),
                action: PopupAction::OpenFile(path.clone()),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let long = "line\n".repeat(100);
        let fs = MemoryFs::new().with_file("/w/a.txt", &long).with_file("/w/b.txt", &long).with_file("/w/c.txt", "c\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide
    }

    fn at(ide: &Ide) -> (String, usize) {
        ide.place().map(|place| (place.path, place.line)).unwrap()
    }

    fn jump(ide: &mut Ide, path: &str, line: usize) {
        ide.open_location(&Location { path: path.into(), line, column: 1 }).unwrap();
    }

    #[test]
    fn goes_back_over_the_jumps_and_forward_again() {
        let mut ide = ide();
        jump(&mut ide, "/w/a.txt", 10);
        jump(&mut ide, "/w/a.txt", 60);
        jump(&mut ide, "/w/b.txt", 30);
        assert!(ide.go_in_history(false));
        assert_eq!(at(&ide), ("/w/a.txt".to_string(), 60));
        assert!(ide.go_in_history(false));
        assert_eq!(at(&ide), ("/w/a.txt".to_string(), 10));
        assert!(ide.go_in_history(true) && ide.go_in_history(true));
        assert_eq!(at(&ide), ("/w/b.txt".to_string(), 30));
        assert!(!ide.go_in_history(true));
        ide.go_in_history(false);
        jump(&mut ide, "/w/c.txt", 1);
        assert!(!ide.go_in_history(true), "a new jump ends the way forward");
    }

    #[test]
    fn lists_the_files_used_last_without_the_one_in_view() {
        let mut ide = ide();

        for path in ["/w/a.txt", "/w/b.txt", "/w/c.txt", "/w/a.txt"] {
            ide.open_file(path).unwrap();
            ide.tick();
        }

        let labels = |ide: &Ide, query: &str| ide.recent_file_items(query).into_iter().map(|item| item.label).collect::<Vec<_>>();
        assert_eq!(labels(&ide, ""), ["c.txt", "b.txt"]);
        assert_eq!(labels(&ide, "b"), ["b.txt"]);
    }

    #[test]
    fn a_closed_tab_comes_back_where_it_was() {
        let mut ide = ide();
        jump(&mut ide, "/w/a.txt", 42);
        jump(&mut ide, "/w/b.txt", 7);
        ide.close_tab(0);
        ide.close_tab(0);
        assert_eq!(ide.reopen_closed_tab().as_deref(), Ok("/w/b.txt"));
        assert_eq!(ide.reopen_closed_tab().as_deref(), Ok("/w/a.txt"));
        assert_eq!(at(&ide), ("/w/a.txt".to_string(), 42));
        assert!(ide.reopen_closed_tab().is_err());
    }
}
