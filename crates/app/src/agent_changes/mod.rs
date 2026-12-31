//! Everything the agent changed since it was looked at last, in the
//! Agent tab of the Git tool window: each change is kept or undone. What
//! the user and git change meanwhile is not listed.

mod actions;
mod baseline;
#[cfg(test)]
mod tests;

use crate::ide::Ide;
use aide_vcs::StatusEntry;
use aide_workspace::FileSystem;
use baseline::{Aside, Baseline, Place};
use std::sync::mpsc::{channel, Receiver, Sender};

/// A program in a terminal does not say when it is done: the files are
/// compared once it wrote nothing for this long.
const QUIET_MS: u64 = 2000;

enum Answer {
    Taken(Result<Place, String>),
    Listed(Result<Vec<StatusEntry>, String>),
}

pub struct AgentChanges {
    place: Option<Place>,
    entries: Vec<StatusEntry>,
    aside: Aside,
    /// Files may have changed since they were compared.
    pub(crate) stale: bool,
    /// The file being saved holds what the agent wrote.
    pub(crate) agent_writes: bool,
    /// When a program that writes to its terminal is looked at.
    due_ms: Option<u64>,
    /// Git works on the baseline in the background.
    busy: bool,
    /// Why the changes cannot be listed.
    error: Option<String>,
    /// Files a question about undoing is open for.
    undoing: Vec<String>,
    /// Comparisons that ended; tools wait for it to change.
    pub done: u64,
    inbox: Receiver<Answer>,
    outbox: Sender<Answer>,
}

impl Default for AgentChanges {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            place: None,
            entries: Vec::new(),
            aside: Aside::default(),
            stale: false,
            agent_writes: false,
            due_ms: None,
            busy: false,
            error: None,
            undoing: Vec::new(),
            done: 0,
            inbox,
            outbox,
        }
    }
}

impl AgentChanges {
    /// Files the agent changed.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_watching(&self) -> bool {
        self.place.is_some()
    }

    /// Whether an answer about the files is still to come.
    pub fn is_pending(&self) -> bool {
        self.busy || self.stale
    }

    /// The files, and the folder their paths start at.
    pub(crate) fn listing(&self) -> Option<(&str, &[StatusEntry])> {
        Some((&self.place.as_ref()?.root, &self.entries))
    }

    /// What the list says when nothing is in it.
    pub(crate) fn empty_text(&self) -> &'static str {
        match (&self.place, &self.error) {
            (_, Some(_)) => "The changes cannot be listed: see the status bar",
            (Some(_), None) => "Nothing to look at: the agent changed no file since",
            (None, None) => "What the agent changes is listed here once it is started",
        }
    }

    /// A path of the disk from the top folder the changes are listed from.
    fn inside(&self, path: &str) -> Option<String> {
        path.strip_prefix(self.place.as_ref()?.root.as_str())?.strip_prefix('/').map(str::to_string)
    }

    fn note_edit(&mut self, path: &str, fs: &dyn FileSystem) {
        let Some(inside) = self.inside(path).filter(|_| !self.agent_writes) else {
            return;
        };
        let before = || fs.read(path).ok().and_then(|bytes| String::from_utf8(bytes).ok());
        self.aside.edited.entry(inside).or_insert_with(before);
        self.stale = true;
    }

    fn note_move(&mut self, path: &str) {
        if let Some(inside) = self.inside(path) {
            self.aside.moved.insert(inside);
            self.stale = true;
        }
    }

    /// Git changed the files of `folders` for the user.
    pub(crate) fn note_git(&mut self, folders: &[String]) {
        if self.place.as_ref().is_some_and(|place| folders.contains(&place.root)) {
            self.aside.git.get_or_insert_with(|| crate::worktrees::listed_paths(&self.entries));
            self.stale = true;
        }
    }

    pub(crate) fn look_later(&mut self, now: u64) {
        self.due_ms = Some(now + QUIET_MS);
    }
}

/// Whether a git command gives files another text.
pub(crate) fn changes_files(args: &[String]) -> bool {
    !matches!(args.first().map(String::as_str), Some("add" | "reset" | "tag" | "push" | "fetch"))
}

impl Ide {
    /// Remembers the files as they are before the agent starts. Changes
    /// that were not looked at yet stay listed.
    pub(crate) fn watch_agent_changes(&mut self) {
        let changes = &self.agent.changes;

        if changes.busy || (changes.place.is_some() && (!changes.entries.is_empty() || changes.stale)) {
            return;
        }

        let Some(folder) = self.agent_home().filter(|_| self.services.processes.find_program("git").is_some()) else {
            return;
        };
        self.agent.changes.busy = true;
        self.on_baseline(move |baseline| Answer::Taken(baseline.take(&folder)));
    }

    /// What the diff of the Git window compares with, unless that is the
    /// last commit.
    pub(crate) fn compared_index(&self) -> Option<String> {
        let place = self.agent.changes.place.as_ref().filter(|_| self.vcs.ui.tab == crate::git::GitTab::Agent)?;
        Some(place.index.clone())
    }

    /// Runs `work` in the background.
    fn on_baseline(&self, work: impl FnOnce(&Baseline) -> Answer + Send + 'static) {
        let (processes, fs) = (self.services.processes.clone(), self.services.fs.clone());
        let (outbox, waker) = (self.agent.changes.outbox.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(work(&Baseline { processes: processes.as_ref(), fs: fs.as_ref() }));
            waker();
        }));
    }

    /// Called right before AIDE writes a file for the user: that change
    /// is not an agent's.
    pub(crate) fn note_user_edit(&mut self, path: &str) {
        let fs = self.services.fs.clone();
        self.agents_mut().for_each(|agent| agent.changes.note_edit(path, fs.as_ref()));
    }

    /// The user created, moved or deleted a file or a folder.
    pub(crate) fn note_user_move(&mut self, path: &str) {
        self.agents_mut().for_each(|agent| agent.changes.note_move(path));
    }

    /// Git ran a command for the user in the repository.
    pub(crate) fn note_git_command(&mut self, args: &[String]) {
        if let Some(root) = self.vcs.root.clone().filter(|_| changes_files(args)) {
            self.note_for_agents(&[root]);
        }
    }

    /// How long until the files of an agent are compared.
    pub(crate) fn agent_changes_wait(&self) -> Option<u64> {
        let due = self.agents().filter_map(|agent| agent.changes.due_ms).min()?;
        Some(due.saturating_sub(self.services.clock.now_ms()))
    }

    /// Compares the files again when that is due, and takes the answers.
    pub(crate) fn drain_agent_changes(&mut self) {
        while let Ok(answer) = self.agent.changes.inbox.try_recv() {
            self.take_changes(answer);
        }

        if self.agent.changes.due_ms.is_some_and(|due| due <= self.services.clock.now_ms()) {
            (self.agent.changes.due_ms, self.agent.changes.stale) = (None, true);
        }

        let changes = &mut self.agent.changes;

        if changes.stale && !changes.busy {
            changes.stale = false;

            if let Some(place) = changes.place.clone() {
                changes.busy = true;
                let aside = std::mem::take(&mut changes.aside);
                self.on_baseline(move |baseline| Answer::Listed(baseline.changes(&place, &aside)));
            }
        }
    }

    fn take_changes(&mut self, answer: Answer) {
        let changes = &mut self.agent.changes;
        changes.busy = false;
        changes.done += 1;

        let error = match answer {
            Answer::Taken(Ok(place)) => {
                (changes.place, changes.stale) = (Some(place), true);
                changes.entries.clear();
                None
            }
            Answer::Listed(Ok(entries)) => {
                changes.entries = entries;
                None
            }
            Answer::Taken(Err(error)) | Answer::Listed(Err(error)) => Some(error),
        };

        if let Some(error) = &error {
            self.set_status(format!("The agent's changes cannot be listed: {error}"));
        }

        self.agent.changes.error = error;

        if self.vcs.ui.tab == crate::git::GitTab::Agent && self.agent_is_in_front() {
            self.keep_git_selection();
        }

        self.request_redraw();
    }
}
