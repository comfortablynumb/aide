//! Copying and pasting files and folders in the Project tree. They go
//! through the system's clipboard, so they can come from the file manager
//! or another AIDE window, and be pasted there.

use crate::ide::Ide;
use crate::util::count_of;
use aide_workspace::{copy_tree, file_name_of, free_path_unless, normalize_path, FileSystem, ScanEntry, WorkspaceScanner};
use std::sync::mpsc::{channel, Receiver, Sender};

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
    inbox: Receiver<Pasted>,
    outbox: Sender<Pasted>,
}

impl Default for Pasting {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { inbox, outbox }
    }
}

/// `notes.md`, or `3 items`.
fn named(paths: &[String]) -> String {
    match paths {
        [one] => file_name_of(one).to_string(),
        many => count_of(many.len(), "item", "s"),
    }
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

    /// Copies the files and folders of the clipboard into the selected
    /// folder, each under a new name when its own is taken. Returns the
    /// new path, or how many there are.
    pub fn paste_in_tree(&mut self) -> Result<String, String> {
        let copied: Vec<String> = self.services.clipboard.files().iter().map(|path| normalize_path(path)).collect();
        let jobs = self.plan_paste(&copied)?;
        let summary = if let [job] = jobs.as_slice() { job.to.clone() } else { named(&copied) };
        self.set_status(format!("Pasting {}\u{2026}", named(&copied)));
        let (fs, scanner) = (self.services.fs.clone(), self.services.scanner.clone());
        let (outbox, waker) = (self.os.pasting.outbox.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(copy_all(&jobs, fs.as_ref(), scanner.as_ref()));
            waker();
        }));
        self.drain_pastes();
        Ok(summary)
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

            let to = free_path_unless(&folder, file_name_of(from), |path| fs.exists(path) || jobs.iter().any(|job| job.to == path));
            jobs.push(Job { from: from.clone(), to, is_folder: self.is_folder(from) });
        }

        Ok(jobs)
    }

    /// Shows what was pasted in the tree.
    pub(crate) fn drain_pastes(&mut self) {
        while let Ok(pasted) = self.os.pasting.inbox.try_recv() {
            pasted.added.iter().for_each(|entries| self.tree_added(entries));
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
    use crate::ide::Focus;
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

    #[test]
    fn files_of_other_programs_are_pasted_all_at_once() {
        let mut ide = ide();
        ide.services.clipboard.set_files(&["/other/a.rs".into(), "/other/lib".into()]);
        ide.tree.selected = Some("/w".into());
        assert_eq!(ide.paste_in_tree().unwrap(), "2 items");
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
        assert_eq!(text(&ide, "/w/a copy.rs"), "a");
    }
}
