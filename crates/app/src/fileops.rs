//! What the Project tree does to files: create, rename, delete, copy and
//! paste. Each acts on the selected row, and only inside the open folder.

use crate::ide::{Focus, Ide};
use crate::popup::{Popup, PopupMode};
use crate::text_field::TextField;
use aide_workspace::{copy_tree, extension_of, file_name_of, free_path, parent_of, relative_to, FileKind, ScanEntry, TRASH_NAME};

/// Whether a file can hold C; a header may be one of C++.
pub(crate) fn is_c_file(path: &str) -> bool {
    matches!(extension_of(path).as_str(), "c" | "h")
}

/// Where a deleted file goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deletion {
    ToTrash,
    Forever,
}

impl PopupMode {
    /// Prompts of the Project tree.
    pub fn is_tree_prompt(self) -> bool {
        matches!(
            self,
            PopupMode::NewFile | PopupMode::NewPair | PopupMode::NewFolder | PopupMode::RenamePath | PopupMode::DeletePath | PopupMode::DeleteForever
        )
    }
}

impl Ide {
    fn root(&self) -> Result<String, String> {
        self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or_else(|| "no folder is open".to_string())
    }

    /// The selected row of the tree, or the project folder.
    pub(crate) fn tree_selection(&self) -> Result<String, String> {
        let root = self.root()?;
        Ok(self.tree.selected.clone().unwrap_or(root))
    }

    pub(crate) fn is_folder(&self, path: &str) -> bool {
        self.services.fs.stat(path).is_ok_and(|stat| stat.kind == FileKind::Directory)
    }

    /// The selected folder, or the folder of the selected file.
    pub(crate) fn tree_folder(&self) -> Result<String, String> {
        let selected = self.tree_selection()?;

        match self.is_folder(&selected) {
            true => Ok(selected),
            false => parent_of(&selected).map(str::to_string).ok_or_else(|| format!("{selected} has no folder")),
        }
    }

    /// A selection that may be renamed or deleted: anything but the
    /// project folder itself.
    fn tree_entry(&self) -> Result<String, String> {
        let (selected, root) = (self.tree_selection()?, self.root()?);

        match selected == root {
            true => Err("the project folder itself cannot be renamed or deleted here".to_string()),
            false => self.workspace_path(&selected),
        }
    }

    /// Opens one of the tree's prompts; Rename starts with the old name.
    pub(crate) fn prompt_tree(&mut self, mode: PopupMode) -> Result<(), String> {
        let mut popup = Popup::new(mode);

        if matches!(mode, PopupMode::RenamePath | PopupMode::DeletePath | PopupMode::DeleteForever) {
            let entry = self.tree_entry()?;
            popup.query = if mode == PopupMode::RenamePath { file_name_of(&entry).into() } else { TextField::default() };
        } else {
            self.tree_folder()?;
        }

        self.popup = Some(popup);
        self.focus = Focus::Popup;
        self.request_redraw();
        Ok(())
    }

    /// Acts on what was typed into a tree prompt.
    pub(crate) fn finish_tree_prompt(&mut self, mode: PopupMode, text: &str) -> Result<(), String> {
        let done = match mode {
            PopupMode::NewFile => self.create_in_tree(text, false).map(|path| format!("Created {path}")),
            PopupMode::NewPair => self.create_c_pair(text).map(|(header, source)| format!("Created {header} and {}", file_name_of(&source))),
            PopupMode::NewFolder => self.create_in_tree(text, true).map(|path| format!("Created {path}")),
            PopupMode::RenamePath => self.rename_in_tree(text).map(|path| format!("Renamed to {path}")),
            PopupMode::DeletePath => self.delete_in_tree(Deletion::ToTrash).map(|path| format!("Moved {path} to the {TRASH_NAME}")),
            PopupMode::DeleteForever => self.delete_in_tree(Deletion::Forever).map(|path| format!("Deleted {path}")),
            _ => return Ok(()),
        }?;
        self.focus = Focus::Tree;
        self.set_status(done);
        Ok(())
    }

    /// A new path named `name` inside `folder`; the name may have folders
    /// in it (`ui/button.rs`) but may not leave the folder.
    pub(crate) fn new_path(&self, folder: &str, name: &str) -> Result<String, String> {
        let name = name.trim().trim_matches('/');

        if name.is_empty() || name.split(['/', '\\']).any(|part| part == ".." || part.is_empty()) {
            return Err(format!("`{name}` is not a usable name"));
        }

        let path = self.workspace_path(&format!("{folder}/{}", name.replace('\\', "/")))?;

        match self.services.fs.exists(&path) {
            true => Err(format!("{path} already exists")),
            false => Ok(path),
        }
    }

    /// Creates a file (and opens it) or a folder in the selected folder.
    pub fn create_in_tree(&mut self, name: &str, folder: bool) -> Result<String, String> {
        let path = self.new_path(&self.tree_folder()?, name)?;

        if folder {
            self.services.fs.create_dir_all(&path).map_err(|error| error.to_string())?;
            self.tree_changed(None, Some((&path, true)));
        } else {
            self.write_new_file(&path, "")?;
            self.open_file(&path).map_err(|error| error.to_string())?;
        }

        Ok(path)
    }

    /// Writes a new file, with its folders, and shows it in the tree.
    pub(crate) fn write_new_file(&mut self, path: &str, text: &str) -> Result<(), String> {
        let fs = self.services.fs.clone();
        parent_of(path).map(|parent| fs.create_dir_all(parent)).transpose().map_err(|error| error.to_string())?;
        fs.write(path, text.as_bytes()).map_err(|error| error.to_string())?;
        self.tree_changed(None, Some((path, false)));
        Ok(())
    }

    /// Renames the selected file or folder; open editors follow it.
    pub fn rename_in_tree(&mut self, name: &str) -> Result<String, String> {
        let from = self.tree_entry()?;
        let folder = parent_of(&from).unwrap_or_default().to_string();
        let to = self.new_path(&folder, name)?;
        self.move_path(&from, &to)?;
        Ok(to)
    }

    /// Moves a file or folder on disk. Open editors, the tree and the
    /// includes that name it follow.
    pub(crate) fn relocate(&mut self, from: &str, to: &str) -> Result<(), String> {
        let is_folder = self.is_folder(from);
        let inside = format!("{from}/");
        let moved = self.workspace.iter().flat_map(|workspace| workspace.index.files().filter(|path| *path == from || path.starts_with(&inside)));
        let moved: Vec<String> = moved.map(str::to_string).collect();
        self.services.fs.rename(from, to).map_err(|error| error.to_string())?;

        for index in self.editors.document_tabs() {
            let Some((document, _)) = self.editors.pair_mut(index) else {
                continue;
            };
            let Some(old) = document.path.clone().filter(|path| path == from || path.starts_with(&inside)) else {
                continue;
            };
            let language = document.language.clone();
            document.path = Some(format!("{to}{}", &old[from.len()..]));
            // The server knows the file by its path.
            self.lsp_closed(&old, language.as_deref());
            self.lsp_open(index);
        }

        self.tree_changed(Some(from), Some((to, is_folder)));
        self.follow_includes((from, to), moved);
        Ok(())
    }

    /// Takes a file or folder away from where it is on disk. Nothing is
    /// deleted for good unless that was asked for.
    pub(crate) fn delete_from_disk(&self, path: &str, how: Deletion) -> Result<(), String> {
        let fs = &self.services.fs;

        match how {
            Deletion::ToTrash => fs.trash(path).map_err(|error| format!("Not deleted: {error}. Delete Permanently works without the {TRASH_NAME}")),
            Deletion::Forever => fs.remove(path).map_err(|error| error.to_string()),
        }
    }

    /// Deletes the selected file or folder and closes its tabs.
    pub fn delete_in_tree(&mut self, how: Deletion) -> Result<String, String> {
        let path = self.tree_entry()?;
        self.delete_from_disk(&path, how)?;
        let inside = format!("{path}/");
        let gone = |ide: &Ide, index: usize| {
            ide.editors.document(index).and_then(|document| document.path.as_ref()).is_some_and(|open| open == &path || open.starts_with(&inside))
        };

        while let Some(index) = (0..self.editors.tabs.len()).find(|index| gone(self, *index)) {
            self.close_tab(index);
        }

        self.tree_changed(Some(&path), None);
        self.tree.selected = parent_of(&path).map(str::to_string);
        Ok(path)
    }

    /// Remembers the selection for Paste and puts its path on the clipboard.
    pub fn copy_in_tree(&mut self) -> Result<String, String> {
        let path = self.tree_selection()?;
        self.services.clipboard.set(&path);
        self.tree.copied = Some(path.clone());
        Ok(path)
    }

    /// Copies the remembered file or folder into the selected folder,
    /// under a new name when one of that name is already there.
    pub fn paste_in_tree(&mut self) -> Result<String, String> {
        let from = self.tree.copied.clone().ok_or("nothing was copied in the Project tree")?;
        let folder = self.tree_folder()?;

        if format!("{folder}/").starts_with(&format!("{from}/")) {
            return Err("a folder cannot be pasted into itself".to_string());
        }

        let fs = self.services.fs.clone();
        let to = free_path(fs.as_ref(), &folder, file_name_of(&from));
        let is_folder = self.is_folder(&from);
        copy_tree(fs.as_ref(), &from, &to).map_err(|error| error.to_string())?;
        self.tree_changed(None, Some((&to, is_folder)));
        Ok(to)
    }

    /// Puts the selection's path on the clipboard, absolute or relative to
    /// the project folder.
    pub fn copy_tree_path(&mut self, relative: bool) -> Result<String, String> {
        let (path, root) = (self.tree_selection()?, self.root()?);
        let text = if relative && path != root { relative_to(&path, &root).to_string() } else { path };
        self.services.clipboard.set(&text);
        Ok(text)
    }

    /// Shows the selected row in the system's file manager.
    pub fn show_selected_in_folder(&self) -> Result<(), String> {
        self.services.system.show_in_folder(&self.tree_selection()?)
    }

    /// Brings the file index in line with a change on disk: `removed` and
    /// everything below it leaves, `added` joins and is shown. Only what
    /// changed is read from disk, never the whole project.
    fn tree_changed(&mut self, removed: Option<&str>, added: Option<(&str, bool)>) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };

        if let Some(path) = removed {
            workspace.index.remove(path);
        }

        if let Some((path, is_folder)) = added {
            let mut entries = vec![ScanEntry { path: path.to_string(), is_dir: is_folder }];

            if is_folder {
                entries.extend(self.services.scanner.scan(path));
            }

            workspace.index.insert_all(&entries);
            let root = workspace.root.clone();
            self.tree.reveal(path, &root);
        }

        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/src/main.rs", "fn main() {}\n").with_file("/w/src/ui/a.rs", "a").with_file("/w/notes.md", "n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/w").unwrap();
        ide
    }

    fn select(ide: &mut Ide, path: &str) {
        ide.tree.selected = Some(path.to_string());
    }

    #[test]
    fn the_file_manager_shows_the_row_or_the_active_file() {
        let mut ide = ide();
        let system = std::sync::Arc::new(crate::services::TestSystem::default());
        ide.services.system = system.clone();
        assert!(ide.show_active_in_folder().is_err());
        select(&mut ide, "/w/src/ui");
        ide.show_selected_in_folder().unwrap();
        ide.open_file("/w/notes.md").unwrap();
        ide.show_active_in_folder().unwrap();
        assert_eq!(*system.revealed.lock().unwrap(), ["/w/src/ui", "/w/notes.md"]);
    }

    #[test]
    fn creates_files_next_to_the_selection_and_opens_them() {
        let mut ide = ide();
        select(&mut ide, "/w/src/main.rs");
        assert_eq!(ide.create_in_tree("util/text.rs", false).unwrap(), "/w/src/util/text.rs");
        assert!(ide.services.fs.exists("/w/src/util/text.rs") && ide.editors.find_path("/w/src/util/text.rs").is_some());
        assert_eq!(ide.tree.selected.as_deref(), Some("/w/src/util/text.rs"));
        select(&mut ide, "/w/src/main.rs");
        assert!(ide.create_in_tree("main.rs", false).unwrap_err().contains("already exists"));
        assert!(ide.create_in_tree("../out.rs", false).is_err() && ide.create_in_tree("  ", false).is_err());
        select(&mut ide, "/w/src");
        assert_eq!(ide.create_in_tree("gen", true).unwrap(), "/w/src/gen");
        assert!(ide.workspace.as_ref().unwrap().index.contains("/w/src/gen"));
    }

    #[test]
    fn renaming_moves_open_editors_along() {
        let mut ide = ide();
        ide.open_file("/w/src/ui/a.rs").unwrap();
        select(&mut ide, "/w/src/ui");
        assert_eq!(ide.rename_in_tree("widgets").unwrap(), "/w/src/widgets");
        assert!(ide.editors.find_path("/w/src/widgets/a.rs").is_some() && !ide.services.fs.exists("/w/src/ui/a.rs"));
        let index = &ide.workspace.as_ref().unwrap().index;
        assert!(index.contains("/w/src/widgets/a.rs") && !index.contains("/w/src/ui") && !index.contains("/w/src/ui/a.rs"));
        select(&mut ide, "/w");
        assert!(ide.rename_in_tree("x").is_err() && ide.delete_in_tree(Deletion::ToTrash).is_err(), "not the project folder");
    }

    #[test]
    fn deleting_closes_the_tabs_below() {
        let mut ide = ide();
        ide.open_file("/w/src/ui/a.rs").unwrap();
        ide.open_file("/w/notes.md").unwrap();
        select(&mut ide, "/w/src");
        assert_eq!(ide.delete_in_tree(Deletion::ToTrash).unwrap(), "/w/src");
        assert!(!ide.services.fs.exists("/w/src/main.rs") && ide.editors.find_path("/w/src/ui/a.rs").is_none());
        assert_eq!((ide.editors.tabs.len(), ide.tree.selected.as_deref()), (1, Some("/w")));
    }

    #[test]
    fn copy_and_paste_duplicate_files_and_folders() {
        let mut ide = ide();
        assert!(ide.paste_in_tree().is_err());
        select(&mut ide, "/w/notes.md");
        ide.copy_in_tree().unwrap();
        assert_eq!(ide.paste_in_tree().unwrap(), "/w/notes copy.md");
        select(&mut ide, "/w/src");
        assert_eq!(ide.paste_in_tree().unwrap(), "/w/src/notes.md");
        select(&mut ide, "/w/src");
        ide.copy_in_tree().unwrap();
        assert!(ide.paste_in_tree().unwrap_err().contains("into itself"));
        select(&mut ide, "/w");
        assert_eq!(ide.paste_in_tree().unwrap(), "/w/src copy");
        assert_eq!(ide.services.fs.read_to_string("/w/src copy/ui/a.rs").unwrap(), "a");
        assert!(ide.workspace.as_ref().unwrap().index.contains("/w/src copy/ui/a.rs"));
        select(&mut ide, "/w/src/main.rs");
        assert_eq!(ide.copy_tree_path(true).unwrap(), "src/main.rs");
        assert_eq!(ide.services.clipboard.get().as_deref(), Some("src/main.rs"));
    }

    #[test]
    fn prompts_start_from_the_selection() {
        let mut ide = ide();
        select(&mut ide, "/w/notes.md");
        ide.prompt_tree(PopupMode::RenamePath).unwrap();
        assert_eq!(ide.popup.as_ref().unwrap().query, "notes.md");
        ide.finish_tree_prompt(PopupMode::RenamePath, "todo.md").unwrap();
        assert_eq!((ide.status.as_str(), &ide.focus), ("Renamed to /w/todo.md", &Focus::Tree));
        ide.finish_tree_prompt(PopupMode::DeletePath, "").unwrap();
        assert!(!ide.services.fs.exists("/w/todo.md"));
        assert_eq!(ide.status, format!("Moved /w/todo.md to the {TRASH_NAME}"));
    }

    #[test]
    fn without_a_trash_a_file_is_only_deleted_when_that_is_asked_for() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.md", "a").without_trash()));
        ide.open_folder("/w").unwrap();
        select(&mut ide, "/w/a.md");
        let refused = ide.finish_tree_prompt(PopupMode::DeletePath, "").unwrap_err();
        assert!(refused.contains("Delete Permanently") && ide.services.fs.exists("/w/a.md"), "{refused}");
        ide.finish_tree_prompt(PopupMode::DeleteForever, "").unwrap();
        assert!(!ide.services.fs.exists("/w/a.md"));
    }
}
