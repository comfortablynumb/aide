//! Version control with git: status, change marks in the gutter and the
//! Git tool window.

use crate::ide::{Focus, Ide};
use crate::panels::{PanelLine, Tone};
use crate::run::Location;
use aide_process::{CommandSpec, ProcessHost};
use aide_vcs::{diff_args, parse_marks, parse_status, DiffTarget, FileState, LineMark, Operation, Status, StatusEntry, STATUS_ARGS};
use aide_workspace::FileSystem;
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};

/// What the Git tool window shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GitView {
    /// Branch and changed files.
    #[default]
    Changes,
    /// Output of a command: a diff, the history or an annotation.
    Text(Vec<PanelLine>),
}

/// State of the repository at one moment.
struct Snapshot {
    root: String,
    status: Status,
    marks: BTreeMap<String, Vec<LineMark>>,
    operation: Option<Operation>,
    git_dir: Option<String>,
}

pub struct VcsState {
    /// Top folder of the repository; `None` outside one.
    pub root: Option<String>,
    /// The folder where git keeps its own files.
    pub git_dir: Option<String>,
    pub status: Status,
    /// The merge or rebase that waits for conflicts to be resolved.
    pub operation: Option<Operation>,
    /// Changed lines of the open files against the last commit.
    pub marks: BTreeMap<String, Vec<LineMark>>,
    pub view: GitView,
    /// Counts finished refreshes; tools wait for it to change.
    pub refreshes: u64,
    /// The Git tool window.
    pub ui: crate::git::GitUi,
    /// The agents that work in other worktrees, behind the one in front.
    pub crew: crate::worktrees::Crew,
    generation: u64,
    inbox: Receiver<(u64, Option<Snapshot>)>,
    outbox: Sender<(u64, Option<Snapshot>)>,
}

impl Default for VcsState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            root: None,
            git_dir: None,
            status: Status::default(),
            operation: None,
            marks: BTreeMap::new(),
            view: GitView::Changes,
            refreshes: 0,
            ui: crate::git::GitUi::default(),
            crew: Default::default(),
            generation: 0,
            inbox,
            outbox,
        }
    }
}

/// Runs git in `cwd` and returns its output, or its error text.
pub(crate) fn run_git(processes: &dyn ProcessHost, cwd: &str, args: &[String]) -> Result<String, String> {
    let spec = CommandSpec::new("git").args(args.iter().cloned()).cwd(cwd);
    let captured = processes.capture(&spec).map_err(|error| error.to_string())?;

    if captured.success() {
        return Ok(captured.stdout);
    }

    let message = if captured.stderr.trim().is_empty() { captured.stdout.trim() } else { captured.stderr.trim() };
    Err(message.to_string())
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| arg.to_string()).collect()
}

/// What git left unfinished, by the files in its folder.
fn waiting(fs: &dyn FileSystem, git_dir: &str) -> Option<Operation> {
    Operation::MARKS.iter().find(|(name, _)| fs.stat(&format!("{git_dir}/{name}")).is_ok()).map(|(_, operation)| *operation)
}

fn take_snapshot((processes, fs): (&dyn ProcessHost, &dyn FileSystem), cwd: &str, open: &[String]) -> Option<Snapshot> {
    let folders = run_git(processes, cwd, &strings(&["rev-parse", "--show-toplevel", "--absolute-git-dir"])).ok()?;
    let mut folders = folders.lines().map(|folder| aide_workspace::normalize_path(folder.trim()));
    let root = folders.next()?;
    let git_dir = folders.next();
    let operation = git_dir.as_ref().and_then(|git_dir| waiting(fs, git_dir));
    let status = parse_status(&run_git(processes, cwd, &strings(STATUS_ARGS)).ok()?);
    let marks_of = |path: &String| run_git(processes, cwd, &diff_args(DiffTarget::Head, 0, Some(path))).ok().map(|diff| (path.clone(), parse_marks(&diff)));
    let marks = open.iter().filter(|path| path.starts_with(&root)).filter_map(marks_of).collect();
    Some(Snapshot { root, status, marks, operation, git_dir })
}

/// Colours one line of a unified diff.
pub(crate) fn diff_line(text: &str) -> PanelLine {
    let header = ["+++", "---", "diff ", "index "].iter().any(|prefix| text.starts_with(prefix));
    let tone = match text.chars().next() {
        _ if header => Tone::Dim,
        Some('@') => Tone::Link,
        Some('+') => Tone::Good,
        Some('-') => Tone::Error,
        _ => Tone::Normal,
    };
    PanelLine { text: text.to_string(), tone, location: None }
}

fn entry_tone(entry: &StatusEntry) -> Tone {
    match (entry.staged, entry.unstaged) {
        (FileState::Conflicted, _) => Tone::Error,
        (_, FileState::Untracked) => Tone::Dim,
        (_, FileState::Unchanged) => Tone::Good,
        _ => Tone::Normal,
    }
}

impl Ide {
    /// Runs git in the open folder.
    pub fn git(&self, args: &[String]) -> Result<String, String> {
        let workspace = self.workspace.as_ref().ok_or("no folder is open")?;
        self.services.processes.find_program("git").ok_or("git is not installed")?;
        run_git(self.services.processes.as_ref(), &workspace.root, args)
    }

    /// Runs a git command that changes the repository, then refreshes.
    pub fn git_change(&mut self, args: &[String]) -> Result<String, String> {
        let output = self.git(args);
        self.note_git_command(args);
        self.reload_clean_tabs();
        self.vcs_refresh();
        output
    }

    /// Re-reads the repository state in the background.
    pub fn vcs_refresh(&mut self) {
        let Some(root) = self.workspace.as_ref().map(|workspace| workspace.root.clone()) else {
            return;
        };

        if !self.is_trusted() || self.services.processes.find_program("git").is_none() {
            return;
        }

        self.vcs.generation += 1;
        let open: Vec<String> = (0..self.editors.tabs.len()).filter_map(|index| self.editors.document(index)?.path.clone()).collect();
        let (processes, fs) = (self.services.processes.clone(), self.services.fs.clone());
        let (outbox, waker, generation) = (self.vcs.outbox.clone(), self.waker.clone(), self.vcs.generation);
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send((generation, take_snapshot((processes.as_ref(), fs.as_ref()), &root, &open)));
            waker();
        }));
    }

    pub(crate) fn drain_vcs(&mut self) {
        while let Ok((generation, snapshot)) = self.vcs.inbox.try_recv() {
            if generation != self.vcs.generation {
                continue;
            }

            let snapshot =
                snapshot.unwrap_or(Snapshot { root: String::new(), status: Status::default(), marks: BTreeMap::new(), operation: None, git_dir: None });
            self.vcs.root = Some(snapshot.root).filter(|root| !root.is_empty());
            let before = std::mem::replace(&mut self.vcs.status, snapshot.status);
            self.github_status_changed(&before);
            self.vcs.operation = snapshot.operation;
            self.vcs.git_dir = snapshot.git_dir;
            self.vcs.marks = snapshot.marks;
            self.vcs.refreshes += 1;
            self.git_status_changed();
            self.request_redraw();
        }

        self.drain_git();
    }

    /// Gives unmodified tabs the text their file now has on disk.
    pub(crate) fn reload_clean_tabs(&mut self) {
        for index in 0..self.editors.tabs.len() {
            if self.editors.document(index).is_some_and(|document| !document.buffer().is_dirty()) {
                self.reload_tab(index);
            }
        }
    }

    /// The file a Git command without arguments acts on: the selected row
    /// of the Git tool window, or the active editor's file.
    pub fn vcs_target(&self) -> Result<String, String> {
        let file = self.selected_git_row().filter(|row| row.node == aide_vcs::ChangeNode::File && self.focus == Focus::Panel("git".into()));
        let from_row = file.map(|row| self.git_paths(&row.key).remove(0));
        from_row.or_else(|| self.editors.active_document().and_then(|document| document.path.clone())).ok_or_else(|| "no file is selected".to_string())
    }

    /// Shows command output in the Git tool window.
    pub fn vcs_show(&mut self, title: &str, text: &str) {
        let mut lines = vec![PanelLine { text: title.to_string(), tone: Tone::Dim, location: None }];
        lines.extend(text.lines().map(diff_line));
        self.vcs.view = GitView::Text(lines);
        self.dock.show("git");
        self.show_git_tab(crate::git::GitTab::Output);
        self.request_redraw();
    }

    /// Branch name with ahead and behind counts, for the status bar.
    pub fn vcs_branch_label(&self) -> Option<String> {
        self.vcs.root.as_ref()?;
        let status = &self.vcs.status;
        let mut label = status.branch.clone();

        if status.ahead > 0 {
            label.push_str(&format!(" \u{2191}{}", status.ahead));
        }

        if status.behind > 0 {
            label.push_str(&format!(" \u{2193}{}", status.behind));
        }

        if let Some(operation) = self.vcs.operation {
            label.push_str(&format!(" ({})", operation.title().to_lowercase()));
        }

        Some(label)
    }

    /// Rows of the Git tool window.
    pub fn git_lines(&self) -> Vec<PanelLine> {
        if let GitView::Text(lines) = &self.vcs.view {
            return lines.clone();
        }

        let Some(root) = &self.vcs.root else {
            return vec![PanelLine { text: "This folder is not in a git repository".into(), tone: Tone::Dim, location: None }];
        };
        let count = self.vcs.status.entries.len();
        let summary = if count == 0 { "nothing to commit".to_string() } else { format!("{count} changed files") };
        let header = format!("On {} \u{2014} {summary}", self.vcs_branch_label().unwrap_or_default());
        let mut lines = vec![PanelLine { text: header, tone: Tone::Dim, location: None }];
        lines.extend(self.vcs.status.entries.iter().map(|entry| {
            let text = format!("{}{}  {}", entry.staged.letter(), entry.unstaged.letter(), entry.path);
            PanelLine { text, tone: entry_tone(entry), location: Some(Location { path: format!("{root}/{}", entry.path), line: 1, column: 1 }) }
        }));
        lines
    }

    /// Commits the staged files, or every changed tracked file when nothing
    /// is staged.
    pub fn vcs_commit(&mut self, message: &str, all: Option<bool>) -> Result<String, String> {
        if message.trim().is_empty() {
            return Err("the commit message is empty".to_string());
        }

        let nothing_staged = self.vcs.status.entries.iter().all(|entry| entry.staged == FileState::Unchanged);
        let output = self.git_change(&aide_vcs::commit_args(message, all.unwrap_or(nothing_staged)))?;
        self.set_status(output.lines().next().unwrap_or("Committed").to_string());
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new().with_file("/w/a.rs", "one\ntwo\n");
        let git = MockProcessHost::new()
            .installed("git")
            .on("git rev-parse", MockRun::ok("/w\n"))
            .on("git status", MockRun::ok("## main...origin/main [ahead 1]\n M a.rs\nA  b.rs\n?? c.txt\n"))
            .on("git diff --no-color -U0 HEAD", MockRun::ok("@@ -2 +2 @@\n-old\n+two\n"))
            .on("git commit", MockRun::ok("[main abc1234] Message\n"))
            .on("git checkout", MockRun::failing("error: pathspec 'nope' did not match", 1));
        let mut ide = Ide::new(test_services_with(fs, git));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide.vcs_refresh();
        ide.tick();
        ide
    }

    #[test]
    fn refresh_reads_branch_changes_and_line_marks() {
        let ide = ide();
        assert_eq!(ide.vcs_branch_label().as_deref(), Some("main \u{2191}1"));
        let rows: Vec<String> = ide.git_lines().into_iter().map(|line| line.text).collect();
        assert_eq!(rows, vec!["On main \u{2191}1 \u{2014} 3 changed files", " M  a.rs", "A   b.rs", " ?  c.txt"]);
        assert_eq!(ide.vcs.marks["/w/a.rs"], vec![LineMark { line: 2, kind: aide_vcs::MarkKind::Modified }]);
        assert_eq!(ide.git_lines()[1].location.as_ref().unwrap().path, "/w/a.rs");
    }

    #[test]
    fn commit_needs_a_message_and_reports_git_errors() {
        let mut ide = ide();
        assert!(ide.vcs_commit("  ", None).is_err());
        assert!(ide.vcs_commit("Message", None).unwrap().contains("abc1234"));
        assert_eq!(ide.status, "[main abc1234] Message");
        assert!(ide.git_change(&aide_vcs::checkout_args("nope", false)).unwrap_err().contains("pathspec"));
    }

    #[test]
    fn command_output_is_shown_with_diff_colours() {
        let mut ide = ide();
        ide.vcs_show("Diff of a.rs", "@@ -1 +1 @@\n-old\n+new\n same\n");
        let tones: Vec<Tone> = ide.git_lines().into_iter().map(|line| line.tone).collect();
        assert_eq!(tones, vec![Tone::Dim, Tone::Link, Tone::Error, Tone::Good, Tone::Normal]);
        assert_eq!(ide.focus, Focus::Panel("git".into()));
    }

    #[test]
    fn unmodified_tabs_follow_the_file_on_disk() {
        let mut ide = ide();
        ide.services.fs.write("/w/a.rs", b"changed\n").unwrap();
        ide.reload_clean_tabs();
        let document = ide.editors.active_document().unwrap();
        assert_eq!(document.buffer().text(), "changed\n");
        assert!(!document.buffer().is_dirty());
    }
}
