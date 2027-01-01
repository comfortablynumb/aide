//! What clicks and commands do in the Git tool window.

use super::{GitPane, GitRects, GitTab};
use crate::ide::{Focus, Ide};
use crate::panels::PanelLine;
use crate::target::Target;
use crate::util::{reveal, rows_in};
use crate::vcs::GitView;
use aide_ui::Rect;
use aide_vcs::{change_tree, paths_of, ChangeNode, ChangeRow, Check, FileState, StatusEntry};
use std::borrow::Cow;

impl Ide {
    /// The files the window lists, and the folder their paths start at:
    /// the uncommitted ones, or those the agent changed.
    pub(crate) fn git_listing(&self) -> Option<(&str, &[StatusEntry])> {
        match self.vcs.ui.tab {
            GitTab::Agent => self.agent.changes.listing(),
            _ => Some((self.vcs.root.as_deref()?, &self.vcs.status.entries)),
        }
    }

    /// The rows of the tree of changes.
    pub fn git_rows(&self) -> Vec<ChangeRow> {
        change_tree(self.git_listing().map_or(&[], |(_, entries)| entries), &self.vcs.ui.collapsed)
    }

    pub(crate) fn selected_git_row(&self) -> Option<ChangeRow> {
        let key = self.vcs.ui.selected.as_deref()?;
        self.git_rows().into_iter().find(|row| row.key == key)
    }

    /// Gives the keys to a half of the window.
    pub(crate) fn focus_git(&mut self, pane: GitPane) {
        self.focus = Focus::Panel("git".into());
        self.vcs.ui.pane = pane;
        self.vcs.ui.typing = false;
    }

    /// Selects the row `key` of the tree and shows its diff.
    pub(crate) fn select_git_row(&mut self, key: &str) {
        self.focus_git(GitPane::List);
        let position = self.git_rows().iter().position(|row| row.key == key);
        let visible = rows_in(self.vcs.ui.rects.list, self.metrics.row);
        let ui = &mut self.vcs.ui;

        if ui.selected.as_deref() != Some(key) {
            ui.selected = Some(key.to_string());
            ui.content_scroll = 0;
            ui.stale = true;
        }

        if let Some(position) = position {
            ui.list_scroll = reveal(ui.list_scroll, position, visible);
        }
    }

    /// Keeps a row selected after the repository was read again, and
    /// has the diff and the commits read again.
    pub(crate) fn git_status_changed(&mut self) {
        self.keep_git_selection();
        self.vcs.ui.log.asked = false;
    }

    /// Selects the first file when the selected row is gone.
    pub(crate) fn keep_git_selection(&mut self) {
        let rows = self.git_rows();
        let ui = &mut self.vcs.ui;

        if !ui.selected.as_ref().is_some_and(|key| rows.iter().any(|row| &row.key == key)) {
            ui.selected = rows.iter().find(|row| row.node == ChangeNode::File).map(|row| row.key.clone());
            ui.content_scroll = 0;
        }

        ui.stale = true;
    }

    /// The text on the right, where that is no diff: the commit, the log
    /// of a check, or what git printed.
    pub(crate) fn git_text(&self) -> Cow<'_, [PanelLine]> {
        match (self.vcs.ui.tab, &self.vcs.view) {
            (GitTab::Changes | GitTab::Agent, _) => Cow::Borrowed(&[]),
            (GitTab::Log, _) => Cow::Borrowed(&self.vcs.ui.log.lines),
            (GitTab::GitHub, _) => self.github_lines(),
            (GitTab::Output, GitView::Text(lines)) => Cow::Borrowed(lines),
            (GitTab::Output, GitView::Changes) => Cow::Owned(self.git_lines()),
        }
    }

    /// The text of `tab` is another one: rows selected in it are not any
    /// more.
    pub(crate) fn leave_git_text(&mut self, tab: GitTab) {
        if self.vcs.ui.tab == tab {
            self.drop_panel_selection("git");
        }
    }

    /// Rows of the list on the left, and lines on the right.
    pub(crate) fn git_lengths(&self) -> (usize, usize) {
        let ui = &self.vcs.ui;

        match ui.tab {
            GitTab::Changes | GitTab::Agent => (self.git_rows().len(), ui.diff.len()),
            GitTab::Log => (self.git_commit_count(), ui.log.lines.len()),
            GitTab::GitHub => (self.github_rows().len(), self.git_text().len()),
            GitTab::Output => (0, self.git_text().len()),
        }
    }

    /// Whether the window has a list on the left.
    fn has_git_list(&self) -> bool {
        match self.vcs.ui.tab {
            GitTab::Output => false,
            GitTab::GitHub => self.github_has_list(),
            GitTab::Changes | GitTab::Agent | GitTab::Log => true,
        }
    }

    /// Places the parts of the window in `body`, reads what it shows
    /// when that is out of date, and fits the scrolling.
    pub(crate) fn layout_git(&mut self, body: Rect) {
        let (row, line) = (self.metrics.row, self.metrics.line);
        let listed = self.has_git_list();
        let ui = &mut self.vcs.ui;
        ui.rects = GitRects::new(body, listed.then_some(ui.share), row, ui.tab);

        if ui.tab == GitTab::Changes {
            ui.rects.place_message(&ui.message, (line, self.metrics.cell));
        }

        self.sync_git();
        let (list, content) = self.git_lengths();
        let ui = &mut self.vcs.ui;
        ui.list_scroll = ui.list_scroll.min(list.saturating_sub(rows_in(ui.rects.list, row)));
        ui.content_scroll = ui.content_scroll.min(content.saturating_sub(rows_in(ui.rects.content, line)));
    }

    pub(crate) fn show_git_tab(&mut self, tab: GitTab) {
        let ui = &mut self.vcs.ui;
        ui.tab = tab;
        ui.content_scroll = 0;
        ui.list_scroll = 0;
        self.drop_panel_selection("git");

        match tab {
            GitTab::Changes | GitTab::Agent => self.keep_git_selection(),
            GitTab::GitHub => self.show_github_log(),
            GitTab::Log | GitTab::Output => {}
        }

        self.focus_git(GitPane::List);
    }

    /// Opens or closes a group or a folder; a selection that is hidden
    /// by it moves to the row.
    pub(crate) fn toggle_git_folder(&mut self, key: &str) {
        let ui = &mut self.vcs.ui;

        if !ui.collapsed.remove(key) {
            ui.collapsed.insert(key.to_string());
        }

        if self.selected_git_row().is_none() {
            self.select_git_row(key);
        }
    }

    /// The files of the row `key`, as full paths.
    pub(crate) fn git_paths(&self, key: &str) -> Vec<String> {
        let Some((root, entries)) = self.git_listing() else {
            return Vec::new();
        };
        paths_of(entries, key).iter().map(|path| format!("{root}/{path}")).collect()
    }

    /// Stages the files of the row `key`, or takes them out of the next
    /// commit when all of them are staged.
    pub(crate) fn toggle_git_check(&mut self, key: &str) -> Result<(), String> {
        let row = self.git_rows().into_iter().find(|row| row.key == key).ok_or("that change is no longer listed")?;
        let verb: &[&str] = if row.check == Check::On { &["reset", "-q", "HEAD", "--"] } else { &["add", "--"] };
        let args: Vec<String> = verb.iter().map(|part| part.to_string()).chain(self.git_paths(key)).collect();
        self.git_change(&args).map(|_| ())
    }

    /// Opens the selected file in the editor.
    pub(crate) fn open_git_change(&mut self) -> Result<(), String> {
        let row = self.selected_git_row().filter(|row| row.node == ChangeNode::File).ok_or("select a file in the Git tool window first")?;

        if row.state == Some(FileState::Deleted) {
            return Err(format!("{} was deleted", row.label));
        }

        let path = self.git_paths(&row.key).remove(0);
        self.open_file(&path).map_err(|error| error.to_string())?;
        self.focus = Focus::Editor;
        Ok(())
    }

    /// Commits with the message typed in the window.
    pub(crate) fn commit_typed(&mut self) -> Result<(), String> {
        if self.vcs.ui.message.trim().is_empty() {
            self.show_git_tab(GitTab::Changes);
            self.vcs.ui.typing = true;
            return Err("Type a commit message first".to_string());
        }

        let message = self.vcs.ui.message.to_string();

        match self.vcs.ui.amend.clone() {
            Some(last) => self.amend_typed(&message, &last)?,
            None => self.vcs_commit(&message, None).map(|_| ())?,
        }

        self.vcs.ui.message.clear();
        self.vcs.ui.typing = false;
        Ok(())
    }

    fn click_git_row(&mut self, index: usize, clicks: u8) {
        let Some(row) = self.git_rows().into_iter().nth(index) else {
            return;
        };
        self.select_git_row(&row.key);

        if clicks >= 2 {
            self.activate_git_row(&row);
        }
    }

    /// Enter or a double click: a file opens, a folder opens or closes.
    pub(crate) fn activate_git_row(&mut self, row: &ChangeRow) {
        let done = match row.node {
            ChangeNode::File => self.open_git_change(),
            _ => {
                self.toggle_git_folder(&row.key);
                Ok(())
            }
        };
        self.status_of(done);
    }

    /// Shows an error in the status bar.
    pub(crate) fn status_of(&mut self, done: Result<(), String>) {
        if let Err(message) = done {
            self.set_status(message);
        }
    }

    /// Commits listed on the Log tab: all of them, or those of the plan.
    pub(super) fn git_commit_count(&self) -> usize {
        let ui = &self.vcs.ui;
        ui.planning.as_ref().map_or(ui.log.commits.len(), |planning| planning.plan.commits.len())
    }

    pub(crate) fn select_git_commit(&mut self, index: usize) {
        self.focus_git(GitPane::List);
        let visible = rows_in(self.vcs.ui.rects.list, self.metrics.row);
        let ui = &mut self.vcs.ui;
        ui.list_scroll = reveal(ui.list_scroll, index, visible);

        let selected = match &mut ui.planning {
            Some(planning) => &mut planning.selected,
            None => &mut ui.log.selected,
        };

        if *selected != index {
            *selected = index;
            ui.content_scroll = 0;
            self.drop_panel_selection("git");
            self.load_git_commit();
        }
    }

    /// A press of the left button on a part of the window; false when
    /// `target` is not one.
    pub(crate) fn click_git(&mut self, target: &Option<Target>, clicks: u8) -> bool {
        let key_at = |ide: &Ide, index: usize| ide.git_rows().get(index).map(|row| row.key.clone()).unwrap_or_default();

        match target {
            Some(Target::GitTab(tab)) => self.show_git_tab(*tab),
            Some(Target::GitRow(index)) => self.click_git_row(*index, clicks),
            Some(Target::GitArrow(index)) => self.toggle_git_folder(&key_at(self, *index)),
            Some(Target::GitCheck(index)) => {
                let done = self.toggle_git_check(&key_at(self, *index));
                self.status_of(done);
            }
            Some(Target::GitStageChange(index)) => {
                let done = self.toggle_shown_change(*index);
                self.status_of(done);
            }
            Some(Target::GitRollbackChange(index)) => {
                let done = self.rollback_shown_change(*index);
                self.status_of(done);
            }
            Some(Target::AgentKeepChange(index)) => {
                let done = self.keep_agent_change(*index);
                self.status_of(done);
            }
            Some(Target::AgentUndoChange(index)) => {
                let done = self.undo_agent_change(*index);
                self.status_of(done);
            }
            Some(Target::GitCommitRow(index)) => self.select_git_commit(*index),
            Some(Target::GitHubRow(index)) => self.click_github_row(*index, clicks),
            Some(Target::GitMessage) => {
                self.focus_git(GitPane::List);
                self.vcs.ui.typing = true;
            }
            Some(Target::GitSplitter) => self.input.dragging = target.clone(),
            Some(Target::GitPane(pane)) => self.focus_git(*pane),
            _ => return false,
        }

        true
    }

    pub(crate) fn scroll_git(&mut self, pane: GitPane, delta: isize) {
        let ui = &mut self.vcs.ui;
        let moved = |scroll: usize| (scroll as isize + delta).max(0) as usize;

        match pane {
            GitPane::List => ui.list_scroll = moved(ui.list_scroll),
            GitPane::Content => ui.content_scroll = moved(ui.content_scroll),
        }
    }

    /// Scrolls the text on the right so far that a line of it is in view.
    pub(crate) fn reveal_git_line(&mut self, line: usize) {
        let visible = rows_in(self.vcs.ui.rects.content, self.metrics.line);
        let ui = &mut self.vcs.ui;
        ui.content_scroll = reveal(ui.content_scroll, line, visible);
    }

    /// The wheel over a part of the window scrolls the half it is in.
    pub(crate) fn scroll_git_at(&mut self, target: &Target, delta: isize) {
        let list = matches!(
            target,
            Target::GitRow(_)
                | Target::GitArrow(_)
                | Target::GitCheck(_)
                | Target::GitCommitRow(_)
                | Target::GitPlanStep(_)
                | Target::GitHubRow(_)
                | Target::GitMessage
        );
        let pane = if list || *target == Target::GitPane(GitPane::List) { GitPane::List } else { GitPane::Content };
        self.scroll_git(pane, delta);
    }

    pub(crate) fn drag_git_splitter(&mut self, x: f32) {
        let ui = &mut self.vcs.ui;
        let body = ui.rects.body;

        if body.w > 0.0 {
            ui.share = ((x - body.x) / body.w).clamp(0.15, 0.75);
        }
    }

    /// Scrolls the diff to the next group of changed lines, or with
    /// `forward` false to the one before.
    pub(crate) fn git_next_change(&mut self, forward: bool) {
        let ui = &mut self.vcs.ui;
        let starts = &ui.diff.starts;
        let next = match forward {
            true => starts.iter().find(|start| **start > ui.content_scroll + 1),
            false => starts.iter().rev().find(|start| **start < ui.content_scroll + 1),
        };

        if let Some(start) = next {
            ui.content_scroll = start.saturating_sub(1);
        }
    }
}
