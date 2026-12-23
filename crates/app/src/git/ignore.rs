//! Adding unversioned files and folders to the `.gitignore` of the
//! repository.

use crate::ide::Ide;
use crate::local_history::Reason;
use aide_text::Edit;
use aide_vcs::{ignore_addition, ignore_line, paths_of, ChangeNode, ChangeRow, FileState};

const FILE: &str = ".gitignore";

/// The path of a file or folder git does not know, from the root of the
/// repository; a folder ends in a slash. `None` for every other row.
pub(crate) fn unversioned_path(row: &ChangeRow) -> Option<&str> {
    match row.node {
        ChangeNode::File => row.key.strip_prefix("file:").filter(|_| row.state == Some(FileState::Untracked)),
        ChangeNode::Folder => row.key.strip_prefix("dir:unversioned:"),
        ChangeNode::Group => None,
    }
}

impl Ide {
    /// Ignores the file or folder selected in the Git tool window.
    pub(crate) fn ignore_selected(&mut self) -> Result<String, String> {
        let row = self.selected_git_row().ok_or("select an unversioned file or folder in the Git tool window first")?;
        let path = unversioned_path(&row).ok_or("Only unversioned files and folders can be ignored: Git keeps following the files it already knows")?;
        self.ignore_path(path)
    }

    /// Adds `path`, given from the root of the repository and ending in a
    /// slash for a folder, to `.gitignore`. Returns the line for it.
    pub fn ignore_path(&mut self, path: &str) -> Result<String, String> {
        let root = self.vcs.root.clone().ok_or("this folder is not in a git repository")?;
        let key = if path.ends_with('/') { format!("dir:unversioned:{path}") } else { format!("file:{path}") };
        let known = |found: &String| self.vcs.status.entries.iter().any(|entry| entry.path == *found && entry.unstaged == FileState::Untracked);

        if !paths_of(&self.vcs.status.entries, &key).iter().any(known) {
            return Err(format!("{path} is not unversioned: Git keeps following the files it already knows"));
        }

        let line = ignore_line(path);
        self.append_ignored(&format!("{root}/{FILE}"), &line)?;

        if let Some(workspace) = &mut self.workspace {
            // The repository may begin above the open folder.
            if root.starts_with(&workspace.root) {
                workspace.index.insert(&format!("{root}/{FILE}"), false);
            }

            workspace.index.remove(format!("{root}/{path}").trim_end_matches('/'));
        }

        self.vcs_refresh();
        self.set_status(format!("Added {line} to {FILE}"));
        Ok(line)
    }

    /// Puts `line` at the end of the file, through its tab when it is open.
    fn append_ignored(&mut self, file: &str, line: &str) -> Result<(), String> {
        let failed = |error: &dyn std::fmt::Display| format!("{FILE} was not changed: {error}");

        if let Some(index) = self.editors.find_path(file) {
            let rope = self.editors.document(index).ok_or("the tab is gone")?.rope();
            let end = rope.len_chars();

            if let Some(added) = ignore_addition(&rope.to_string(), line) {
                self.apply_edits_to_tab(index, vec![Edit::new(end, end, &added)]).map_err(|error| failed(&error))?;
            }

            return self.save_tab(index).map_err(|error| failed(&error));
        }

        let exists = self.services.fs.stat(file).is_ok();
        let (text, encoding) = if exists { self.read_file(file).map_err(|error| failed(&error))? } else { Default::default() };

        if let Some(added) = ignore_addition(&text, line) {
            let (bytes, _) = encoding.encode_or_utf8(&(text + &added));
            self.keep_version(file, Reason::Saved);
            self.services.fs.write(file, &bytes).map_err(|error| failed(&error))?;
        }

        Ok(())
    }
}
