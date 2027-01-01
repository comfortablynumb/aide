//! The Git tool window: the changed files as a tree on the left, the
//! diff of the selected one on the right; the history in a second tab.

mod actions;
mod commits;
mod draft;
mod ignore;
mod keys;
mod load;
mod operation;
mod partial;
mod rollback;
mod tags;
#[cfg(test)]
mod tests;

use crate::panels::{PanelLine, Tone};
use aide_ui::Rect;
use aide_vcs::{Change, Commit, DiffRow, LineKind, SideRow};
use std::collections::BTreeSet;

pub use commits::{LogOf, Planning};
pub(crate) use ignore::unversioned_path;
pub(crate) use load::{load_diff, DiffRequest, Loaded, Loads};
pub(crate) use operation::run_job;
#[cfg(test)]
pub(crate) use operation::test_support;
pub use operation::{GitJob, GitPick};

pub const TOOLBAR: f32 = 30.0;
/// Width of the Commit button.
pub const COMMIT_WIDTH: f32 = 84.0;
/// Height of the buttons under the commit message.
const BUTTONS: f32 = 32.0;
/// Rows the commit message field grows to.
const MESSAGE_ROWS: usize = 8;
/// Room around the message in its field.
const MESSAGE_PADDING: f32 = 5.0;
const MIN_LIST: f32 = 200.0;
const MIN_CONTENT: f32 = 260.0;
/// Unchanged lines shown around each change.
pub const CONTEXT: usize = 3;

/// What the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GitTab {
    /// The changed files and the diff of the selected one.
    #[default]
    Changes,
    /// What the agent changed, to keep or undo.
    Agent,
    /// The commits and what the selected one changed.
    Log,
    /// The checks of the branch on GitHub and the log of one of them.
    GitHub,
    /// Output of a command: an annotation, the history of a file.
    Output,
}

/// The half of the window the keys go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GitPane {
    #[default]
    List,
    Content,
}

/// Where the parts of the window are in the last frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GitRects {
    pub toolbar: Rect,
    /// The tree of changes, or the commits.
    pub list: Rect,
    /// The commit message field, its text, and the buttons under it.
    pub message: Rect,
    pub message_text: Rect,
    pub buttons: Rect,
    pub commit: Rect,
    pub splitter: Rect,
    /// The line over the diff: the file and its counts.
    pub header: Rect,
    /// The diff, the commit or the command output.
    pub content: Rect,
    /// Everything below the toolbar.
    pub body: Rect,
}

impl GitTab {
    /// It shows changed files and the diff of the selected one.
    pub fn has_diff(self) -> bool {
        matches!(self, GitTab::Changes | GitTab::Agent)
    }
}

impl GitRects {
    /// Lays the window out in `body`, the panel below its tab header. The
    /// list takes `share` of the width; `None` when there is none.
    pub fn new(mut body: Rect, share: Option<f32>, row: f32, tab: GitTab) -> Self {
        let toolbar = body.take_top(TOOLBAR);
        let whole = body;
        let Some(share) = share else {
            return Self { toolbar, content: body, body: whole, ..Self::default() };
        };

        let widest = (body.w - MIN_CONTENT).max(MIN_LIST);
        let mut list = body.take_left((body.w * share).clamp(MIN_LIST, widest).round());
        let splitter = Rect::new(list.right() - 3.0, list.y, 6.0, list.h);
        let mut buttons = if tab == GitTab::Changes { list.take_bottom(BUTTONS) } else { Rect::default() };
        let commit = buttons.take_right(COMMIT_WIDTH.min(buttons.w));
        let header = body.take_top(row + 2.0);
        Self { toolbar, list, buttons, commit, splitter, header, content: body, body: whole, ..Self::default() }
    }

    /// Gives the commit message the room its text needs, at the end of
    /// the list; `line` and `cell` are the sizes of a line and a letter.
    pub fn place_message(&mut self, message: &str, (line, cell): (f32, f32)) {
        let width = self.list.w - 2.0 * (MESSAGE_PADDING + 6.0);
        let rows = crate::text_field::wrapped_rows(message, ((width / cell) as usize).max(1)).len().clamp(1, MESSAGE_ROWS);
        let wanted = rows as f32 * line + 2.0 * MESSAGE_PADDING + 6.0;
        self.message = self.list.take_bottom(wanted.min(self.list.h));
        let text = self.message.inset(MESSAGE_PADDING + 6.0);
        self.message_text = Rect::new(text.x, self.message.y + MESSAGE_PADDING + 3.0, text.w.max(0.0), (self.message.h - 2.0 * MESSAGE_PADDING - 6.0).max(0.0));
    }
}

/// The diff of one file against the last commit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileDiff {
    /// The file, from the top folder of the repository.
    pub path: Option<String>,
    pub rows: Vec<DiffRow>,
    /// The rows with both versions beside each other, when they are
    /// shown that way.
    pub sides: Vec<SideRow>,
    /// Said in place of rows: a binary file, a file too large.
    pub note: Option<String>,
    pub added: usize,
    pub removed: usize,
    /// The changed passages, and the row each one starts at.
    pub changes: Vec<Change>,
    pub starts: Vec<usize>,
    /// Which of them go into the next commit; empty when they cannot be
    /// staged one by one.
    pub staged: Vec<bool>,
}

impl FileDiff {
    /// The diff as lines of text that start with `+`, `-` or a space.
    pub fn as_text(&self) -> Vec<PanelLine> {
        let mark = |kind: LineKind| match kind {
            LineKind::Added => "+",
            LineKind::Removed => "-",
            LineKind::Same => " ",
            LineKind::Hunk => "",
        };
        self.rows.iter().map(|row| PanelLine { text: format!("{}{}", mark(row.kind), row.text), tone: Tone::Normal, location: None }).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many lines the view has.
    pub fn len(&self) -> usize {
        if self.sides.is_empty() {
            self.rows.len()
        } else {
            self.sides.len()
        }
    }
}

/// The history: the commits, and the selected one as text.
#[derive(Debug, Clone, Default)]
pub struct LogView {
    pub of: LogOf,
    pub commits: Vec<Commit>,
    pub selected: usize,
    pub lines: Vec<PanelLine>,
    /// False until the commits were asked for.
    pub asked: bool,
    /// True once git answered.
    pub read: bool,
}

pub struct GitUi {
    pub tab: GitTab,
    pub pane: GitPane,
    /// Share of the width the list on the left takes.
    pub share: f32,
    pub list_scroll: usize,
    pub content_scroll: usize,
    /// Columns the two versions side by side are scrolled to the right.
    pub content_column: usize,
    /// Key of the selected row of the tree.
    pub selected: Option<String>,
    /// Keys of the closed groups and folders.
    pub collapsed: BTreeSet<String>,
    /// The commit message being typed, and whether the keys go to it.
    pub message: crate::text_field::TextField,
    pub typing: bool,
    /// Show the whole file in the diff, not only what changed.
    pub whole_file: bool,
    /// The diff no longer matches the selection or the repository.
    pub stale: bool,
    pub diff: FileDiff,
    pub log: LogView,
    /// What GitHub says about the branches that were pushed.
    pub github: crate::github::GitHubView,
    /// The interactive rebase being planned in the Log tab.
    pub planning: Option<Planning>,
    /// The commit a new branch is asked for.
    pub branch_at: Option<String>,
    pub(crate) tag: tags::TagPrompt,
    /// Files a question about rolling back is open for.
    pub rollback: Vec<String>,
    /// The message of the last commit while Commit changes that one.
    pub amend: Option<String>,
    /// What the list of branches or stashes offers.
    pub choices: Vec<crate::popup::PopupItem>,
    /// The stash a question about deleting it is open for.
    pub dropping: usize,
    pub job: GitJob,
    /// The commit message an agent is writing.
    pub(crate) draft: draft::Draft,
    /// Questions for the agent that are being read.
    pub(crate) reading: crate::ask::Reading,
    pub rects: GitRects,
    pub(crate) loads: Loads,
}

impl Default for GitUi {
    fn default() -> Self {
        Self {
            tab: GitTab::Changes,
            pane: GitPane::List,
            share: 0.36,
            list_scroll: 0,
            content_scroll: 0,
            content_column: 0,
            selected: None,
            collapsed: BTreeSet::new(),
            message: Default::default(),
            typing: false,
            whole_file: false,
            stale: true,
            diff: FileDiff::default(),
            log: LogView::default(),
            github: Default::default(),
            planning: None,
            branch_at: None,
            tag: Default::default(),
            rollback: Vec::new(),
            amend: None,
            choices: Vec::new(),
            dropping: 0,
            job: GitJob::default(),
            draft: Default::default(),
            reading: Default::default(),
            rects: GitRects::default(),
            loads: Loads::default(),
        }
    }
}
