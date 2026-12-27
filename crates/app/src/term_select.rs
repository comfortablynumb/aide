//! Selecting text in a terminal with the mouse, and copying it.

use crate::ide::Ide;
use crate::target::Target;
use crate::term_session::{TermPlace, TermSession};
use aide_term::Cell;
use aide_ui::{Key, KeyPress, Point};
use std::ops::Range;

/// A cell: its line, counted from the oldest of the history, and column.
pub(crate) type Place = (usize, usize);

/// Where a selection started and where it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TermSelection {
    pub anchor: Place,
    pub head: Place,
}

impl TermSelection {
    fn ordered(&self) -> (Place, Place) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }

    /// The selected columns of `line`, of `cols` it has.
    pub fn columns(&self, line: usize, cols: usize) -> Range<usize> {
        let (start, end) = self.ordered();

        if line < start.0 || line > end.0 {
            return 0..0;
        }

        let from = if line == start.0 { start.1 } else { 0 };
        let to = if line == end.0 { end.1 } else { cols };
        from.min(cols)..to.min(cols)
    }
}

pub(crate) fn text_of(cells: &[Cell]) -> String {
    cells.iter().filter(|cell| !cell.is_spacer()).map(|cell| cell.ch).collect()
}

/// The columns of the word at `column`: up to the next blanks.
pub(crate) fn word_at(cells: &[Cell], column: usize) -> Range<usize> {
    let blank = |cell: &Cell| !cell.is_spacer() && cell.ch.is_whitespace();
    let at = column.min(cells.len());
    let start = cells[..at].iter().rposition(blank).map_or(0, |before| before + 1);
    let end = cells[at..].iter().position(blank).map_or(cells.len(), |steps| at + steps);
    start..end
}

impl TermSession {
    /// The line at the top of the view, counted from the oldest.
    pub(crate) fn first_line(&self) -> usize {
        self.screen.history_len() - self.scroll.min(self.screen.history_len())
    }

    pub(crate) fn cells(&self, line: usize) -> &[Cell] {
        let history = self.screen.history_len();
        self.screen.line(line.saturating_sub(history), history.saturating_sub(line))
    }

    /// The selected text; spaces at the end of its lines are left out.
    pub(crate) fn selected_text(&self) -> Option<String> {
        let selection = self.selection.filter(|selection| selection.anchor != selection.head)?;
        let (start, end) = selection.ordered();
        let last = (self.screen.history_len() + self.screen.size().0).saturating_sub(1);
        let lines: Vec<String> = (start.0..=end.0.min(last))
            .map(|line| {
                let cells = self.cells(line);
                text_of(&cells[selection.columns(line, cells.len())]).trim_end().to_string()
            })
            .collect();
        Some(lines.join("\n"))
    }
}

impl Ide {
    /// The cell under the mouse, past the edges the nearest one.
    fn term_cell(&self, place: TermPlace, position: Point) -> Option<Place> {
        let session = self.term(place)?;
        let area = self.term_rect(place);
        let (rows, cols) = session.screen.size();
        let row = ((position.y - area.y) / self.metrics.line).floor().clamp(0.0, rows.saturating_sub(1) as f32);
        let column = ((position.x - area.x) / self.metrics.cell).round().clamp(0.0, cols as f32);
        Some((session.first_line() + row as usize, column as usize))
    }

    /// A press on a terminal starts a selection; two clicks select a
    /// word, three a line.
    pub(crate) fn press_terminal(&mut self, place: TermPlace, position: Point, clicks: u8) {
        let Some(cell) = self.term_cell(place, position) else {
            return;
        };
        self.input.dragging = Some(match place {
            TermPlace::Agent => Target::AgentArea,
            TermPlace::Shell => Target::TermArea,
        });

        if let Some(session) = self.term_mut(place) {
            let cells = session.cells(cell.0);
            let columns = match clicks {
                2 => word_at(cells, cell.1),
                3 => 0..cells.len(),
                _ => cell.1..cell.1,
            };
            session.selection = Some(TermSelection { anchor: (cell.0, columns.start), head: (cell.0, columns.end) });
        }
    }

    pub(crate) fn drag_terminal(&mut self, place: TermPlace, position: Point) {
        let area = self.term_rect(place);
        let steps = match position.y {
            y if y < area.y => -1,
            y if y > area.bottom() => 1,
            _ => 0,
        };

        // Past an edge the view follows, if there is a history to see.
        if steps != 0 && self.term(place).is_some_and(|session| session.screen.history_len() > 0) {
            self.scroll_term(place, steps);
        }

        if let Some((cell, selection)) = self.term_cell(place, position).zip(self.term_mut(place).and_then(|session| session.selection.as_mut())) {
            selection.head = cell;
        }
    }

    /// Copies what is selected in a terminal and drops the selection.
    pub fn copy_term(&mut self, place: TermPlace) -> Result<(), String> {
        let session = self.term_mut(place).ok_or("no terminal is open")?;
        let text = session.selected_text().ok_or("nothing is selected in the terminal")?;
        session.selection = None;
        self.services.clipboard.set(&text);
        self.set_status("Copied");
        self.request_redraw();
        Ok(())
    }

    /// Ctrl+C with a selection, Ctrl+Shift+C and Cmd+C copy. Without a
    /// selection Ctrl+C is the program's.
    pub(crate) fn term_copy_key(&mut self, place: TermPlace, press: &KeyPress) -> bool {
        let copies = matches!(press.key, Key::Char('c' | 'C')) && (press.modifiers.ctrl || press.modifiers.meta) && !press.modifiers.alt;
        let selected = self.term(place).is_some_and(|session| session.selected_text().is_some());
        self.term_focused(place) && copies && selected && self.copy_term(place).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_ui::{InputEvent, Modifiers, MouseButton, Rect};
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let host = MockProcessHost::new().installed("claude").on("/usr/bin/claude", MockRun::ok(""));
        let mut ide = Ide::new(test_services_with(MemoryFs::new().with_file("/w/a.rs", ""), host));
        ide.open_folder("/w").unwrap();
        ide.select_agent("claude-terminal").unwrap();
        let (line, cell) = (ide.metrics.line, ide.metrics.cell);
        ide.layout_agent(Rect::new(0.0, 0.0, 40.0 * cell + 16.0, crate::agent_page::HEADER + 6.0 * line + 16.0));
        ide.agent.term.session.as_mut().unwrap().feed("one two\r\nthree four\r\nfive".as_bytes());
        ide
    }

    fn cell(ide: &Ide, row: usize, column: usize) -> Point {
        let area = ide.agent.page.rects.term;
        Point::new(area.x + column as f32 * ide.metrics.cell, area.y + (row as f32 + 0.5) * ide.metrics.line)
    }

    fn press_c(ide: &mut Ide) {
        ide.agent_key(&KeyPress { key: Key::Char('c'), modifiers: Modifiers::CTRL, text: None });
    }

    #[test]
    fn dragging_selects_and_ctrl_c_copies() {
        let mut ide = ide();
        ide.press_terminal(TermPlace::Agent, cell(&ide, 0, 4), 1);
        ide.handle_input(InputEvent::MouseMove { position: cell(&ide, 1, 5) });
        press_c(&mut ide);
        assert_eq!(ide.services.clipboard.get().as_deref(), Some("two\nthree"));
        assert!(ide.agent.term.session.as_ref().unwrap().selection.is_none(), "the next Ctrl+C is the program's");
        ide.handle_input(InputEvent::MouseUp { position: cell(&ide, 1, 5), button: MouseButton::Left });
        assert!(ide.input.dragging.is_none());
    }

    #[test]
    fn two_clicks_select_a_word_and_three_a_line() {
        let mut ide = ide();
        ide.press_terminal(TermPlace::Agent, cell(&ide, 1, 7), 2);
        press_c(&mut ide);
        assert_eq!(ide.services.clipboard.get().as_deref(), Some("four"));
        ide.press_terminal(TermPlace::Agent, cell(&ide, 1, 7), 3);
        press_c(&mut ide);
        assert_eq!(ide.services.clipboard.get().as_deref(), Some("three four"));
    }

    #[test]
    fn a_selection_stays_on_its_text_when_more_is_written() {
        let mut ide = ide();
        ide.press_terminal(TermPlace::Agent, cell(&ide, 0, 0), 3);
        ide.agent.term.session.as_mut().unwrap().feed("\r\nx".repeat(20).as_bytes());
        ide.copy_term(TermPlace::Agent).unwrap();
        assert_eq!(ide.services.clipboard.get().as_deref(), Some("one two"));
    }
}
