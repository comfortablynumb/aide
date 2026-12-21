//! The Open dialog (the button beside the project name): the system's
//! dialogs for a project folder or a file, a path to type, and the
//! projects opened lately.

use crate::form::{Field, Form, FormButton, FormEvent, FormKind};
use crate::ide::Ide;
use crate::services::Pick;

const RECENT: &str = "recent:";
const RECENT_SHOWN: usize = 8;

impl Ide {
    /// Shows the dialog.
    pub fn open_open_form(&mut self) {
        let current = self.workspace.as_ref().map(|workspace| workspace.root.clone());
        let recent: Vec<String> = self.recent_projects().into_iter().filter(|path| Some(path) != current.as_ref()).take(RECENT_SHOWN).collect();
        let mut fields = vec![
            Field::heading("Choose"),
            Field::action("project", "Open Project\u{2026}", "Pick a folder; it opens in a window of its own"),
            Field::action("file", "Open File\u{2026}", "Pick any file; it opens in a tab of this window"),
            Field::heading("Or type where it is"),
            Field::text("path", "Path", "A folder opens as a project, a file in a tab of this window; Enter opens it"),
        ];

        if !recent.is_empty() {
            fields.push(Field::heading("Recent projects"));
            fields.extend(recent.iter().map(|path| Field::action(&format!("{RECENT}{path}"), aide_workspace::file_name_of(path), path)));
        }

        let mut form = Form::new(FormKind::Open, "Open");
        form.set_fields(fields);
        form.focus = 4;
        form.buttons = vec![FormButton { key: "cancel", label: "Cancel", primary: false }, FormButton { key: "open", label: "Open", primary: true }];
        self.show_form(form);
    }

    /// Opens what was typed: a folder as a project, a file in a tab. A
    /// path that does not start at a drive or the root is taken from
    /// the project folder.
    fn open_typed_path(&mut self, typed: &str) -> Result<(), String> {
        let typed = typed.trim().trim_matches('"').replace('\\', "/");

        if typed.is_empty() {
            return Err("Type the path of a folder or a file, or choose one above".to_string());
        }

        let rooted = typed.starts_with('/') || typed.chars().nth(1) == Some(':');
        let path = match (&self.workspace, rooted) {
            (Some(workspace), false) => format!("{}/{typed}", workspace.root),
            _ => self.services.fs.absolute(&typed),
        };

        if self.is_folder(&path) {
            return self.open_project(&path).map(|_| ());
        }

        if !self.services.fs.is_file(&path) {
            return Err(format!("There is no file or folder at {path}"));
        }

        self.open_file(&path).map(|_| ()).map_err(|error| error.to_string())?;
        self.focus = crate::ide::Focus::Editor;
        Ok(())
    }

    pub(crate) fn open_form_event(&mut self, event: FormEvent) {
        let Some(typed) = self.modals.form.as_ref().map(|form| form.value("path")) else {
            return;
        };
        let done = match &event {
            FormEvent::Act(key) if key == "project" => self.choose(Pick::Folder),
            FormEvent::Act(key) if key == "file" => self.choose(Pick::File),
            FormEvent::Act(key) => self.open_project(key.trim_start_matches(RECENT)).map(|_| ()),
            FormEvent::Button("open") => self.open_typed_path(&typed),
            FormEvent::Button(_) => Ok(()),
            _ => return,
        };

        match (done, &mut self.modals.form) {
            (Err(error), Some(form)) => form.error = error,
            _ => self.modals.form = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use crate::target::Target;
    use aide_ui::{Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.rs", "fn main() {}\n").with_file("/w/src/b.rs", "fn b() {}\n").with_file("/other/notes.txt", "hello\n");
        let mut ide = Ide::new(test_services(fs.with_file("/user/recent.json", "[\"/w\", \"/other\"]")));
        ide.open_folder("/w").unwrap();
        ide
    }

    fn type_path(ide: &mut Ide, text: &str) {
        ide.form_key(&KeyPress { key: Key::Char('x'), modifiers: Modifiers::NONE, text: Some(text.into()) });
        ide.form_key(&KeyPress { key: Key::Enter, modifiers: Modifiers::NONE, text: None });
    }

    #[test]
    fn the_dialog_lists_the_other_recent_projects_and_starts_in_the_path_field() {
        let mut ide = ide();
        ide.open_open_form();
        let form = ide.modals.form.as_ref().unwrap();
        let rows: Vec<(&str, &str)> = form.fields.iter().map(|field| (field.label.as_str(), field.hint.as_str())).collect();
        assert_eq!(rows[6], ("other", "/other"), "the project that is open is not offered");
        assert_eq!((rows.len(), form.fields[form.focus].key.as_str()), (7, "path"));
    }

    #[test]
    fn a_typed_file_opens_in_a_tab_and_what_is_not_there_is_said() {
        let mut ide = ide();
        ide.open_open_form();
        type_path(&mut ide, "nowhere.rs");
        assert_eq!(ide.modals.form.as_ref().unwrap().error, "There is no file or folder at /w/nowhere.rs");
        ide.modals.form = None;
        ide.open_open_form();
        type_path(&mut ide, "src\\b.rs");
        assert!(ide.modals.form.is_none());
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/w/src/b.rs"));
        ide.open_open_form();
        type_path(&mut ide, "/other/notes.txt");
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/other/notes.txt"));
        ide.open_open_form();
        ide.click_form(Some(Target::FormButton(1)));
        assert!(ide.modals.form.as_ref().unwrap().error.starts_with("Type the path"));
        ide.click_form(Some(Target::FormButton(0)));
        assert!(ide.modals.form.is_none());
    }

    #[test]
    fn a_folder_or_a_recent_project_opens_in_another_window() {
        let mut ide = ide();
        ide.open_open_form();
        type_path(&mut ide, "/other");
        assert!(ide.modals.form.is_none());
        ide.open_open_form();
        ide.click_form(Some(Target::FormField(6)));
        assert!(ide.modals.form.is_none());
        assert_eq!(ide.recent_projects()[0], "/other");
    }

    #[test]
    fn the_buttons_show_the_systems_dialogs() {
        let mut ide = ide();
        ide.open_open_form();
        ide.click_form(Some(Target::FormField(1)));
        assert!(ide.modals.form.is_none() && ide.os.picker.open);
    }
}
