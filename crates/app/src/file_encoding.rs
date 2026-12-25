//! How the active file is stored: shown in the status bar, changed from
//! a menu, kept when saving. Also saving by itself.

use crate::ide::Ide;
use crate::menu::{ContextMenu, MenuAction, MenuItem};
use crate::IdeError;
use aide_ui::Point;
use aide_workspace::Encoding;

impl Ide {
    /// The text of a file and how it is stored.
    pub(crate) fn read_file(&self, path: &str) -> Result<(String, Encoding), IdeError> {
        Ok(aide_workspace::decode(self.services.fs.read(path)?))
    }

    /// Writes a tab to `path` the way its file is stored. Returns a note
    /// when that had to change because of a character without a place.
    pub(crate) fn write_tab(&mut self, index: usize, path: &str) -> Result<Option<String>, IdeError> {
        let document = self.editors.document(index).ok_or(IdeError::NoActiveEditor)?;

        if document.is_picture() {
            return Err(IdeError::other("an image is only shown here, there is nothing to save"));
        }

        let before = document.encoding;
        let (bytes, encoding) = document.bytes_for_save();
        self.services.fs.write(path, &bytes)?;

        if let Some((document, _)) = self.editors.pair_mut(index) {
            document.encoding = encoding;
        }

        Ok((before != encoding).then(|| format!(" as {}, because {} lacks one of its characters", encoding.name(), before.name())))
    }

    /// Stores the active file in another way from the next saving on.
    pub fn set_encoding(&mut self, encoding: Encoding) -> Result<(), String> {
        let index = self.editors.active.ok_or("no file is open")?;
        let (document, _) = self.editors.pair_mut(index).ok_or("no file is open")?;

        if document.is_picture() {
            return Err("an image has no text encoding".to_string());
        }

        if document.encoding == encoding {
            return Ok(());
        }

        if encoding.encode(&document.rope().to_string()).is_none() {
            return Err(format!("{} lacks a character of this file", encoding.name()));
        }

        document.encoding = encoding;
        document.mark_unsaved();
        self.set_status(format!("Saving writes the file as {}", encoding.name()));
        self.request_redraw();
        Ok(())
    }

    /// Opens the list of encodings above the status bar.
    pub(crate) fn open_encoding_menu(&mut self) {
        let Some(current) = self.editors.active_document().map(|document| document.encoding) else {
            return;
        };
        let item = |encoding: Encoding| MenuItem {
            label: encoding.name().to_string(),
            action: MenuAction::Encoding(encoding),
            separated: false,
            checked: encoding == current,
        };
        self.open_status_menu(Encoding::ALL.into_iter().map(item).collect(), 380.0);
    }

    /// Opens a menu above the status bar, `from_right` of the window.
    pub(crate) fn open_status_menu(&mut self, items: Vec<MenuItem>, from_right: f32) {
        let origin = Point::new((self.size.x - from_right).max(0.0), (self.size.y - 30.0 - items.len() as f32 * 26.0).max(0.0));
        self.menu = Some(ContextMenu { origin, items, selected: None });
        self.request_redraw();
    }

    /// The window lost the keyboard: saves what is unsaved where the
    /// settings say so. Files changed on disk are left for the question
    /// about them, files without a name for Save As.
    pub(crate) fn auto_save(&mut self) {
        let wanted = |ide: &Ide, index: usize| ide.editors.document(index).is_some_and(|document| document.settings.auto_save && document.path.is_some());

        if !self.unsaved_tabs().into_iter().any(|index| wanted(self, index)) {
            return;
        }

        self.check_disk();

        for index in self.unsaved_tabs() {
            if !wanted(self, index) || self.editors.disk.is_changed(self.editors.tabs[index].doc) {
                continue;
            }

            if let Err(error) = self.save_tab(index) {
                self.set_status(format!("Not saved: {error}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::EditorAction;
    use aide_ui::InputEvent;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.txt", "")));
        ide.services.fs.write("/w/old.txt", b"a\xF1o\r\n").unwrap();
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/old.txt").unwrap();
        ide
    }

    fn type_text(ide: &mut Ide, text: &str) {
        ide.edit(EditorAction::Insert(text.into()));
    }

    #[test]
    fn a_file_is_saved_the_way_it_was_stored() {
        let mut ide = ide();
        type_text(&mut ide, "un ");
        ide.save_tab(0).unwrap();
        assert_eq!(ide.services.fs.read("/w/old.txt").unwrap(), b"un a\xF1o\r\n");
        ide.check_disk();
        assert_eq!(ide.changed_on_disk(), None);

        type_text(&mut ide, "\u{2192}");
        ide.save_tab(0).unwrap();
        assert_eq!(ide.services.fs.read("/w/old.txt").unwrap(), "un \u{2192}año\r\n".as_bytes());
        assert!(ide.status.ends_with("as UTF-8, because Windows-1252 lacks one of its characters"), "{}", ide.status);
    }

    #[test]
    fn another_encoding_can_be_chosen() {
        let mut ide = ide();
        ide.open_encoding_menu();
        let row = ide.menu.as_ref().unwrap().items.iter().position(|item| item.label == "UTF-16 LE").unwrap();
        ide.click_menu(Some(crate::target::Target::MenuRow(row)));
        ide.save_tab(0).unwrap();
        assert_eq!(ide.services.fs.read("/w/old.txt").unwrap(), b"\xFF\xFEa\0\xF1\0o\0\r\0\n\0");
        type_text(&mut ide, "\u{2192}");
        assert!(ide.set_encoding(Encoding::Windows1252).is_err());
        ide.services.fs.write("/w/old.txt", b"plain").unwrap();
        ide.check_disk();
        ide.reload_changed_file().unwrap();
        assert_eq!(ide.editors.active_document().unwrap().encoding, Encoding::Utf8, "a reload takes the one of the file");
    }

    #[test]
    fn leaving_the_window_saves_when_asked_to() {
        let mut ide = ide();
        type_text(&mut ide, "x");
        ide.dispatch_input(InputEvent::Focus(false));
        assert_eq!(ide.unsaved_tabs().len(), 1, "off unless chosen");
        ide.change_pref(crate::prefs::Pref::AutoSave, true).unwrap();
        ide.dispatch_input(InputEvent::Focus(false));
        assert!(ide.unsaved_tabs().is_empty());
        assert_eq!(ide.services.fs.read("/w/old.txt").unwrap(), b"xa\xF1o\r\n");

        type_text(&mut ide, "y");
        ide.services.fs.write("/w/old.txt", b"written by another program").unwrap();
        ide.dispatch_input(InputEvent::Focus(false));
        assert_eq!(ide.services.fs.read("/w/old.txt").unwrap(), b"written by another program", "never over somebody else's changes");
    }
}
