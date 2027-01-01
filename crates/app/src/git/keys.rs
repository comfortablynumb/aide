//! Keys of the Git tool window.

use super::{GitPane, GitTab};
use crate::fields::FieldId;
use crate::ide::{Focus, Ide};
use crate::text_field::FieldKey;
use crate::util::rows_in;
use aide_ui::{Key, KeyPress};
use aide_vcs::ChangeNode;

/// Columns one press of Left or Right moves the text side by side.
const COLUMN_STEP: isize = 8;

impl Ide {
    /// Keys of the Git tool window; false when the key is not its own
    /// (function keys and shortcuts go on to the keymap).
    pub(crate) fn git_key(&mut self, press: &KeyPress) -> bool {
        if self.focus != Focus::Panel("git".into()) {
            return false;
        }

        let ui = &self.vcs.ui;
        let used = match (ui.typing, ui.pane) {
            (true, _) => self.git_message_key(press),
            (false, GitPane::List) if self.plan_key(press) => true,
            (false, _) if press.modifiers.is_command() => false,
            (false, GitPane::Content) => self.git_content_key(press),
            (false, GitPane::List) => self.git_list_key(press),
        };

        if used {
            self.request_redraw();
        }

        used
    }

    fn git_message_key(&mut self, press: &KeyPress) -> bool {
        match (press.key, press.modifiers.is_command()) {
            (Key::Enter, _) if press.modifiers.shift => self.vcs.ui.message.insert("\n"),
            (Key::Enter, _) => {
                let done = self.commit_typed();
                self.status_of(done);
            }
            (Key::Escape, _) => self.vcs.ui.typing = false,
            (Key::Up, false) if !self.vcs.ui.message.contains('\n') => {
                self.vcs.ui.typing = false;
                self.move_git_selection(-1);
            }
            _ => return self.type_in(FieldId::CommitMessage, press) != FieldKey::Ignored,
        }

        true
    }

    fn git_content_key(&mut self, press: &KeyPress) -> bool {
        let page = rows_in(self.vcs.ui.rects.content, self.metrics.line) as isize - 1;

        match press.key {
            // Selects more of the text, where one can.
            Key::Up | Key::Down if press.modifiers.shift && self.panel_has_selection("git") => return false,
            Key::Up => self.scroll_git(GitPane::Content, -1),
            Key::Down => self.scroll_git(GitPane::Content, 1),
            Key::PageUp => self.scroll_git(GitPane::Content, -page.max(1)),
            Key::PageDown => self.scroll_git(GitPane::Content, page.max(1)),
            Key::Home => self.vcs.ui.content_scroll = 0,
            Key::End => self.vcs.ui.content_scroll = usize::MAX,
            Key::Tab => self.vcs.ui.pane = GitPane::List,
            Key::Left | Key::Right if !self.vcs.ui.diff.sides.is_empty() && self.vcs.ui.tab.has_diff() => {
                let column = &mut self.vcs.ui.content_column;
                *column = column.saturating_add_signed(if press.key == Key::Right { COLUMN_STEP } else { -COLUMN_STEP });
            }
            _ => return false,
        }

        true
    }

    fn git_list_key(&mut self, press: &KeyPress) -> bool {
        let changes = self.vcs.ui.tab.has_diff();
        let commits = self.vcs.ui.tab == GitTab::Changes;

        match (press.key, &press.text) {
            (Key::Up, _) => self.move_git_selection(-1),
            (Key::Down, _) => self.move_git_selection(1),
            (Key::PageUp, _) => self.move_git_selection(-10),
            (Key::PageDown, _) => self.move_git_selection(10),
            (Key::Tab, _) => self.vcs.ui.pane = GitPane::Content,
            (Key::Left, _) if changes => self.open_selected_git_row(false),
            (Key::Right, _) if changes => self.open_selected_git_row(true),
            (Key::Space, _) if commits => self.toggle_selected_git_check(),
            (Key::Enter, _) if changes => {
                if let Some(row) = self.selected_git_row() {
                    self.activate_git_row(&row);
                }
            }
            (Key::Enter, _) if self.vcs.ui.tab == GitTab::GitHub => {
                let done = self.open_on_github();
                self.status_of(done);
            }
            (Key::Escape | Key::Enter | Key::Left | Key::Right | Key::Space | Key::Delete | Key::Backspace, _) => return false,
            (_, Some(text)) if commits => {
                self.vcs.ui.typing = true;
                self.vcs.ui.message.insert(text);
            }
            _ => return false,
        }

        true
    }

    /// Moves the selection of the list on the left by `delta` rows.
    pub(crate) fn move_git_selection(&mut self, delta: isize) {
        let moved = |current: Option<usize>, len: usize| {
            let start = current.map_or(if delta > 0 { -1 } else { len as isize }, |index| index as isize);
            (start + delta).clamp(0, (len as isize - 1).max(0)) as usize
        };

        if self.vcs.ui.tab == GitTab::Log {
            let ui = &self.vcs.ui;
            let selected = ui.planning.as_ref().map_or(ui.log.selected, |planning| planning.selected);
            return self.select_git_commit(moved(Some(selected), self.git_commit_count()));
        }

        if self.vcs.ui.tab == GitTab::GitHub {
            return self.move_github_selection(delta);
        }

        let rows = self.git_rows();
        let current = self.vcs.ui.selected.as_ref().and_then(|key| rows.iter().position(|row| &row.key == key));

        if let Some(row) = rows.get(moved(current, rows.len())) {
            self.select_git_row(&row.key);
        }
    }

    /// Right opens the selected folder, Left closes it; on a file, or on
    /// a folder that is closed already, Left goes to the row above it.
    fn open_selected_git_row(&mut self, open: bool) {
        let Some(row) = self.selected_git_row() else {
            return;
        };

        if row.node != ChangeNode::File && row.expanded != open {
            return self.toggle_git_folder(&row.key);
        }

        let rows = self.git_rows();
        let position = rows.iter().position(|other| other.key == row.key).unwrap_or(0);
        let parent = rows[..position].iter().rev().find(|other| other.depth < row.depth).filter(|_| !open);

        if let Some(parent) = parent {
            self.select_git_row(&parent.key);
        }
    }

    pub(crate) fn toggle_selected_git_check(&mut self) {
        if let Some(key) = self.vcs.ui.selected.clone() {
            let done = self.toggle_git_check(&key);
            self.status_of(done);
        }
    }
}
