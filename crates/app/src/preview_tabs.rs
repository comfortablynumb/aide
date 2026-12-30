//! Preview tabs: a click in the Project tree shows a file in a tab that
//! the next click uses again, so looking around leaves no row of tabs.
//! Only when the settings ask for it: otherwise every file gets its tab.
//! It becomes a tab like any other when it is edited, pinned or opened with a double click.

use crate::error::IdeError;
use crate::ide::Ide;
use crate::tabs::Editors;

impl Editors {
    fn preview_tab(&self) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.preview)
    }

    pub(crate) fn keep_tab(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.preview = false;
        }
    }

    /// A preview that was edited stays.
    pub(crate) fn keep_edited(&mut self) {
        let Some(index) = self.preview_tab() else {
            return;
        };

        if self.document(index).is_none_or(|document| document.buffer().is_dirty()) || self.shares_document(index) {
            self.keep_tab(index);
        }
    }
}

impl Ide {
    /// Shows a file in the preview tab. A file that has a tab is shown
    /// there.
    pub fn preview_file(&mut self, path: &str) -> Result<usize, IdeError> {
        self.editors.keep_edited();
        let old = self.editors.preview_tab();
        let previews = self.settings.resolve(path, None).preview_tabs;

        if let Some(open) = self.editors.find_path(&aide_workspace::normalize_path(path)) {
            let index = self.open_file(path)?;
            self.editors.tabs[index].preview = old == Some(open);
            return Ok(index);
        }

        let index = self.open_file(path)?;

        if !previews {
            return Ok(index);
        }

        self.editors.tabs[index].preview = true;
        let beside = |tab: usize| self.editors.split.is_some_and(|split| split.other == tab);
        let Some(old) = old.filter(|old| !beside(*old)) else {
            if let Some(old) = old {
                self.editors.keep_tab(old);
            }

            return Ok(index);
        };
        // The new one takes its place.
        self.close_tab(old);
        Ok(self.editors.move_tab(index - 1, old))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = ["a", "b", "c", "d"].iter().fold(MemoryFs::new(), |fs, name| fs.with_file(&format!("/w/{name}.rs"), "x\n"));
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.settings.user.editor.preview_tabs = Some(true);
        ide
    }

    fn tabs(ide: &Ide) -> Vec<(String, bool)> {
        (0..ide.editors.tabs.len()).map(|index| (ide.editors.title(index), ide.editors.tabs[index].preview)).collect()
    }

    fn row(all: &[(&str, bool)]) -> Vec<(String, bool)> {
        all.iter().map(|(name, preview)| (format!("{name}.rs"), *preview)).collect()
    }

    #[test]
    fn looking_around_uses_one_tab() {
        let mut ide = ide();
        ide.preview_file("/w/a.rs").unwrap();
        ide.open_file("/w/d.rs").unwrap();
        assert_eq!(ide.preview_file("/w/b.rs").unwrap(), 0);
        assert_eq!((tabs(&ide), ide.editors.active), (row(&[("b", true), ("d", false)]), Some(0)));
        ide.preview_file("/w/d.rs").unwrap();
        assert_eq!((tabs(&ide), ide.editors.active), (row(&[("b", true), ("d", false)]), Some(1)));
        ide.preview_file("/w/b.rs").unwrap();
        assert_eq!(tabs(&ide)[0], ("b.rs".to_string(), true), "the same click again changes nothing");
    }

    #[test]
    fn it_stays_once_it_is_edited_opened_or_pinned() {
        let mut ide = ide();
        ide.preview_file("/w/a.rs").unwrap();
        ide.edit(EditorAction::Insert("y".into()));
        ide.preview_file("/w/b.rs").unwrap();
        assert_eq!(tabs(&ide), row(&[("a", false), ("b", true)]));
        ide.open_file("/w/b.rs").unwrap();
        ide.preview_file("/w/c.rs").unwrap();
        ide.toggle_pin(2);
        ide.preview_file("/w/d.rs").unwrap();
        assert_eq!(tabs(&ide), row(&[("c", false), ("a", false), ("b", false), ("d", true)]));
    }

    #[test]
    fn every_file_gets_its_own_tab_unless_previews_are_turned_on() {
        let mut ide = ide();
        ide.settings.user.editor.preview_tabs = None;
        ide.preview_file("/w/a.rs").unwrap();
        ide.preview_file("/w/b.rs").unwrap();
        assert_eq!(tabs(&ide), row(&[("a", false), ("b", false)]));
        assert_eq!(ide.preview_file("/w/a.rs").unwrap(), 0);
        assert_eq!((tabs(&ide).len(), ide.editors.active), (2, Some(0)), "a file that has a tab is shown there");
    }
}
