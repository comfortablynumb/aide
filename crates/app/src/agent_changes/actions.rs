//! Keeping and undoing what the agent changed.

use super::baseline::{Baseline, Place};
use crate::fileops::Deletion;
use crate::git::GitTab;
use crate::ide::{Focus, Ide};
use crate::local_history::Reason;
use crate::popup::{Popup, PopupMode};
use crate::util::count_of;
use aide_vcs::{diff_rows, Change, FileState, Versions};

/// A change of the diff that is shown, with the texts it is between.
struct Shown {
    path: String,
    before: String,
    disk: String,
    change: Change,
}

impl Shown {
    fn versions(&self) -> Versions<'_> {
        Versions { head: &self.before, index: &self.before, disk: &self.disk }
    }
}

impl Ide {
    /// Shows the changes of the agent in the Git tool window.
    pub fn show_agent_changes(&mut self) {
        self.agent.changes.stale = true;
        self.dock.show("git");
        self.show_git_tab(GitTab::Agent);
        self.request_redraw();
    }

    fn changes_place(&self) -> Result<Place, String> {
        self.agent.changes.place.clone().ok_or_else(|| "the agent was not started in a git repository yet".to_string())
    }

    /// Git with the baseline, right now.
    fn with_baseline<T>(&self, work: impl FnOnce(&Baseline, &Place) -> Result<T, String>) -> Result<T, String> {
        let place = self.changes_place()?;
        work(&Baseline { processes: self.services.processes.as_ref(), fs: self.services.fs.as_ref() }, &place)
    }

    fn agent_state_of(&self, path: &str) -> Option<FileState> {
        self.agent.changes.entries.iter().find(|entry| entry.path == path).map(|entry| entry.unstaged)
    }

    /// The files of the selected row, from the top folder.
    fn selected_agent_files(&self) -> Result<Vec<String>, String> {
        let selected = self.vcs.ui.selected.as_ref().filter(|_| self.vcs.ui.tab == GitTab::Agent);
        let files = selected.map(|key| aide_vcs::paths_of(&self.agent.changes.entries, key)).unwrap_or_default();

        if files.is_empty() {
            Err("select a file in the Agent tab of the Git window first".to_string())
        } else {
            Ok(files)
        }
    }

    fn all_agent_files(&self) -> Result<Vec<String>, String> {
        let files: Vec<String> = self.agent.changes.entries.iter().map(|entry| entry.path.clone()).collect();

        if files.is_empty() {
            Err("the agent changed no file since".to_string())
        } else {
            Ok(files)
        }
    }

    /// Takes files off the list; they stay as they are.
    fn keep_agent_files(&mut self, files: &[String]) -> Result<usize, String> {
        self.with_baseline(|baseline, place| baseline.keep(place, files))?;
        self.agent.changes.entries.retain(|entry| !files.contains(&entry.path));
        self.agent.changes.stale = true;
        self.set_status(format!("Kept the agent's changes to {}", count_of(files.len(), "file", "s")));
        self.keep_git_selection();
        Ok(files.len())
    }

    pub fn keep_selected_agent_files(&mut self) -> Result<usize, String> {
        let files = self.selected_agent_files()?;
        self.keep_agent_files(&files)
    }

    pub fn keep_all_agent_files(&mut self) -> Result<usize, String> {
        let files = self.all_agent_files()?;
        self.keep_agent_files(&files)
    }

    /// Asks before undoing the changes to the selected files, or to all.
    pub fn prompt_undo_agent_changes(&mut self, all: bool) -> Result<(), String> {
        self.agent.changes.undoing = if all { self.all_agent_files()? } else { self.selected_agent_files()? };
        self.popup = Some(Popup::new(PopupMode::UndoAgentChanges));
        self.focus = Focus::Popup;
        self.request_redraw();
        Ok(())
    }

    /// Enter in the question.
    pub(crate) fn finish_undo_agent_changes(&mut self) -> Result<(), String> {
        let files = std::mem::take(&mut self.agent.changes.undoing);
        self.focus = Focus::Panel("git".into());
        self.undo_agent_files(&files).map(|_| ())
    }

    /// An open tab of a file that was changed on disk takes its text.
    fn reload_open(&mut self, path: &str) {
        if let Some(tab) = self.editors.find_path(path) {
            self.reload_tab(tab);
        }
    }

    fn refuse_unsaved(&self, paths: &[String]) -> Result<(), String> {
        let unsaved =
            |path: &&String| self.editors.find_path(path).and_then(|tab| self.editors.document(tab)).is_some_and(|document| document.buffer().is_dirty());
        paths.iter().find(unsaved).map_or(Ok(()), |path| Err(format!("{path} has unsaved changes; save it first")))
    }

    /// Gives files the text they had before the agent; the ones it made
    /// go to the trash. What they hold now stays in the local history.
    pub fn undo_agent_files(&mut self, files: &[String]) -> Result<usize, String> {
        let root = self.changes_place()?.root;
        let on_disk = |path: &String| format!("{root}/{path}");
        self.refuse_unsaved(&files.iter().map(on_disk).collect::<Vec<_>>())?;
        let (made, changed): (Vec<String>, Vec<String>) = files.iter().cloned().partition(|path| self.agent_state_of(path) == Some(FileState::Added));

        for path in changed.iter().map(on_disk) {
            self.keep_version(&path, Reason::Git);
        }

        if !changed.is_empty() {
            self.with_baseline(|baseline, place| baseline.restore(place, &changed))?;
            changed.iter().map(on_disk).for_each(|path| self.reload_open(&path));
        }

        for path in made.iter().map(on_disk) {
            self.delete_from_disk(&path, Deletion::ToTrash)?;
            self.forget_file(&path);
        }

        self.agent.changes.stale = true;
        self.set_status(format!("Undid the agent's changes to {}", count_of(files.len(), "file", "s")));
        self.vcs_refresh();
        Ok(files.len())
    }

    /// The change `index` of the diff, provided the file is still as it
    /// was when it was compared.
    fn shown_agent_change(&mut self, index: usize) -> Result<Shown, String> {
        let diff = &self.vcs.ui.diff;
        let (path, change) = diff.path.clone().zip(diff.changes.get(index).cloned()).ok_or("there is no such change")?;
        let on_disk = format!("{}/{path}", self.changes_place()?.root);
        let made = self.agent_state_of(&path) == Some(FileState::Added);
        let before = if made { String::new() } else { self.with_baseline(|baseline, place| baseline.text(place, &path))? };
        let disk = self.services.fs.read(&on_disk).unwrap_or_default();
        let disk = String::from_utf8(disk).map_err(|_| "This file is not UTF-8 text: keep or undo it as a whole")?;

        if before.contains('\u{FFFD}') || diff_rows(&before, &disk, self.diff_context()) != self.vcs.ui.diff.rows {
            (self.vcs.ui.stale, self.agent.changes.stale) = (true, true);
            return Err("The file has changed since; look at the change again".to_string());
        }

        Ok(Shown { path, before, disk, change })
    }

    /// Whether a change is all there is to a file that was made or deleted.
    fn is_whole_file(&self, path: &str) -> bool {
        matches!(self.agent_state_of(path), Some(FileState::Added | FileState::Deleted))
    }

    /// The Keep button of a change.
    pub(crate) fn keep_agent_change(&mut self, index: usize) -> Result<(), String> {
        let shown = self.shown_agent_change(index)?;

        if self.is_whole_file(&shown.path) {
            return self.keep_agent_files(&[shown.path]).map(|_| ());
        }

        self.with_baseline(|baseline, place| baseline.set_text(place, &shown.path, shown.versions().index_with(&shown.change, true)))?;
        (self.agent.changes.stale, self.vcs.ui.stale) = (true, true);
        self.set_status(format!("Kept one change of {}", shown.path));
        Ok(())
    }

    /// The Undo button of a change.
    pub(crate) fn undo_agent_change(&mut self, index: usize) -> Result<(), String> {
        let shown = self.shown_agent_change(index)?;

        if self.is_whole_file(&shown.path) {
            return self.undo_agent_files(&[shown.path]).map(|_| ());
        }

        let path = format!("{}/{}", self.changes_place()?.root, shown.path);
        self.refuse_unsaved(std::slice::from_ref(&path))?;
        self.keep_version(&path, Reason::Git);
        self.services.fs.write(&path, shown.versions().disk_without(&shown.change).as_bytes()).map_err(|error| error.to_string())?;
        self.reload_open(&path);
        (self.agent.changes.stale, self.vcs.ui.stale) = (true, true);
        self.set_status(format!("Undid one change of {}", shown.path));
        self.vcs_refresh();
        Ok(())
    }
}
