//! Copying and pasting files and folders in the Project tree. They go
//! through the system's clipboard, so they can come from the file manager
//! or another AIDE window, and be pasted there. A dialog asks for the
//! names of the copies first.

use crate::form::{Control, Field, Form, FormButton, FormEvent, FormKind};
use crate::ide::{Focus, Ide};
use crate::text_field::TextField;
use crate::util::count_of;
use aide_workspace::{copy_tree, file_name_of, free_path_unless, normalize_path, parent_of, split_extension, FileSystem, ScanEntry, WorkspaceScanner};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Most names one dialog asks for; the other files keep theirs.
const ASKED_AT_ONCE: usize = 8;

/// One file or folder to copy.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Job {
    from: String,
    to: String,
    is_folder: bool,
}

/// What a paste did.
struct Pasted {
    /// The new files and folders, each with everything below it.
    added: Vec<Vec<ScanEntry>>,
    error: Option<String>,
}

/// Copies under way: large folders take a while, so another thread
/// writes them.
pub(crate) struct Pasting {
    /// What the dialog asks the names of.
    asked: Vec<Job>,
    inbox: Receiver<Pasted>,
    outbox: Sender<Pasted>,
}

impl Default for Pasting {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { asked: Vec::new(), inbox, outbox }
    }
}

/// `notes.md`, or `3 items`.
fn named(paths: &[String]) -> String {
    match paths {
        [one] => file_name_of(one).to_string(),
        many => count_of(many.len(), "item", "s"),
    }
}

/// Whether two paths are one file; on Windows and macOS `A.rs` is `a.rs`.
fn same_file(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// The key of the field with the name of the `index`-th copy.
fn field_key(index: usize) -> String {
    format!("name{index}")
}

/// The fields that ask for the names; what comes before the extension is
/// selected, so that typing replaces it.
fn name_fields(jobs: &[Job]) -> Vec<Field> {
    let field = |(index, job): (usize, &Job)| {
        let name = file_name_of(&job.to);
        let end = if job.is_folder { name.len() } else { split_extension(name).0.len() };
        let label = if jobs.len() == 1 { "Name" } else { file_name_of(&job.from) };
        Field { control: Control::Text(TextField::selected_to(name.to_string(), end)), ..Field::text(&field_key(index), label, "") }
    };
    jobs.iter().take(ASKED_AT_ONCE).enumerate().map(field).collect()
}

/// Copies one after another until one fails. What a failed copy left is
/// listed too: it is on disk.
fn copy_all(jobs: &[Job], fs: &dyn FileSystem, scanner: &dyn WorkspaceScanner) -> Pasted {
    let mut pasted = Pasted { added: Vec::new(), error: None };

    for job in jobs {
        pasted.error = copy_tree(fs, &job.from, &job.to).err().map(|error| error.to_string());

        if fs.exists(&job.to) {
            let below = if job.is_folder { scanner.scan(&job.to) } else { Vec::new() };
            let own = ScanEntry { path: job.to.clone(), is_dir: job.is_folder };
            pasted.added.push(std::iter::once(own).chain(below).collect());
        }

        if pasted.error.is_some() {
            break;
        }
    }

    pasted
}

impl Ide {
    /// Puts the selected file or folder on the clipboard.
    pub fn copy_in_tree(&mut self) -> Result<String, String> {
        let path = self.tree_selection()?;
        self.services.clipboard.set_files(std::slice::from_ref(&path));
        Ok(path)
    }

    /// Asks under which names the files and folders of the clipboard are
    /// copied into the selected folder. A free name is suggested when the
    /// own one is taken.
    pub fn paste_in_tree(&mut self) -> Result<(), String> {
        let copied: Vec<String> = self.services.clipboard.files().iter().map(|path| normalize_path(path)).collect();
        let mut jobs = self.plan_paste(&copied)?;
        // Those that need another name are asked for first.
        jobs.sort_by_key(|job| file_name_of(&job.from) == file_name_of(&job.to));
        let folder = self.tree_folder()?;
        let mut form = Form::new(FormKind::Paste, &format!("Paste into {}", file_name_of(&folder)));
        form.set_fields(name_fields(&jobs));
        form.note = match jobs.len().checked_sub(ASKED_AT_ONCE).filter(|more| *more > 0) {
            Some(more) => format!("{} keep their names, with \u{201C}copy\u{201D} added where one is taken", count_of(more, "more item", "s")),
            None => format!("Copies {}", named(&copied)),
        };
        form.buttons = vec![FormButton { key: "cancel", label: "Cancel", primary: false }, FormButton { key: "paste", label: "Paste", primary: true }];
        self.os.pasting.asked = jobs;
        self.show_form(form);
        // Where the keys go again once it closes.
        self.focus = Focus::Tree;
        Ok(())
    }

    /// The path a copy gets with the name typed for it, or why it cannot
    /// have that name.
    fn typed_path(&self, form: &Form, index: usize) -> Result<String, String> {
        let jobs = &self.os.pasting.asked;
        let folder = parent_of(&jobs[index].to).unwrap_or_default();
        let name = form.value(&field_key(index));

        if name.is_empty() {
            return Err("Type a name".to_string());
        }

        if name.contains(['/', '\\']) || name == "." || name == ".." {
            return Err(format!("\u{201C}{name}\u{201D} is not a usable name"));
        }

        let path = format!("{folder}/{name}");
        let path_of = |(other, job): (usize, &Job)| match other < form.fields.len() {
            true => format!("{folder}/{}", form.value(&field_key(other))),
            false => job.to.clone(),
        };
        let twice = jobs.iter().enumerate().filter(|(other, _)| *other != index).any(|job| same_file(&path_of(job), &path));

        match twice || self.services.fs.exists(&path) {
            true => Err(format!("\u{201C}{name}\u{201D} is already in use in {}", file_name_of(folder))),
            false => Ok(path),
        }
    }

    /// Checks the names at every change, and copies once all are free.
    pub(crate) fn paste_form_event(&mut self, event: FormEvent) {
        let Some(form) = self.modals.form.take() else {
            return;
        };

        if event == FormEvent::Button("cancel") {
            self.os.pasting.asked.clear();
            return;
        }

        let paths: Vec<Result<String, String>> = (0..form.fields.len()).map(|index| self.typed_path(&form, index)).collect();
        let wrong = paths.iter().position(Result::is_err);

        if let (FormEvent::Button(_), None) = (&event, wrong) {
            let mut jobs = std::mem::take(&mut self.os.pasting.asked);
            jobs.iter_mut().zip(paths.into_iter().flatten()).for_each(|(job, path)| job.to = path);
            return self.paste(jobs);
        }

        let error = paths.into_iter().find_map(Result::err).unwrap_or_default();
        self.modals.form = Some(Form { wrong, error, ..form });
    }

    fn paste(&mut self, jobs: Vec<Job>) {
        let copied: Vec<String> = jobs.iter().map(|job| job.from.clone()).collect();
        self.set_status(format!("Pasting {}\u{2026}", named(&copied)));
        let (fs, scanner) = (self.services.fs.clone(), self.services.scanner.clone());
        let (outbox, waker) = (self.os.pasting.outbox.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(copy_all(&jobs, fs.as_ref(), scanner.as_ref()));
            waker();
        }));
        self.drain_pastes();
    }

    fn plan_paste(&self, copied: &[String]) -> Result<Vec<Job>, String> {
        let folder = self.tree_folder()?;
        let fs = self.services.fs.as_ref();
        let mut jobs: Vec<Job> = Vec::new();

        if copied.is_empty() {
            return Err("there is no file or folder on the clipboard".to_string());
        }

        for from in copied {
            if !fs.exists(from) {
                return Err(format!("{from} is not there any more"));
            }

            if format!("{folder}/").starts_with(&format!("{from}/")) {
                return Err("a folder cannot be pasted into itself".to_string());
            }

            let to = free_path_unless(&folder, file_name_of(from), |path| fs.exists(path) || jobs.iter().any(|job| same_file(&job.to, path)));
            jobs.push(Job { from: from.clone(), to, is_folder: self.is_folder(from) });
        }

        Ok(jobs)
    }

    /// Shows what was pasted in the tree.
    pub(crate) fn drain_pastes(&mut self) {
        while let Ok(pasted) = self.os.pasting.inbox.try_recv() {
            pasted.added.iter().for_each(|entries| self.tree_added(entries));
            pasted.added.iter().filter_map(|entries| entries.first()).for_each(|entry| self.note_user_move(&entry.path));
            let paths: Vec<String> = pasted.added.iter().filter_map(|entries| entries.first()).map(|entry| entry.path.clone()).collect();
            self.set_status(match (pasted.error, paths.as_slice()) {
                (Some(error), _) => format!("Could not paste everything: {error}"),
                (None, [one]) => format!("Pasted as {one}"),
                (None, many) => format!("Pasted {}", named(many)),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_ui::{InputEvent, Key, KeyPress, Modifiers, MouseButton, Point};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.rs", "a").with_file("/w/src/b.rs", "b").with_file("/other/a.rs", "other").with_file("/other/lib/c.rs", "c");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide
    }

    fn text(ide: &Ide, path: &str) -> String {
        ide.services.fs.read_to_string(path).unwrap()
    }

    fn press_ctrl(ide: &mut Ide, key: char) {
        let modifiers = Modifiers { ctrl: true, ..Modifiers::NONE };
        ide.handle_input(InputEvent::Key(KeyPress { key: Key::Char(key), modifiers, text: None }));
    }

    fn type_name(ide: &mut Ide, text: &str) {
        ide.form_key(&KeyPress { key: Key::Char('x'), modifiers: Modifiers::NONE, text: Some(text.into()) });
    }

    fn press_enter(ide: &mut Ide) {
        ide.form_key(&KeyPress { key: Key::Enter, modifiers: Modifiers::NONE, text: None });
    }

    fn asked(ide: &Ide) -> (Vec<String>, String) {
        let form = ide.modals.form.as_ref().unwrap();
        (form.fields.iter().map(|field| form.value(&field.key)).collect(), form.error.clone())
    }

    #[test]
    fn a_paste_asks_for_the_name_and_marks_one_that_is_taken() {
        let mut ide = ide();
        ide.services.clipboard.set_files(&["/other/a.rs".into()]);
        ide.tree.selected = Some("/w".into());
        ide.paste_in_tree().unwrap();
        assert_eq!(asked(&ide), (vec!["a copy.rs".into()], String::new()), "a free name is suggested");
        assert!(!ide.services.fs.exists("/w/a copy.rs"), "nothing is written before the answer");
        type_name(&mut ide, "a");
        assert_eq!(asked(&ide), (vec!["a.rs".into()], "\u{201C}a.rs\u{201D} is already in use in w".into()), "the extension stays");
        press_enter(&mut ide);
        assert_eq!((ide.modals.form.as_ref().unwrap().wrong, text(&ide, "/w/a.rs")), (Some(0), "a".into()), "nothing is overwritten");
        type_name(&mut ide, "b");
        assert_eq!(asked(&ide), (vec!["ab.rs".into()], String::new()));
        press_enter(&mut ide);
        assert!(ide.modals.form.is_none() && ide.workspace.as_ref().unwrap().index.contains("/w/ab.rs"));
        assert_eq!((text(&ide, "/w/ab.rs"), ide.status.as_str()), ("other".into(), "Pasted as /w/ab.rs"));
    }

    #[test]
    fn names_that_cannot_be_and_a_cancelled_paste_write_nothing() {
        let mut ide = ide();
        ide.services.clipboard.set_files(&["/other/lib".into(), "/other/a.rs".into()]);
        ide.tree.selected = Some("/w/src".into());
        ide.paste_in_tree().unwrap();
        assert_eq!(asked(&ide).0, ["lib", "a.rs"]);

        for (name, error) in
            [("", "Type a name"), ("x/y", "not a usable name"), ("..", "not a usable name"), ("A.rs", "already in use"), ("b.rs", "already in use")]
        {
            let done = ide.drive_form(|form| form.set("name0", name).map(|()| FormEvent::Changed));
            assert!(done.unwrap_err().contains(error), "{name}");
        }

        ide.drive_form(|_| Ok(FormEvent::Button("cancel"))).unwrap();
        assert!(ide.modals.form.is_none() && !ide.services.fs.exists("/w/src/a.rs"));
    }

    #[test]
    fn of_many_files_the_ones_with_taken_names_are_asked_for() {
        let mut ide = ide();
        let mut copied: Vec<String> = (0..9).map(|number| format!("/other/{number}.txt")).collect();
        copied.iter().for_each(|path| ide.services.fs.write(path, b"").unwrap());
        copied.push("/other/a.rs".into());
        ide.services.clipboard.set_files(&copied);
        ide.tree.selected = Some("/w".into());
        ide.paste_in_tree().unwrap();
        assert_eq!((asked(&ide).0.len(), asked(&ide).0[0].as_str()), (ASKED_AT_ONCE, "a copy.rs"));
        assert!(ide.modals.form.as_ref().unwrap().note.starts_with("2 more items keep"));
        press_enter(&mut ide);
        assert!(ide.services.fs.exists("/w/8.txt") && ide.services.fs.exists("/w/a copy.rs"));
    }

    #[test]
    fn files_of_other_programs_are_pasted_all_at_once() {
        let mut ide = ide();
        ide.services.clipboard.set_files(&["/other/a.rs".into(), "/other/lib".into()]);
        ide.tree.selected = Some("/w".into());
        ide.paste_in_tree().unwrap();
        press_enter(&mut ide);
        assert_eq!((text(&ide, "/w/a.rs"), text(&ide, "/w/a copy.rs"), text(&ide, "/w/lib/c.rs")), ("a".into(), "other".into(), "c".into()));
        assert!(ide.workspace.as_ref().unwrap().index.contains("/w/lib/c.rs"));
        assert_eq!(ide.status, "Pasted 2 items");
    }

    #[test]
    fn two_of_the_same_name_do_not_overwrite_each_other() {
        let mut ide = ide();
        ide.services.clipboard.set_files(&["/w/a.rs".into(), "/other/a.rs".into()]);
        ide.tree.selected = Some("/w/src".into());
        ide.paste_in_tree().unwrap();
        press_enter(&mut ide);
        assert_eq!((text(&ide, "/w/src/a.rs"), text(&ide, "/w/src/a copy.rs")), ("a".into(), "other".into()));
    }

    #[test]
    fn text_on_the_clipboard_is_no_file_and_a_file_that_is_gone_is_told() {
        let mut ide = ide();
        ide.copy_in_tree().unwrap();
        ide.services.clipboard.set("/w/a.rs");
        assert!(ide.paste_in_tree().unwrap_err().contains("no file or folder"));
        ide.services.clipboard.set_files(&["/w/gone.rs".into()]);
        assert!(ide.paste_in_tree().unwrap_err().contains("not there"));
    }

    #[test]
    fn after_a_click_on_a_file_the_keys_copy_that_file() {
        let mut ide = ide();
        ide.paint();
        let row = ide.scene.hits.iter().find(|hit| hit.target == crate::target::Target::TreeRow("/w/a.rs".into())).unwrap().rect;
        let position = Point::new(row.x + 40.0, row.y + 4.0);
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks: 1, modifiers: Modifiers::NONE });
        ide.handle_input(InputEvent::MouseUp { position, button: MouseButton::Left });
        assert_eq!((&ide.focus, ide.editors.tabs.len()), (&Focus::Tree, 1), "it is shown, and the tree keeps the keys");
        press_ctrl(&mut ide, 'c');
        assert_eq!(ide.services.clipboard.files(), ["/w/a.rs"]);
        press_ctrl(&mut ide, 'v');
        press_enter(&mut ide);
        assert_eq!(ide.focus, Focus::Tree);
        assert_eq!(text(&ide, "/w/a copy.rs"), "a");
    }
}
