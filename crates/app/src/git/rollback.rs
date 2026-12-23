//! Discarding changes from the Git tool window, after a question.

use crate::ide::{Focus, Ide};
use crate::popup::{Popup, PopupMode};
use aide_vcs::FileState;

/// What rolling files back comes to: files restored from the last
/// commit, and new files taken out of the next commit but kept on disk.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RollbackPlan {
    pub restore: Vec<String>,
    pub unstage: Vec<String>,
}

impl Ide {
    /// The files a Git command without arguments acts on: those of the
    /// selected row of the Git tool window while it has the keyboard,
    /// else the active editor's file. Full paths.
    pub fn vcs_targets(&self) -> Result<Vec<String>, String> {
        let in_window = self.focus == Focus::Panel("git".into()) && self.vcs.ui.tab == super::GitTab::Changes;
        let selected = self.vcs.ui.selected.as_ref().filter(|_| in_window).map(|key| self.git_paths(key)).filter(|paths| !paths.is_empty());
        let active = || self.editors.active_document().and_then(|document| document.path.clone()).map(|path| vec![path]);
        selected.or_else(active).ok_or_else(|| "no file is selected".to_string())
    }

    /// Sorts `paths` by what rolling them back means. Files git does not
    /// know are left alone.
    pub(crate) fn rollback_plan(&self, paths: &[String]) -> Result<RollbackPlan, String> {
        let root = self.vcs.root.clone().unwrap_or_default();
        let entry_of = |path: &String| self.vcs.status.entries.iter().find(|entry| format!("{root}/{}", entry.path) == *path);
        let mut plan = RollbackPlan::default();

        for path in paths {
            match entry_of(path).map(|entry| (entry.staged, entry.unstaged)) {
                Some((FileState::Unchanged, FileState::Untracked)) => {}
                Some((FileState::Added, _)) => plan.unstage.push(path.clone()),
                _ => plan.restore.push(path.clone()),
            }
        }

        match plan == RollbackPlan::default() {
            true => Err("Unversioned files are left as they are; there is nothing else to roll back".to_string()),
            false => Ok(plan),
        }
    }

    /// Asks before discarding the changes of the selected files.
    pub(crate) fn prompt_rollback(&mut self) -> Result<(), String> {
        let paths = self.vcs_targets()?;
        self.rollback_plan(&paths)?;
        self.vcs.ui.rollback = paths;
        self.popup = Some(Popup::new(PopupMode::Rollback));
        self.focus = Focus::Popup;
        self.request_redraw();
        Ok(())
    }

    /// Enter in the question: discards the changes.
    pub(crate) fn finish_rollback(&mut self) -> Result<(), String> {
        let paths = std::mem::take(&mut self.vcs.ui.rollback);
        let count = self.vcs_rollback(&paths)?;
        self.focus = Focus::Panel("git".into());
        self.set_status(if count == 1 { "Rolled back 1 file".to_string() } else { format!("Rolled back {count} files") });
        Ok(())
    }

    /// Discards the uncommitted changes of `paths`; returns how many
    /// files that was.
    pub fn vcs_rollback(&mut self, paths: &[String]) -> Result<usize, String> {
        let plan = self.rollback_plan(paths)?;

        if !plan.unstage.is_empty() {
            let args: Vec<String> = ["reset", "-q", "HEAD", "--"].iter().map(|part| part.to_string()).chain(plan.unstage.iter().cloned()).collect();
            self.git_change(&args)?;
        }

        if !plan.restore.is_empty() {
            self.restore_paths(&plan.restore)?;
        }

        Ok(plan.restore.len() + plan.unstage.len())
    }

    /// Restores files from the last commit; open editors take the text.
    pub(crate) fn restore_paths(&mut self, paths: &[String]) -> Result<String, String> {
        for path in paths {
            self.keep_version(path, crate::local_history::Reason::Git);

            if let Some((document, _)) = self.editors.find_path(path).and_then(|index| self.editors.pair_mut(index)) {
                document.mark_saved();
            }
        }

        let args: Vec<String> = ["checkout", "HEAD", "--"].iter().map(|part| part.to_string()).chain(paths.iter().cloned()).collect();
        self.git_change(&args)
    }
}
