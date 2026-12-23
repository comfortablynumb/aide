use crate::folds::Folds;
use aide_text::{Rope, RopeExt, SelectionSet};

/// Per-view state: selections and scroll position, in lines and columns.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub selections: SelectionSet,
    pub scroll_line: usize,
    pub scroll_column: usize,
    pub visible_lines: usize,
    pub visible_columns: usize,
    /// The blocks that are folded.
    pub folds: Folds,
    /// The selections before and after each growing step, to go back.
    pub(crate) grown: Vec<(SelectionSet, SelectionSet)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            selections: SelectionSet::default(),
            scroll_line: 0,
            scroll_column: 0,
            visible_lines: 40,
            visible_columns: 120,
            folds: Folds::default(),
            grown: Vec::new(),
        }
    }
}

const SCROLL_MARGIN: usize = 3;

impl View {
    /// Opens the folds the carets are in.
    fn unfold_carets(&mut self, rope: &Rope) {
        if self.folds.is_empty() {
            return;
        }

        for selection in self.selections.items() {
            self.folds.reveal(rope.offset_to_point(selection.head).line);
        }
    }

    /// Scrolls the least amount that brings the primary cursor into view.
    pub fn reveal_cursor(&mut self, rope: &Rope) {
        self.unfold_carets(rope);
        let point = rope.offset_to_point(self.selections.primary().head);
        let margin = SCROLL_MARGIN.min(self.visible_lines.saturating_sub(1) / 2);
        let (row, top) = (self.folds.row_of(point.line), self.folds.row_of(self.scroll_line));

        if row < top + margin {
            self.scroll_line = self.folds.line_of_row(row.saturating_sub(margin));
        } else if row + margin + 1 > top + self.visible_lines {
            self.scroll_line = self.folds.line_of_row(row + margin + 1 - self.visible_lines);
        }

        self.reveal_column(point.column);
        self.clamp_scroll(rope);
    }

    /// Scrolls so the primary caret sits in the middle of the view.
    pub fn center_cursor(&mut self, rope: &Rope) {
        self.unfold_carets(rope);
        let point = rope.offset_to_point(self.selections.primary().head);
        self.scroll_line = self.folds.step(point.line, -((self.visible_lines / 2) as isize));
        self.reveal_column(point.column);
        self.clamp_scroll(rope);
    }

    /// One past the last line that can be seen, a cut off one included.
    pub fn end_line(&self, rope: &Rope) -> usize {
        self.folds.step(self.scroll_line, self.visible_lines as isize + 1).min(rope.line_count())
    }

    /// The lines on screen, from the top, without the folded ones.
    pub fn lines_in_view(&self, rope: &Rope) -> impl Iterator<Item = usize> + '_ {
        (self.scroll_line..self.end_line(rope)).filter(|line| !self.folds.is_hidden(*line))
    }

    /// Scrolls sideways, no further than the longest line in view.
    pub fn scroll_columns(&mut self, delta: isize, rope: &Rope) {
        let longest = self.lines_in_view(rope).map(|line| rope.line_len(line)).max().unwrap_or(0);
        let limit = (longest + 4).saturating_sub(self.visible_columns).max(self.scroll_column.min(longest));
        self.scroll_column = (self.scroll_column as isize + delta).clamp(0, limit as isize) as usize;
    }

    /// Scrolls by `delta` lines, keeping the last line reachable.
    pub fn scroll_by(&mut self, delta: isize, rope: &Rope) {
        self.scroll_line = self.folds.step(self.scroll_line, delta);
        self.clamp_scroll(rope);
    }

    pub fn clamp_scroll(&mut self, rope: &Rope) {
        self.scroll_line = self.folds.shown(self.scroll_line.min(rope.line_count().saturating_sub(1)));
    }

    fn reveal_column(&mut self, column: usize) {
        if column < self.scroll_column {
            self.scroll_column = column;
        }

        if column + 4 > self.scroll_column + self.visible_columns {
            self.scroll_column = column + 4 - self.visible_columns;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_text::Selection;

    fn rope() -> Rope {
        Rope::from_str(&"line\n".repeat(200))
    }

    #[test]
    fn reveals_cursor_below_and_above() {
        let rope = rope();
        let mut view = View { visible_lines: 20, ..View::default() };
        view.selections = SelectionSet::single(Selection::cursor(rope.line_start(100)));
        view.reveal_cursor(&rope);
        assert_eq!(view.scroll_line, 84);
        view.selections = SelectionSet::single(Selection::cursor(rope.line_start(10)));
        view.reveal_cursor(&rope);
        assert_eq!(view.scroll_line, 7);
    }

    #[test]
    fn scrolls_sideways_up_to_the_longest_line_in_view() {
        let rope = Rope::from_str(&format!("{}\nshort\n", "x".repeat(200)));
        let mut view = View { visible_columns: 80, ..View::default() };
        view.scroll_columns(500, &rope);
        assert_eq!(view.scroll_column, 124);
        view.scroll_columns(-10, &rope);
        assert_eq!(view.scroll_column, 114);
        view.scroll_columns(-500, &rope);
        assert_eq!(view.scroll_column, 0);
    }

    #[test]
    fn scroll_is_clamped() {
        let rope = rope();
        let mut view = View::default();
        view.scroll_by(-5, &rope);
        assert_eq!(view.scroll_line, 0);
        view.scroll_by(10_000, &rope);
        assert_eq!(view.scroll_line, 200);
    }
}
