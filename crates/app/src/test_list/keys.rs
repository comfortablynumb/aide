//! Keys of the list of tests in the Run window.

use super::{Show, TestRow};
use crate::ide::{Focus, Ide};
use crate::util::rows_in;
use aide_ui::{Key, KeyPress};

impl Ide {
    /// Keys while the Run window has the keyboard and lists tests; false
    /// for those that go on to the output or the keymap.
    pub(crate) fn test_key(&mut self, press: &KeyPress) -> bool {
        if self.focus != Focus::Panel("run".into()) || !self.shows_tests() {
            return false;
        }

        if !self.run.tests.view.has_keys {
            // A program in the terminal gets its tabs.
            let enters = press.key == Key::Tab && !press.modifiers.is_command() && self.run.console.session.is_none();
            return enters && self.enter_tests();
        }

        let copies = press.key == Key::Char('c') && press.modifiers.ctrl && !press.modifiers.shift && !press.modifiers.alt;

        if copies {
            let done = self.copy_test_name();
            self.status_of(done);
        }

        copies || (!press.modifiers.is_command() && self.test_list_key(press.key))
    }

    /// The list gets the keyboard, and a row to start from.
    pub(crate) fn enter_tests(&mut self) -> bool {
        self.focus_tests();

        if self.test_row().is_none() {
            self.select_test_row(0);
        }

        true
    }

    fn test_list_key(&mut self, key: Key) -> bool {
        let view = &self.run.tests.view;
        let (rows, page) = (view.rows.len() as isize, rows_in(view.rects.list, self.metrics.row) as isize - 1);

        match key {
            Key::Up => self.step_test_row(-1),
            Key::Down => self.step_test_row(1),
            Key::PageUp => self.step_test_row(-page.max(1)),
            Key::PageDown => self.step_test_row(page.max(1)),
            Key::Home => self.step_test_row(-rows),
            Key::End => self.step_test_row(rows),
            Key::Left => self.fold_test_row(false),
            Key::Right => self.fold_test_row(true),
            Key::Enter => match self.run.tests.view.selected {
                Some(TestRow::Group(number)) => self.open_test_group(number, None),
                _ => self.open_selected_test(Show::Open),
            },
            Key::Tab => self.run.tests.view.has_keys = false,
            _ => return false,
        }

        self.request_redraw();
        true
    }

    /// The row that is selected, if it is in the list.
    fn test_row(&self) -> Option<usize> {
        let view = &self.run.tests.view;
        view.selected.and_then(|row| view.position(row))
    }

    fn step_test_row(&mut self, delta: isize) {
        let last = self.run.tests.view.rows.len().saturating_sub(1) as isize;
        let start = self.test_row().map_or(if delta > 0 { -1 } else { last + 1 }, |row| row as isize);
        self.select_test_row((start + delta).clamp(0, last) as usize);
    }

    /// Right opens the selected group, Left closes it; from a test, Left
    /// goes to its group.
    fn fold_test_row(&mut self, open: bool) {
        match self.run.tests.view.selected {
            Some(TestRow::Group(number)) => self.open_test_group(number, Some(open)),
            Some(TestRow::Test(at)) if !open => {
                let view = &self.run.tests.view;

                if let Some(row) = view.group_of(at).and_then(|group| view.position(TestRow::Group(group))) {
                    self.select_test_row(row);
                }
            }
            _ => {}
        }
    }
}
