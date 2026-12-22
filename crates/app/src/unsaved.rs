//! Work that is not saved yet: the question asked before a tab or the
//! window closes over it, files without a name, and Save As.

use crate::form::{Field, Form, FormButton, FormEvent, FormKind};
use crate::ide::Ide;
use crate::services::Pick;
use aide_editor::{Document, DocumentConfig};
use aide_text::SelectionSet;
use aide_workspace::normalize_path;

/// How many files the question lists by name.
const LISTED: usize = 8;

/// What is about to close, once its changes are saved or given up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// The document of a tab.
    Tab(crate::tabs::DocId),
    Window,
}

impl Ide {
    /// Tells the system whether quitting would lose work, and asks what
    /// to do once it was kept from ending the program.
    pub(crate) fn watch_quit(&mut self) {
        self.services.system.set_unsaved(self.modals.detached && !self.unsaved_tabs().is_empty());

        if self.services.system.quit_asked() {
            self.request_exit();
        }
    }

    fn is_unsaved(&self, index: usize) -> bool {
        self.editors.document(index).is_some_and(|document| document.buffer().is_dirty())
    }

    /// One tab of every document with unsaved changes.
    pub(crate) fn unsaved_tabs(&self) -> Vec<usize> {
        self.editors.document_tabs().into_iter().filter(|index| self.is_unsaved(*index)).collect()
    }

    /// Closes a tab, asking first when that would lose changes.
    pub fn ask_close_tab(&mut self, index: usize) {
        match self.is_unsaved(index) && !self.editors.shares_document(index) {
            true => self.ask_to_save(Leaving::Tab(self.editors.tabs[index].doc)),
            false => self.close_tab(index),
        }
    }

    /// Ends the program. With a window on screen it asks first when that
    /// would lose changes; without one there is nobody to ask.
    pub fn request_exit(&mut self) {
        match self.modals.detached && !self.unsaved_tabs().is_empty() {
            true => self.ask_to_save(Leaving::Window),
            false => self.exit_now(),
        }
    }

    fn ask_to_save(&mut self, leaving: Leaving) {
        let tabs = match leaving {
            Leaving::Window => self.unsaved_tabs(),
            Leaving::Tab(doc) => self.editors.tabs.iter().position(|tab| tab.doc == doc).into_iter().collect(),
        };
        let mut fields: Vec<Field> = tabs.iter().take(LISTED).map(|index| Field::heading(&self.editors.title(*index))).collect();

        if tabs.len() > LISTED {
            fields.push(Field::heading(&format!("and {} more", tabs.len() - LISTED)));
        }

        let mut form = Form::new(FormKind::Unsaved, "Save Changes?");
        form.set_fields(fields);
        form.note = "Changes that are not saved are lost. Enter saves, Delete closes without saving, Escape goes back.".to_string();
        form.buttons = vec![
            FormButton { key: "cancel", label: "Cancel", primary: false },
            FormButton { key: "discard", label: "Don't Save", primary: false },
            FormButton { key: "save", label: "Save", primary: true },
        ];
        self.modals.leaving = Some(leaving);
        self.show_form(form);
    }

    pub(crate) fn unsaved_form_event(&mut self, event: FormEvent) {
        let FormEvent::Button(button) = event else {
            return;
        };
        self.modals.form = None;
        let Some(leaving) = self.modals.leaving.take() else {
            return;
        };

        match button {
            "save" => self.save_and_leave(leaving),
            "discard" => self.leave(leaving),
            _ => {}
        }
    }

    /// Closes what was asked about, whatever is not saved.
    fn leave(&mut self, leaving: Leaving) {
        match leaving {
            Leaving::Window => self.exit_now(),
            Leaving::Tab(doc) => {
                if let Some(index) = self.editors.tabs.iter().position(|tab| tab.doc == doc) {
                    self.close_tab(index);
                }
            }
        }
    }

    /// Saves, then closes. A file without a name is asked for one first;
    /// [`Ide::saved_as`] goes on from there.
    fn save_and_leave(&mut self, leaving: Leaving) {
        let tabs: Vec<usize> = match leaving {
            Leaving::Window => self.unsaved_tabs(),
            Leaving::Tab(doc) => self.editors.tabs.iter().position(|tab| tab.doc == doc).into_iter().collect(),
        };

        for index in tabs {
            if self.editors.document(index).is_some_and(|document| document.path.is_none()) {
                self.editors.activate(index);
                self.modals.leaving = Some(leaving);
                return self.choose_save_path();
            }

            if let Err(error) = self.save_tab(index) {
                return self.set_status(format!("Not closed, because saving failed: {error}"));
            }
        }

        self.leave(leaving);
    }

    /// Opens an empty file that has no name yet.
    pub fn new_untitled(&mut self) {
        let settings = self.settings.resolve("", None);
        self.editors.open(Document::new("", DocumentConfig { settings, ..Default::default() }));
        self.focus = crate::ide::Focus::Editor;
        self.request_redraw();
    }

    /// Shows the system's Save dialog for the active file.
    pub fn choose_save_path(&mut self) {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone());
        let current = self.editors.active_document().and_then(|document| document.path.clone());
        let suggested = current.unwrap_or_else(|| root.map_or("untitled.txt".to_string(), |root| format!("{root}/untitled.txt")));

        if let Err(error) = self.choose(Pick::Save(suggested)) {
            self.set_status(error);
        }
    }

    /// The Save dialog was answered: writes the file, and closes what was
    /// waiting for it. Cancelling (`None`) also cancels the closing.
    pub(crate) fn saved_as(&mut self, path: Option<&str>) -> Result<(), String> {
        let leaving = self.modals.leaving.take();
        let Some(path) = path else {
            return Ok(());
        };
        self.save_as(path)?;

        match leaving {
            Some(Leaving::Window) => self.request_exit(),
            Some(Leaving::Tab(_)) => self.close_tab(self.editors.active.unwrap_or_default()),
            None => {}
        }

        Ok(())
    }

    /// Writes the active file under another name, which the tab then
    /// shows; the file it came from keeps what it had on disk.
    pub fn save_as(&mut self, path: &str) -> Result<(), String> {
        let path = normalize_path(path);
        let index = self.editors.active.ok_or("no file is open")?;
        let (document, view) = self.editors.pair_mut(index).ok_or("no file is open")?;

        if document.path.as_deref() == Some(path.as_str()) {
            return self.save_tab(index).map_err(|error| error.to_string());
        }

        let (text, kept) = (document.buffer().text_for_save(), view.clone());

        if self.editors.find_path(&path).is_some() {
            return Err(format!("{path} is open in another tab; close that tab first"));
        }

        self.services.fs.write(&path, text.as_bytes()).map_err(|error| error.to_string())?;
        let opened = self.open_file(&path).map_err(|error| error.to_string())?;

        if let Some((document, view)) = self.editors.pair_mut(opened) {
            let len = document.rope().len_chars();
            let selections: SelectionSet = kept.selections.clamped(len);
            *view = aide_editor::View { selections, ..kept };
        }

        self.move_tab(opened, index);
        self.close_tab(index + 1);
        self.editors.activate(index);
        self.save_tab(index).map_err(|error| error.to_string())
    }

    /// Moves tab `from` to the place of tab `to`, to its left.
    fn move_tab(&mut self, from: usize, to: usize) {
        self.editors.split = None;
        let tab = self.editors.tabs.remove(from);
        self.editors.tabs.insert(to, tab);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{test_services, TestSystem};
    use aide_editor::EditorAction;
    use aide_ui::{Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    fn ide() -> (Ide, Arc<TestSystem>) {
        let system = Arc::new(TestSystem::default());
        let mut services = test_services(MemoryFs::new().with_file("/w/a.rs", "a\n").with_file("/w/b.rs", "b\n"));
        services.system = system.clone();
        let mut ide = Ide::new(services);
        ide.open_folder("/w").unwrap();
        ide.modals.detached = true;
        (ide, system)
    }

    fn answer(ide: &mut Ide, key: Key) {
        ide.form_key(&KeyPress { key, modifiers: Modifiers::NONE, text: None });
        ide.drain_picks();
    }

    fn change(ide: &mut Ide, path: &str) -> usize {
        let index = ide.open_file(path).unwrap();
        ide.edit(EditorAction::Insert("new ".into()));
        index
    }

    fn on_disk(ide: &Ide, path: &str) -> String {
        ide.services.fs.read_to_string(path).unwrap()
    }

    #[test]
    fn a_tab_with_changes_asks_before_it_closes() {
        let (mut ide, _) = ide();
        let index = change(&mut ide, "/w/a.rs");
        ide.ask_close_tab(index);
        assert_eq!(ide.modals.form.as_ref().unwrap().fields[0].label, "a.rs");
        answer(&mut ide, Key::Escape);
        assert_eq!((ide.editors.tabs.len(), ide.modals.form.is_none()), (1, true));
        ide.ask_close_tab(index);
        answer(&mut ide, Key::Enter);
        assert_eq!((ide.editors.tabs.len(), on_disk(&ide, "/w/a.rs").as_str()), (0, "new a\n"));
        let index = change(&mut ide, "/w/b.rs");
        ide.ask_close_tab(index);
        answer(&mut ide, Key::Delete);
        assert_eq!((ide.editors.tabs.len(), on_disk(&ide, "/w/b.rs").as_str()), (0, "b\n"));
        let index = ide.open_file("/w/b.rs").unwrap();
        ide.ask_close_tab(index);
        assert!(ide.editors.tabs.is_empty() && ide.modals.form.is_none(), "nothing to lose, nothing to ask");
    }

    #[test]
    fn the_window_asks_about_every_unsaved_file() {
        let (mut ide, _) = ide();
        change(&mut ide, "/w/a.rs");
        change(&mut ide, "/w/b.rs");
        ide.request_exit();
        assert!(!ide.should_exit());
        assert_eq!(ide.modals.form.as_ref().unwrap().fields.len(), 2);
        answer(&mut ide, Key::Enter);
        assert!(ide.should_exit());
        assert_eq!((on_disk(&ide, "/w/a.rs"), on_disk(&ide, "/w/b.rs")), ("new a\n".into(), "new b\n".into()));
    }

    #[test]
    fn without_a_window_quitting_is_not_held_up() {
        let (mut ide, _) = ide();
        ide.modals.detached = false;
        change(&mut ide, "/w/a.rs");
        ide.request_exit();
        assert!(ide.should_exit());
    }

    #[test]
    fn a_new_file_gets_its_name_when_it_is_saved() {
        let (mut ide, system) = ide();
        ide.new_untitled();
        ide.edit(EditorAction::Insert("fn main() {}\n".into()));
        ide.request_exit();
        answer(&mut ide, Key::Enter);
        assert!(!ide.should_exit(), "the Save dialog was cancelled, and with it the closing");
        *system.picked.lock().unwrap() = Some(Ok(Some("/w/new.rs".into())));
        ide.request_exit();
        answer(&mut ide, Key::Enter);
        assert!(ide.should_exit());
        assert_eq!(on_disk(&ide, "/w/new.rs"), "fn main() {}\n");
    }

    #[test]
    fn save_as_leaves_the_first_file_as_it_was() {
        let (mut ide, _) = ide();
        ide.open_file("/w/b.rs").unwrap();
        let index = change(&mut ide, "/w/a.rs");
        assert!(ide.save_as("/w/b.rs").unwrap_err().contains("another tab"));
        ide.save_as("/w/c.rs").unwrap();
        let document = ide.editors.document(index).unwrap();
        assert_eq!((document.path.as_deref(), document.language.as_deref()), (Some("/w/c.rs"), Some("rust")));
        assert_eq!((ide.editors.tabs.len(), ide.editors.active, ide.editors.active_view().unwrap().selections.primary().head), (2, Some(index), 4));
        assert_eq!((on_disk(&ide, "/w/a.rs"), on_disk(&ide, "/w/c.rs")), ("a\n".into(), "new a\n".into()));
    }
}
