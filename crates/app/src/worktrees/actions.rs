//! Making a worktree for an agent, merging its work and removing it.

use super::{git, Answer, Home};
use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::vcs::run_git;

impl Ide {
    /// The folder where git keeps the project, and the path of the project
    /// folder in it: empty when they are the same.
    fn repository(&self) -> Result<(String, String), String> {
        let root = self.vcs.root.clone().ok_or("worktrees need a git repository, and this folder is not in one")?;
        let inside = self.workspace.as_ref().and_then(|workspace| workspace.root.strip_prefix(root.as_str())).unwrap_or_default().to_string();
        Ok((root, inside))
    }

    fn front_home(&self) -> Result<Home, String> {
        self.agent.home.clone().ok_or_else(|| "the agent in front works in the project folder, not in a worktree".to_string())
    }

    /// Asks for the branch of a new agent.
    pub fn prompt_worktree(&mut self) -> Result<(), String> {
        self.repository()?;
        self.open_git_popup(PopupMode::NewWorktree);
        Ok(())
    }

    /// Makes a worktree for `branch`, or takes the one there is, and
    /// starts an agent in it.
    pub fn new_worktree(&mut self, branch: &str) -> Result<(), String> {
        let branch = branch.trim().to_string();

        if branch.is_empty() || branch.starts_with('-') || branch.contains(char::is_whitespace) {
            return Err("type the name of a branch, such as fix-login".to_string());
        }

        let (root, inside) = self.repository()?;
        self.begin(format!("Making a worktree for {branch}\u{2026}"))?;
        self.in_background(move |processes| Answer::Made(git::make(processes, (&root, &inside), &branch)));
        Ok(())
    }

    fn begin(&mut self, said: String) -> Result<(), String> {
        if std::mem::replace(&mut self.vcs.crew.busy, true) {
            return Err("git is busy with another worktree".to_string());
        }

        self.set_status(said);
        self.request_redraw();
        Ok(())
    }

    fn in_background(&self, work: impl FnOnce(&dyn aide_process::ProcessHost) -> Answer + Send + 'static) {
        let (processes, outbox, waker) = (self.services.processes.clone(), self.vcs.crew.outbox.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(work(processes.as_ref()));
            waker();
        }));
    }

    /// Takes what git did.
    pub(crate) fn drain_worktrees(&mut self) {
        while let Ok(answer) = self.vcs.crew.inbox.try_recv() {
            let result = match answer {
                Answer::Made(made) => made.and_then(|home| {
                    let said = format!("A new agent works in {}", home.folder);
                    self.join_agent(home).map(|()| said)
                }),
                Answer::Removed(home, removed) => removed.inspect(|_| self.forget_worktree(&home)),
            };
            self.vcs.crew.busy = false;
            self.vcs.crew.done += 1;
            self.vcs.crew.error = result.as_ref().err().cloned();
            self.set_status(result.unwrap_or_else(|error| format!("The worktree: {error}")));
            self.request_redraw();
        }
    }

    /// Opens the worktree of the agent in front as a project of its own.
    pub fn open_worktree(&mut self) -> Result<(), String> {
        let folder = self.front_home()?.folder;
        self.trust_copy(&folder);
        self.open_project(&folder).map(|_| ())
    }

    /// Whether the worktree holds changes that are not committed.
    fn has_uncommitted(&self, home: &Home) -> Result<bool, String> {
        let status = run_git(self.services.processes.as_ref(), &home.top, &["status".to_string(), "--porcelain".to_string()])?;
        Ok(!status.trim().is_empty())
    }

    /// Merges the branch of the agent in front, after asking for the
    /// message of a commit when it has changes that are not in one.
    pub fn prompt_merge_worktree(&mut self) -> Result<(), String> {
        let home = self.front_home()?;

        if self.has_uncommitted(&home)? {
            self.open_git_popup(PopupMode::MergeWorktree);
            return Ok(());
        }

        self.merge_worktree(None)
    }

    /// Commits what the worktree holds when there is a message, and merges
    /// its branch into the branch of the project folder.
    pub fn merge_worktree(&mut self, message: Option<&str>) -> Result<(), String> {
        let (home, (root, _)) = (self.front_home()?, self.repository()?);
        let message = message.map(|message| message.trim().to_string());

        if message.as_ref().is_some_and(String::is_empty) {
            return Err("the changes of the worktree need a commit message".to_string());
        }

        if message.is_none() && self.has_uncommitted(&home)? {
            return Err("the worktree has changes that are not committed: give a message to commit them with".to_string());
        }

        let folders = vec![root.clone(), home.top.clone()];
        self.start_git_job(&format!("Merge {}", home.branch), folders, move |processes| git::merge(processes, (&root, &home), message.as_deref()))
    }

    pub fn prompt_remove_worktree(&mut self) -> Result<(), String> {
        self.front_home()?;
        self.open_git_popup(PopupMode::RemoveWorktree);
        Ok(())
    }

    /// The first open file below `folder` with changes that are not saved.
    fn unsaved_below(&self, folder: &str) -> Option<String> {
        let inside = format!("{folder}/");
        let open = (0..self.editors.tabs.len()).filter_map(|index| self.editors.document(index));
        open.filter(|document| document.buffer().is_dirty()).filter_map(|document| document.path.clone()).find(|path| path.starts_with(&inside))
    }

    /// Stops the agent in front and removes its worktree. Git refuses
    /// that while there are changes that are not committed.
    pub fn remove_worktree(&mut self) -> Result<(), String> {
        let (home, (root, _)) = (self.front_home()?, self.repository()?);

        if let Some(path) = self.unsaved_below(&home.top) {
            return Err(format!("{path} has unsaved changes; save it or close it first"));
        }

        if self.has_uncommitted(&home)? {
            return Err(format!("{} has changes that are not committed: merge them, commit them or undo them first", home.branch));
        }

        self.begin(format!("Removing the worktree of {}\u{2026}", home.branch))?;
        // A program that runs in the folder keeps it from being removed.
        self.stop_agent();
        self.in_background(move |processes| {
            let removed = git::remove(processes, (&root, &home));
            Answer::Removed(home, removed)
        });
        Ok(())
    }

    /// The worktree is gone: so are its agent and its tabs.
    fn forget_worktree(&mut self, home: &Home) {
        if self.agent.home.as_ref() == Some(home) {
            // The agent of the project folder is always there.
            let _ = self.switch_agent(0);
        }

        self.vcs.crew.parked.retain(|agent| agent.home.as_ref() != Some(home));
        self.forget_file(&home.top);
        self.vcs_refresh();
    }
}
