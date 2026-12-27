//! Closing several editor tabs at once. Tabs with unsaved changes are
//! never closed this way, and pinned ones neither.

use crate::ide::Ide;
use crate::util::count_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseTabs {
    Others,
    All,
    Left,
    Right,
    Unmodified,
}

impl CloseTabs {
    fn includes(self, index: usize, active: usize) -> bool {
        match self {
            CloseTabs::Others => index != active,
            CloseTabs::All | CloseTabs::Unmodified => true,
            CloseTabs::Left => index < active,
            CloseTabs::Right => index > active,
        }
    }
}

impl Ide {
    fn is_modified(&self, index: usize) -> bool {
        self.editors.document(index).is_some_and(|document| document.buffer().is_dirty())
    }

    /// Closes the tabs `which` names, relative to the active tab, and
    /// says how many were closed and how many modified ones were kept.
    pub fn close_tabs(&mut self, which: CloseTabs) -> Result<String, String> {
        let active = self.editors.active.ok_or("no file is open")?;
        let named: Vec<usize> = (0..self.editors.tabs.len()).rev().filter(|index| which.includes(*index, active)).collect();
        let (pinned, wanted): (Vec<usize>, Vec<usize>) = named.into_iter().partition(|index| self.editors.tabs[*index].pinned);
        let closing: Vec<usize> = wanted.iter().copied().filter(|index| !self.is_modified(*index)).collect();

        for index in &closing {
            self.close_tab(*index);
        }

        if !closing.contains(&active) {
            self.editors.activate(active - closing.iter().filter(|index| **index < active).count());
        }

        let kept = wanted.len() - closing.len();
        let mut message = format!("Closed {}", count_of(closing.len(), "tab", "s"));

        if kept > 0 && which != CloseTabs::Unmodified {
            message.push_str(&format!("; kept {} with unsaved changes", count_of(kept, "tab", "s")));
        }

        if !pinned.is_empty() {
            message.push_str(&format!("; kept {}", count_of(pinned.len(), "pinned tab", "s")));
        }

        Ok(message)
    }

    /// Path of the active file, put on the clipboard.
    /// Shows the active file in the system's file manager.
    pub fn show_active_in_folder(&self) -> Result<(), String> {
        let path = self.editors.active_document().and_then(|document| document.path.as_deref()).ok_or("the tab has no file")?;
        self.services.system.show_in_folder(path)
    }

    pub fn copy_active_path(&mut self) -> Result<String, String> {
        let path = self.editors.active_document().and_then(|document| document.path.clone()).ok_or("the tab has no file")?;
        self.services.clipboard.set(&path);
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = ["a", "b", "c", "d"].iter().fold(MemoryFs::new(), |fs, name| fs.with_file(&format!("/w/{name}.rs"), "x"));
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();

        for name in ["a", "b", "c", "d"] {
            ide.open_file(&format!("/w/{name}.rs")).unwrap();
        }

        ide
    }

    fn titles(ide: &Ide) -> Vec<String> {
        (0..ide.editors.tabs.len()).map(|index| ide.editors.title(index)).collect()
    }

    #[test]
    fn closes_relative_to_the_active_tab() {
        let mut ide = ide();
        ide.editors.activate(1);
        assert_eq!(ide.close_tabs(CloseTabs::Right).unwrap(), "Closed 2 tabs");
        assert_eq!((titles(&ide), ide.editors.active), (vec!["a.rs".to_string(), "b.rs".to_string()], Some(1)));
        assert_eq!(ide.close_tabs(CloseTabs::Left).unwrap(), "Closed 1 tab");
        assert_eq!((titles(&ide), ide.editors.active), (vec!["b.rs".to_string()], Some(0)));
        assert_eq!(ide.copy_active_path().unwrap(), "/w/b.rs");
        ide.close_tabs(CloseTabs::All).unwrap();
        assert!(ide.editors.tabs.is_empty() && ide.close_tabs(CloseTabs::All).is_err() && ide.copy_active_path().is_err());
    }

    #[test]
    fn modified_tabs_stay_open() {
        let mut ide = ide();
        ide.editors.activate(0);
        ide.edit(EditorAction::Insert("y".into()));
        ide.editors.activate(2);
        assert_eq!(ide.close_tabs(CloseTabs::Others).unwrap(), "Closed 2 tabs; kept 1 tab with unsaved changes");
        assert_eq!((titles(&ide), ide.editors.active), (vec!["a.rs".to_string(), "c.rs".to_string()], Some(1)));
        assert_eq!(ide.close_tabs(CloseTabs::Unmodified).unwrap(), "Closed 1 tab");
        assert_eq!(ide.close_tabs(CloseTabs::All).unwrap(), "Closed 0 tabs; kept 1 tab with unsaved changes");
        assert_eq!(titles(&ide), ["a.rs"]);
    }
}
