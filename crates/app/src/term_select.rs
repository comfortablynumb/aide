//! Selecting text in the terminal of the Agent tab with the mouse, and
//! copying it.

use crate::agent_term::TermSession;
use crate::ide::{Focus, Ide};
use crate::target::Target;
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

fn text_of(cells: &[Cell]) -> String {
    cells.iter().filter(|cell| !cell.is_spacer()).map(|cell| cell.ch).collect()
}

/// The columns of the word at `column`: up to the next blanks.
fn word_at(cells: &[Cell], column: usize) -> Range<usize> {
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

    fn cells(&self, line: usize) -> &[Cell] {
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
    fn term_place(&self, position: Point) -> Option<Place> {
        let session = self.agent.term.session.as_ref()?;
        let area = self.agent.page.rects.term;
        let (rows, cols) = session.screen.size();
        let row = ((position.y - area.y) / self.metrics.line).floor().clamp(0.0, rows.saturating_sub(1) as f32);
        let column = ((position.x - area.x) / self.metrics.cell).round().clamp(0.0, cols as f32);
        Some((session.first_line() + row as usize, column as usize))
    }

    /// A press on the terminal starts a selection; two clicks select a
    /// word, three a line.
    pub(crate) fn press_terminal(&mut self, position: Point, clicks: u8) {
        let Some(place) = self.term_place(position) else {
            return;
        };
        self.input.dragging = Some(Target::AgentArea);

        if let Some(session) = self.agent.term.session.as_mut() {
            let cells = session.cells(place.0);
            let columns = match clicks {
                2 => word_at(cells, place.1),
                3 => 0..cells.len(),
                _ => place.1..place.1,
            };
            session.selection = Some(TermSelection { anchor: (place.0, columns.start), head: (place.0, columns.end) });
        }
    }

    pub(crate) fn drag_terminal(&mut self, position: Point) {
        let area = self.agent.page.rects.term;

        // Past an edge the view follows.
        if position.y < area.y {
            self.scroll_agent_terminal(-1);
        } else if position.y > area.bottom() {
            self.scroll_agent_terminal(1);
        }

        if let Some((place, selection)) = self.term_place(position).zip(self.agent.term.session.as_mut().and_then(|session| session.selection.as_mut())) {
            selection.head = place;
        }
    }

    /// Copies what is selected in the terminal and drops the selection.
    pub fn copy_agent_terminal(&mut self) -> Result<(), String> {
        let session = self.agent.term.session.as_mut().ok_or("no agent runs in a terminal")?;
        let text = session.selected_text().ok_or("nothing is selected in the terminal")?;
        session.selection = None;
        self.services.clipboard.set(&text);
        self.set_status("Copied");
        self.request_redraw();
        Ok(())
    }

    /// Ctrl+C with a selection, Ctrl+Shift+C and Cmd+C copy. Without a
    /// selection Ctrl+C is the program's.
    pub(crate) fn terminal_copy_key(&mut self, press: &KeyPress) -> bool {
        let here = self.focus == Focus::Panel("agent".into());
        let copies = matches!(press.key, Key::Char('c' | 'C')) && (press.modifiers.ctrl || press.modifiers.meta) && !press.modifiers.alt;
        let selected = self.agent.term.session.as_ref().is_some_and(|session| session.selected_text().is_some());
        here && copies && selected && self.copy_agent_terminal().is_ok()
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
        ide.press_terminal(cell(&ide, 0, 4), 1);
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
        ide.press_terminal(cell(&ide, 1, 7), 2);
        press_c(&mut ide);
        assert_eq!(ide.services.clipboard.get().as_deref(), Some("four"));
        ide.press_terminal(cell(&ide, 1, 7), 3);
        press_c(&mut ide);
        assert_eq!(ide.services.clipboard.get().as_deref(), Some("three four"));
    }

    #[test]
    fn a_selection_stays_on_its_text_when_more_is_written() {
        let mut ide = ide();
        ide.press_terminal(cell(&ide, 0, 0), 3);
        ide.agent.term.session.as_mut().unwrap().feed("\r\nx".repeat(20).as_bytes());
        ide.copy_agent_terminal().unwrap();
        assert_eq!(ide.services.clipboard.get().as_deref(), Some("one two"));
    }
}
