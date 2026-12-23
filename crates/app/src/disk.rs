//! Files written outside AIDE while they are open in a tab: they are
//! noticed, and the tab asks whether to read the file again or keep the
//! text it has.

use crate::ide::Ide;
use crate::local_history::Reason;
use crate::tabs::DocId;
use aide_text::Edit;
use std::collections::{BTreeMap, BTreeSet};

/// How often the files of the open tabs are looked at.
const CHECK_EVERY_MS: u64 = 2000;
/// Height of the bar that asks what to do.
pub(crate) const BAR_HEIGHT: f32 = 32.0;

/// When a file was last written and how long it is.
type Stamp = (u64, u64);

/// What is known about the files of the open documents.
#[derive(Debug, Default)]
pub struct DiskWatch {
    /// The file of each document as it was when last looked at.
    stamps: BTreeMap<DocId, Stamp>,
    /// Documents whose file now holds another text than the tab.
    changed: BTreeSet<DocId>,
    checked_ms: u64,
}

impl DiskWatch {
    pub fn is_changed(&self, doc: DocId) -> bool {
        self.changed.contains(&doc)
    }
}

impl Ide {
    fn disk_stamp(&self, path: &str) -> Option<Stamp> {
        self.services.fs.stat(path).ok().map(|stat| (stat.modified_ms, stat.len))
    }

    /// Remembers the file of a tab as it is now, when it was just read.
    pub(crate) fn stamp_tab(&mut self, index: usize) {
        let Some(doc) = self.editors.tabs.get(index).map(|tab| tab.doc) else {
            return;
        };
        let stamp = self.editors.document(index).and_then(|document| document.path.clone()).and_then(|path| self.disk_stamp(&path));
        let watch = &mut self.editors.disk;
        watch.changed.remove(&doc);

        if let Some(stamp) = stamp {
            watch.stamps.insert(doc, stamp);
        }
    }

    /// Whether the file of a tab holds the text of the tab.
    fn tab_matches_disk(&self, index: usize) -> Option<bool> {
        let document = self.editors.document(index)?;
        let disk = self.services.fs.read_to_string(document.path.as_ref()?).ok()?;
        let buffer = document.buffer();
        Some(disk == buffer.text_for_save() || disk == buffer.text())
    }

    /// Looks at the file of one tab; true when its state changed.
    fn check_tab(&mut self, index: usize) -> bool {
        let doc = self.editors.tabs[index].doc;
        let path = self.editors.document(index).and_then(|document| document.path.clone());
        let Some(stamp) = path.and_then(|path| self.disk_stamp(&path)) else {
            return false;
        };

        if self.editors.disk.stamps.insert(doc, stamp).is_none_or(|known| known == stamp) {
            return false;
        }

        if self.picture_doc(index).is_some() {
            self.editors.pictures.forget(doc);
            return true;
        }

        let Some(same) = self.tab_matches_disk(index) else {
            return false;
        };

        if !same {
            self.keep_tab(index, Reason::Outside);
        }

        let watch = &mut self.editors.disk;

        match same {
            true => watch.changed.remove(&doc),
            false => watch.changed.insert(doc),
        }
    }

    /// Looks at the files of all tabs now.
    pub fn check_disk(&mut self) {
        let open: BTreeSet<DocId> = self.editors.tabs.iter().map(|tab| tab.doc).collect();
        let watch = &mut self.editors.disk;
        watch.stamps.retain(|doc, _| open.contains(doc));
        watch.changed.retain(|doc| open.contains(doc));
        watch.checked_ms = self.services.clock.now_ms();
        let mut changed = false;

        for index in 0..self.editors.tabs.len() {
            changed |= self.check_tab(index);
        }

        if changed {
            self.request_redraw();
        }
    }

    /// Looks at the files every now and then.
    pub(crate) fn watch_disk(&mut self) {
        if self.services.clock.now_ms().saturating_sub(self.editors.disk.checked_ms) >= CHECK_EVERY_MS {
            self.check_disk();
        }
    }

    /// The active tab, when its file was changed outside AIDE.
    pub fn changed_on_disk(&self) -> Option<usize> {
        let index = self.editors.active?;
        self.editors.disk.is_changed(self.editors.tabs.get(index)?.doc).then_some(index)
    }

    /// What the bar over the editor says.
    pub(crate) fn disk_notice(&self) -> Option<String> {
        let document = self.editors.document(self.changed_on_disk()?)?;
        let name = document.path.as_deref().map(aide_workspace::file_name_of).unwrap_or_default();
        let unsaved = if document.buffer().is_dirty() { " You have unsaved changes in it." } else { "" };
        Some(format!("{name} was changed outside AIDE.{unsaved}"))
    }

    /// Gives a tab the text its file has on disk, as one undoable edit;
    /// false when the file could not be read.
    pub(crate) fn reload_tab(&mut self, index: usize) -> bool {
        let Some(document) = self.editors.document(index) else {
            return false;
        };
        let disk = document.path.as_ref().and_then(|path| self.read_file(path).ok());
        let (current, end) = (document.buffer().text(), document.rope().len_chars());
        let Some((disk, encoding)) = disk else {
            return false;
        };

        if disk != current {
            self.keep_tab(index, Reason::Outside);
        }

        if disk != current && self.apply_edits_to_tab(index, vec![Edit::new(0, end, &disk)]).is_err() {
            return false;
        }

        if let Some((document, _)) = self.editors.pair_mut(index) {
            document.encoding = encoding;
            document.mark_saved();
        }

        self.stamp_tab(index);
        true
    }

    /// Answers the bar: the tab takes the text of the file.
    pub fn reload_changed_file(&mut self) -> Result<(), String> {
        let index = self.changed_on_disk().ok_or("the file of this tab was not changed outside AIDE")?;

        if !self.reload_tab(index) {
            return Err("the file could not be read".to_string());
        }

        self.set_status("Reloaded from disk");
        self.request_redraw();
        Ok(())
    }

    /// Answers the bar: the tab keeps its text, which now counts as
    /// unsaved, so that saving writes it over the file.
    pub fn keep_changed_file(&mut self) -> Result<(), String> {
        let index = self.changed_on_disk().ok_or("the file of this tab was not changed outside AIDE")?;
        self.stamp_tab(index);

        if let Some((document, _)) = self.editors.pair_mut(index) {
            document.mark_unsaved();
        }

        self.set_status("Kept your version; saving writes it over the file");
        self.request_redraw();
        Ok(())
    }

    /// Reads the project folder again: the tree keeps its open folders
    /// and its selection, and open files are checked against the disk.
    pub fn reload_workspace(&mut self) -> Result<(), String> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("no folder is open")?;
        let entries = self.services.scanner.scan(&root);
        let index = aide_workspace::FileIndex::new(&root, &entries);
        self.tree.keep_existing(|path| path == root || index.contains(path));
        self.set_status(format!("Reloaded {root} ({} files)", index.files().count()));

        if let Some(workspace) = self.workspace.as_mut() {
            workspace.index = index;
        }

        self.discover_run_configs();
        self.vcs_refresh();
        self.check_disk();
        self.request_redraw();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.rs", "fn a() {}\n").with_file("/w/src/b.rs", "fn b() {}\n").with_file("/w/doc/c.md", "c\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide
    }

    fn text(ide: &Ide) -> String {
        ide.editors.active_document().unwrap().buffer().text()
    }

    #[test]
    fn a_file_written_outside_is_noticed_and_reloaded_when_asked() {
        let mut ide = ide();
        ide.check_disk();
        assert_eq!(ide.changed_on_disk(), None);
        ide.services.fs.write("/w/a.rs", b"fn z() {}\n").unwrap();
        ide.check_disk();
        assert_eq!((ide.changed_on_disk(), ide.disk_notice().as_deref()), (Some(0), Some("a.rs was changed outside AIDE.")));
        assert_eq!(text(&ide), "fn a() {}\n", "nothing is replaced before the answer");
        ide.reload_changed_file().unwrap();
        assert_eq!((text(&ide).as_str(), ide.changed_on_disk()), ("fn z() {}\n", None));
        assert!(!ide.editors.active_document().unwrap().buffer().is_dirty());
        assert!(ide.reload_changed_file().is_err());
    }

    #[test]
    fn keeping_your_version_leaves_the_text_and_marks_it_unsaved() {
        let mut ide = ide();
        ide.edit(aide_editor::EditorAction::Insert("// mine\n".into()));
        ide.services.fs.write("/w/a.rs", b"fn z() {}\n").unwrap();
        ide.check_disk();
        assert_eq!(ide.disk_notice().as_deref(), Some("a.rs was changed outside AIDE. You have unsaved changes in it."));
        ide.keep_changed_file().unwrap();
        assert_eq!((text(&ide).as_str(), ide.changed_on_disk()), ("// mine\nfn a() {}\n", None));
        ide.check_disk();
        assert_eq!(ide.changed_on_disk(), None, "the same change is not asked about twice");
        ide.save_tab(0).unwrap();
        assert_eq!(ide.services.fs.read_to_string("/w/a.rs").unwrap(), "// mine\nfn a() {}\n");
        ide.check_disk();
        assert_eq!(ide.changed_on_disk(), None, "AIDE's own save is not a change from outside");
    }

    #[test]
    fn a_tab_that_was_not_edited_can_keep_its_text_too() {
        let mut ide = ide();
        ide.services.fs.write("/w/a.rs", b"other\n").unwrap();
        ide.check_disk();
        ide.keep_changed_file().unwrap();
        assert!(ide.editors.active_document().unwrap().buffer().is_dirty(), "it differs from the file now");
        ide.open_file("/w/src/b.rs").unwrap();
        ide.services.fs.write("/w/src/b.rs", b"fn b() {}\n").unwrap();
        ide.check_disk();
        assert_eq!(ide.changed_on_disk(), None, "written again with the same text");
    }

    #[test]
    fn reloading_the_folder_keeps_the_tree_open() {
        let mut ide = ide();
        ide.tree.expand("/w/src");
        ide.tree.expand("/w/doc");
        ide.tree.selected = Some("/w/src/b.rs".into());
        ide.services.fs.write("/w/src/new.rs", b"").unwrap();
        ide.services.fs.remove("/w/doc/c.md").unwrap();
        ide.services.fs.write("/w/a.rs", b"fn z() {}\n").unwrap();
        ide.reload_workspace().unwrap();
        let index = &ide.workspace.as_ref().unwrap().index;
        let names: Vec<String> = ide.tree.rows(index).iter().map(|row| row.name.clone()).collect();
        assert!(names.contains(&"new.rs".to_string()) && names.contains(&"b.rs".to_string()), "{names:?}");
        assert!(ide.tree.is_expanded("/w/src") && !ide.tree.is_expanded("/w/doc"), "a folder that is gone is forgotten");
        assert_eq!(ide.tree.selected.as_deref(), Some("/w/src/b.rs"));
        assert_eq!((ide.editors.tabs.len(), ide.changed_on_disk()), (1, Some(0)), "tabs stay, and the changed file is noticed");
    }
}
