//! Reads what the Git tool window shows, off the UI thread: the diff of
//! the selected file, the commits, and what one commit changed.

use super::{FileDiff, GitTab, CONTEXT};
use crate::ide::Ide;
use crate::panels::PanelLine;
use crate::vcs::{diff_line, run_git};
use aide_process::{CommandSpec, ProcessHost};
use aide_vcs::{changes, diff_rows, parse_log, side_by_side, side_starts, Commit, DiffRow, FileState, LineKind, StatusEntry, Versions};
use aide_workspace::FileSystem;
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Files above this size are not compared line by line.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const LOG_LIMIT: usize = 300;

pub(crate) enum Loaded {
    Diff(u64, FileDiff),
    Commits(Vec<Commit>),
    Commit(u64, Vec<PanelLine>),
    /// A command that changes the repository ended.
    Job(Result<String, String>),
    /// An agent wrote a commit message.
    Draft(u64, Result<String, String>),
    /// GitHub told about a branch.
    GitHub(Box<crate::github::Answer>),
    /// The log of a check.
    JobLog(crate::github::JobLog),
    /// What a pull request can start from.
    Pull(Box<crate::github::PullAnswer>),
    /// A question for the agent of this number.
    Question(usize, Result<String, String>),
}

/// The channel the answers come back through; an answer is used only
/// when it is the latest one asked for.
pub(crate) struct Loads {
    wanted: u64,
    inbox: Receiver<Loaded>,
    outbox: Sender<Loaded>,
}

impl Default for Loads {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { wanted: 0, inbox, outbox }
    }
}

/// How the diff of a file is read.
pub(crate) struct DiffRequest {
    /// Top folder of the repository.
    root: String,
    pub path: String,
    /// The name the file had in the last commit.
    old_path: String,
    context: Option<usize>,
    /// Put the two versions beside each other.
    sides: bool,
    /// States of the index and of the disk, when changes can be staged
    /// one by one.
    parts: Option<(FileState, FileState)>,
    /// The index to compare with instead of the last commit.
    index: Option<String>,
}

impl DiffRequest {
    /// Runs git on the text the file is compared with.
    fn git(&self, processes: &dyn ProcessHost, command: [&str; 2]) -> Result<String, String> {
        let object = format!("{}:{}", if self.index.is_some() { "" } else { "HEAD" }, self.old_path);
        let mut spec = CommandSpec::new("git").args([command[0], command[1], &object]).cwd(&self.root);
        spec.env.extend(self.index.iter().map(|index| ("GIT_INDEX_FILE".to_string(), index.clone())));
        let captured = processes.capture(&spec).map_err(|error| error.to_string())?;

        if captured.success() {
            Ok(captured.stdout)
        } else {
            Err(captured.stderr)
        }
    }
}

const TOO_LARGE: &str = "The file is too large to compare here";

/// The bytes as text to compare, or why they are not compared.
fn text_of(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_BYTES {
        return Err(TOO_LARGE.to_string());
    }

    if bytes.contains(&0) {
        return Err("Binary file".to_string());
    }

    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// The file on disk and the one it is compared with as texts; a file
/// missing on either side counts as empty. Sizes are asked for first, so
/// that a large file is not read at all.
fn texts_of(processes: &dyn ProcessHost, fs: &dyn FileSystem, request: &DiffRequest) -> Result<(String, String), String> {
    let on_disk = format!("{}/{}", request.root, request.path);
    let git = |command: [&str; 2]| request.git(processes, command);
    let old_size = git(["cat-file", "-s"]).ok().and_then(|size| size.trim().parse::<usize>().ok()).unwrap_or(0);

    if fs.stat(&on_disk).is_ok_and(|stat| stat.len as usize > MAX_BYTES) || old_size > MAX_BYTES {
        return Err(TOO_LARGE.to_string());
    }

    let new = text_of(&fs.read(&on_disk).unwrap_or_default())?;
    let old = text_of(git(["show", "--no-color"]).unwrap_or_default().as_bytes())?;
    Ok((old, new))
}

/// Which changes go into the next commit. The index is only read when it
/// is neither the last commit nor the file on disk.
fn staged_of(processes: &dyn ProcessHost, request: &DiffRequest, (old, new): (&str, &str), count: usize) -> Vec<bool> {
    match request.parts {
        None => Vec::new(),
        Some((FileState::Unchanged, _)) => vec![false; count],
        Some((_, FileState::Unchanged)) => vec![true; count],
        Some(_) => {
            let args = ["show".to_string(), "--no-color".to_string(), format!(":{}", request.path)];
            let index = run_git(processes, &request.root, &args).unwrap_or_default();
            Versions { head: old, index: &index, disk: new }.staged()
        }
    }
}

/// The rows at which a group of changed lines starts.
pub(super) fn starts_of(rows: &[DiffRow]) -> Vec<usize> {
    let changed = |index: usize| matches!(rows[index].kind, LineKind::Added | LineKind::Removed);
    (0..rows.len()).filter(|index| changed(*index) && (*index == 0 || !changed(index - 1))).collect()
}

/// Compares the file in the last commit with the one on disk.
pub(crate) fn load_diff(processes: &dyn ProcessHost, fs: &dyn FileSystem, request: &DiffRequest) -> FileDiff {
    let path = Some(request.path.clone());

    match texts_of(processes, fs, request) {
        Err(note) => FileDiff { path, note: Some(note), ..FileDiff::default() },
        Ok((old, new)) => {
            let rows = diff_rows(&old, &new, request.context);
            let count = |kind: LineKind| rows.iter().filter(|row| row.kind == kind).count();
            let note = rows.is_empty().then(|| "The text of the file is the same as before".to_string());
            let sides = if request.sides { side_by_side(&rows) } else { Vec::new() };
            let starts = if request.sides { side_starts(&sides) } else { starts_of(&rows) };
            let changes = changes(&old, &new);
            let staged = staged_of(processes, request, (&old, &new), changes.len());
            FileDiff { path, added: count(LineKind::Added), removed: count(LineKind::Removed), note, rows, sides, changes, starts, staged }
        }
    }
}

fn load_commit(processes: &dyn ProcessHost, root: &str, hash: &str) -> Vec<PanelLine> {
    let args = ["show", "--no-color", "--stat", "--patch", "--format=fuller", hash].map(str::to_string);

    match run_git(processes, root, &args) {
        Ok(text) => text.lines().map(diff_line).collect(),
        Err(message) => vec![diff_line(&message)],
    }
}

impl Ide {
    /// Runs `work` in the background; its answer is taken in
    /// [`Ide::drain_git`].
    pub(crate) fn spawn_git_load(&mut self, work: impl FnOnce(&dyn ProcessHost, &dyn FileSystem) -> Loaded + Send + 'static) {
        let (processes, fs) = (self.services.processes.clone(), self.services.fs.clone());
        let (outbox, waker) = (self.vcs.ui.loads.outbox.clone(), self.waker.clone());
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(work(processes.as_ref(), fs.as_ref()));
            waker();
        }));
    }

    fn next_git_load(&mut self) -> u64 {
        self.vcs.ui.loads.wanted += 1;
        self.vcs.ui.loads.wanted
    }

    /// How to read the diff of the selected file as the window shows it.
    fn diff_request(&self) -> Option<DiffRequest> {
        let (_, entries) = self.git_listing()?;
        let path = self.vcs.ui.selected.as_deref()?.strip_prefix("file:")?;
        let entry = entries.iter().find(|entry| entry.path == path)?;
        let parts = (self.compared_index().is_none() && super::partial::has_parts(entry)).then_some((entry.staged, entry.unstaged));
        let plain = self.diff_requests(&format!("file:{path}")).pop()?;
        Some(DiffRequest { context: self.diff_context(), sides: self.git_side_by_side(), parts, ..plain })
    }

    /// How to read what changed in the files of the row `key` of the tree.
    pub(crate) fn diff_requests(&self, key: &str) -> Vec<DiffRequest> {
        let Some((root, entries)) = self.git_listing() else {
            return Vec::new();
        };
        let paths: HashSet<String> = aide_vcs::paths_of(entries, key).into_iter().collect();
        let request = |entry: &StatusEntry| DiffRequest {
            root: root.to_string(),
            path: entry.path.clone(),
            old_path: entry.renamed_from.clone().unwrap_or_else(|| entry.path.clone()),
            context: Some(CONTEXT),
            sides: false,
            parts: None,
            index: self.compared_index(),
        };
        entries.iter().filter(|entry| paths.contains(&entry.path)).map(request).collect()
    }

    /// Unchanged lines around each change in the diff; `None` is all.
    pub(crate) fn diff_context(&self) -> Option<usize> {
        (!self.vcs.ui.whole_file).then_some(CONTEXT)
    }

    /// Whether the diff has the two versions beside each other.
    pub(crate) fn git_side_by_side(&self) -> bool {
        self.settings.user.git.side_by_side.unwrap_or(false)
    }

    /// Changes between one column and two; it is kept for the next time.
    pub fn toggle_git_sides(&mut self) -> Result<bool, String> {
        let on = !self.git_side_by_side();
        self.settings.user.git.side_by_side = Some(on);
        let ui = &mut self.vcs.ui;
        (ui.content_scroll, ui.content_column, ui.stale) = (0, 0, true);
        self.request_redraw();
        self.save_user_settings()?;
        Ok(on)
    }

    /// Reads the diff of the selected file again; nothing is shown when
    /// the selection is not a file.
    pub(crate) fn load_git_diff(&mut self) {
        self.vcs.ui.stale = false;
        let wanted = self.next_git_load();
        let Some(request) = self.diff_request() else {
            self.vcs.ui.diff = FileDiff::default();
            return;
        };

        if self.vcs.ui.diff.path.as_ref() != Some(&request.path) {
            self.vcs.ui.diff = FileDiff { path: Some(request.path.clone()), note: Some("Reading the file\u{2026}".to_string()), ..FileDiff::default() };
        }

        self.spawn_git_load(move |processes, fs| Loaded::Diff(wanted, load_diff(processes, fs, &request)));
    }

    /// Reads the latest commits.
    pub(crate) fn load_git_log(&mut self) {
        self.vcs.ui.log.asked = true;

        if let Some(root) = self.vcs.root.clone() {
            let args = self.vcs.ui.log.of.args(LOG_LIMIT);
            self.spawn_git_load(move |processes, _| Loaded::Commits(parse_log(&run_git(processes, &root, &args).unwrap_or_default())));
        }
    }

    /// Reads what the selected commit changed.
    pub(crate) fn load_git_commit(&mut self) {
        let Some((root, hash)) = self.vcs.root.clone().zip(self.selected_commit().map(|commit| commit.hash.clone())) else {
            self.vcs.ui.log.lines.clear();
            return;
        };
        let wanted = self.next_git_load();
        self.spawn_git_load(move |processes, _| Loaded::Commit(wanted, load_commit(processes, &root, &hash)));
    }

    /// Reads what the window shows when that is out of date; nothing
    /// while the window is hidden.
    pub(crate) fn sync_git(&mut self) {
        let shown = self.dock.area(aide_ui::DockSide::Bottom).visible() == Some("git");
        self.sync_github(shown && self.vcs.ui.tab == GitTab::GitHub);

        if !shown {
            return;
        }

        match self.vcs.ui.tab {
            GitTab::Changes | GitTab::Agent if self.vcs.ui.stale => self.load_git_diff(),
            GitTab::Log if !self.vcs.ui.log.asked => self.load_git_log(),
            _ => {}
        }
    }

    /// Takes what the background read.
    pub(crate) fn drain_git(&mut self) {
        self.github_tick();
        self.sync_git();

        while let Ok(loaded) = self.vcs.ui.loads.inbox.try_recv() {
            self.take_loaded(loaded);
            self.request_redraw();
        }
    }

    fn take_loaded(&mut self, loaded: Loaded) {
        let wanted = self.vcs.ui.loads.wanted;

        match loaded {
            Loaded::Diff(asked, diff) if asked == wanted => self.vcs.ui.diff = diff,
            Loaded::Commit(asked, lines) if asked == wanted => {
                self.vcs.ui.log.lines = lines;
                self.leave_git_text(GitTab::Log);
            }
            Loaded::Commits(commits) => {
                let log = &mut self.vcs.ui.log;
                log.selected = log.selected.min(commits.len().saturating_sub(1));
                log.commits = commits;
                log.read = true;
                self.load_git_commit();
            }
            Loaded::Job(result) => self.finish_git(result),
            Loaded::Draft(asked, result) => self.finish_draft(asked, result),
            Loaded::GitHub(answer) => self.take_github(*answer),
            Loaded::JobLog(log) => self.take_job_log(log),
            Loaded::Pull(answer) => self.take_pull_plan(*answer),
            Loaded::Question(agent, question) => self.take_question(agent, question),
            Loaded::Diff(..) | Loaded::Commit(..) => {}
        }
    }
}
