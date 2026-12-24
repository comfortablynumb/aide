use crate::display::{offset_for_visual_column, visual_column};
use crate::folds::Folds;
use crate::snippet::Tour;
use crate::wrap::{is_long, LineRows, Wrap};
use aide_text::{Change, Point, Rope, RopeExt, SelectionSet};

/// Per-view state: selections and scroll position, in lines and columns.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub selections: SelectionSet,
    pub scroll_line: usize,
    /// Rows of that line above the view, when it is wrapped.
    pub scroll_row: usize,
    pub scroll_column: usize,
    pub visible_lines: usize,
    pub visible_columns: usize,
    /// Lines wider than this are shown on several rows.
    pub wrap: Option<Wrap>,
    /// Whether this view wraps lines, when that was chosen for it.
    pub wrap_choice: Option<bool>,
    /// Lines kept between the caret and the top of the view, which may
    /// have headers pinned over it.
    pub top_margin: usize,
    /// The blocks that are folded.
    pub folds: Folds,
    /// The places of the snippet being filled in.
    pub(crate) tour: Option<Tour>,
    /// The selections before and after each growing step, to go back.
    pub(crate) grown: Vec<(SelectionSet, SelectionSet)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            selections: SelectionSet::default(),
            scroll_line: 0,
            scroll_row: 0,
            wrap: None,
            wrap_choice: None,
            scroll_column: 0,
            visible_lines: 40,
            visible_columns: 120,
            top_margin: SCROLL_MARGIN,
            folds: Folds::default(),
            tour: None,
            grown: Vec::new(),
        }
    }
}

pub const SCROLL_MARGIN: usize = 3;

/// A row of the view: row number `row` of a line, which has one row
/// unless it is wrapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowAt {
    pub line: usize,
    pub row: usize,
}

impl View {
    /// The rows `line` is shown on.
    pub fn rows_of(&self, rope: &Rope, line: usize) -> LineRows {
        LineRows::of(rope, line, self.wrap)
    }

    /// The row at the top of the view.
    pub fn top(&self) -> RowAt {
        RowAt { line: self.scroll_line, row: self.scroll_row }
    }

    fn set_top(&mut self, top: RowAt) {
        (self.scroll_line, self.scroll_row) = (top.line, top.row);
    }

    /// Wraps lines as `wrap` says from now on, or not at all. The caret
    /// stays in view when it was.
    pub fn set_wrap(&mut self, wrap: Option<Wrap>, rope: &Rope) {
        if self.wrap == wrap {
            return;
        }

        let caret = rope.offset_to_point(self.selections.primary().head).line;
        let seen = (self.scroll_line..self.end_line(rope)).contains(&caret);
        self.wrap = wrap;
        self.clamp_scroll(rope);

        if seen {
            self.reveal_cursor(rope);
        }
    }

    /// The row `rows` rows below `from`, or above it when negative, no
    /// further than the first and the last one.
    pub fn walk(&self, rope: &Rope, from: RowAt, rows: isize) -> RowAt {
        let last = rope.line_count().saturating_sub(1);

        if self.wrap.is_none() {
            return RowAt { line: self.folds.shown(self.folds.step(from.line, rows).min(last)), row: 0 };
        }

        let mut line = from.line;
        let mut row = from.row as isize + rows;

        while row < 0 && line > 0 {
            line = self.folds.step(line, -1);
            row += self.rows_of(rope, line).count() as isize;
        }

        let mut row = row.max(0) as usize;

        loop {
            let count = self.rows_of(rope, line).count();
            let next = self.folds.step(line, 1);

            if row < count || next > last {
                return RowAt { line, row: row.min(count - 1) };
            }

            row -= count;
            line = next;
        }
    }

    /// The row the character at `offset` is shown on.
    pub fn row_at(&self, rope: &Rope, offset: usize) -> RowAt {
        let point = rope.offset_to_point(offset);
        let line = self.folds.shown(point.line);
        let row = if line == point.line { self.rows_of(rope, line).row_of_column(point.column) } else { 0 };
        RowAt { line, row }
    }

    /// The cell of its line that a wrapped view shows `point` at.
    pub fn cell_of(&self, rope: &Rope, point: Point) -> usize {
        match self.wrap.filter(|_| !is_long(rope, point.line)) {
            Some(wrap) => visual_column(&rope.line_prefix(point.line, point.column), point.column, wrap.tab_width),
            None => point.column,
        }
    }

    /// The character of `line` that a wrapped view shows at `cell`.
    pub fn column_at(&self, rope: &Rope, line: usize, cell: usize) -> usize {
        match self.wrap.filter(|_| !is_long(rope, line)) {
            // No line has more characters than cells.
            Some(wrap) => offset_for_visual_column(&rope.line_prefix(line, cell.saturating_add(1)), cell, wrap.tab_width),
            None => cell.min(rope.line_len(line)),
        }
    }

    /// Keeps what belongs to places of the text on them after changes.
    pub fn follow(&mut self, changes: &[Change]) {
        self.folds.follow(changes);

        if self.tour.as_mut().is_some_and(|tour| !tour.follow(changes)) {
            self.tour = None;
        }
    }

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
        self.clamp_scroll(rope);
        let head = self.selections.primary().head;
        let fitting = |margin: usize| margin.min(self.visible_lines.saturating_sub(1) / 2) as isize;
        let (margin, above) = (fitting(SCROLL_MARGIN), fitting(self.top_margin));
        let below = self.visible_lines as isize - margin - 1;
        let caret = self.row_at(rope, head);

        if caret < self.walk(rope, self.top(), above) {
            self.set_top(self.walk(rope, caret, -above));
        } else if caret > self.walk(rope, self.top(), below) {
            self.set_top(self.walk(rope, caret, -below));
        }

        self.reveal_column(rope.offset_to_point(head).column);
    }

    /// Scrolls so the primary caret sits in the middle of the view.
    pub fn center_cursor(&mut self, rope: &Rope) {
        self.unfold_carets(rope);
        let head = self.selections.primary().head;
        self.set_top(self.walk(rope, self.row_at(rope, head), -((self.visible_lines / 2) as isize)));
        self.reveal_column(rope.offset_to_point(head).column);
    }

    /// One past the last line that can be seen, a cut off one included.
    pub fn end_line(&self, rope: &Rope) -> usize {
        self.walk(rope, self.top(), self.visible_lines as isize).line + 1
    }

    /// The lines on screen, from the top, without the folded ones.
    pub fn lines_in_view(&self, rope: &Rope) -> impl Iterator<Item = usize> + '_ {
        (self.scroll_line..self.end_line(rope)).filter(|line| !self.folds.is_hidden(*line))
    }

    /// Scrolls sideways, no further than the longest line in view.
    pub fn scroll_columns(&mut self, delta: isize, rope: &Rope) {
        if self.wrap.is_some() {
            return;
        }

        let longest = self.lines_in_view(rope).map(|line| rope.line_len(line)).max().unwrap_or(0);
        let limit = (longest + 4).saturating_sub(self.visible_columns).max(self.scroll_column.min(longest));
        self.scroll_column = (self.scroll_column as isize + delta).clamp(0, limit as isize) as usize;
    }

    /// Scrolls by `delta` rows, keeping the last line reachable.
    pub fn scroll_by(&mut self, delta: isize, rope: &Rope) {
        self.clamp_scroll(rope);
        self.set_top(self.walk(rope, self.top(), delta));
    }

    /// Puts `line` at the top of the view.
    pub fn scroll_to(&mut self, line: usize, rope: &Rope) {
        self.set_top(RowAt { line, row: 0 });
        self.clamp_scroll(rope);
    }

    pub fn clamp_scroll(&mut self, rope: &Rope) {
        self.scroll_line = self.folds.shown(self.scroll_line.min(rope.line_count().saturating_sub(1)));

        match self.wrap {
            Some(_) => (self.scroll_row, self.scroll_column) = (self.scroll_row.min(self.rows_of(rope, self.scroll_line).count() - 1), 0),
            None => self.scroll_row = 0,
        }
    }

    fn reveal_column(&mut self, column: usize) {
        if self.wrap.is_some() {
            return;
        }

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

    #[test]
    fn wrapped_lines_scroll_row_by_row() {
        let rope = Rope::from_str(&format!("{}\nshort\n", "word ".repeat(40)));
        let mut view = View { visible_lines: 5, ..View::default() };
        view.set_wrap(Some(Wrap { width: 20, tab_width: 4 }), &rope);
        view.scroll_by(3, &rope);
        assert_eq!((view.top(), view.end_line(&rope)), (RowAt { line: 0, row: 3 }, 1));
        view.scroll_by(7, &rope);
        assert_eq!((view.top(), view.end_line(&rope)), (RowAt { line: 1, row: 0 }, 3), "ten rows, then the next line");
        view.scroll_by(-1, &rope);
        assert_eq!(view.top(), RowAt { line: 0, row: 9 });
        view.scroll_by(-50, &rope);
        assert_eq!(view.top(), RowAt { line: 0, row: 0 });
        view.selections = SelectionSet::single(Selection::cursor(160));
        view.reveal_cursor(&rope);
        assert_eq!((view.top(), view.scroll_column), (RowAt { line: 0, row: 6 }, 0), "the caret is on row 8 of the line");
        view.set_wrap(None, &rope);
        assert_eq!((view.top(), view.scroll_column > 0), (RowAt { line: 0, row: 0 }, true));
    }
}
