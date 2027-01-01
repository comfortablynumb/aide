//! The cells of one screen (the main one or the alternate one), the
//! cursor, and the region that scrolls.

use crate::cell::Cell;

/// Which part of a line or of the screen an erase covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Erase {
    /// From the cursor to the end.
    After,
    /// From the start to the cursor.
    Before,
    All,
}

impl Erase {
    pub fn from_param(param: u16) -> Option<Self> {
        match param {
            0 => Some(Self::After),
            1 => Some(Self::Before),
            2 | 3 => Some(Self::All),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grid {
    pub lines: Vec<Vec<Cell>>,
    pub cols: usize,
    pub row: usize,
    pub col: usize,
    /// First and last line of the region that scrolls.
    pub top: usize,
    pub bottom: usize,
    /// The cursor stands after the last column: the next character
    /// starts a new line.
    wrap_pending: bool,
    saved: (usize, usize),
}

impl Grid {
    pub fn new(rows: usize, cols: usize) -> Self {
        let (rows, cols) = (rows.max(1), cols.max(1));
        Self { lines: vec![vec![Cell::BLANK; cols]; rows], cols, row: 0, col: 0, top: 0, bottom: rows - 1, wrap_pending: false, saved: (0, 0) }
    }

    pub fn rows(&self) -> usize {
        self.lines.len()
    }

    /// Puts the cursor at a line and a column, kept inside the screen.
    pub fn move_to(&mut self, row: usize, col: usize) {
        self.row = row.min(self.rows() - 1);
        self.col = col.min(self.cols - 1);
        self.wrap_pending = false;
    }

    /// Moves the cursor by lines and columns; it stops at the edges of
    /// the screen and, moving by lines, at those of the scroll region.
    pub fn move_by(&mut self, rows: isize, cols: isize) {
        let (low, high) = if (self.top..=self.bottom).contains(&self.row) { (self.top, self.bottom) } else { (0, self.rows() - 1) };
        let row = (self.row as isize + rows).clamp(low as isize, high as isize) as usize;
        let col = (self.col as isize + cols).clamp(0, self.cols as isize - 1) as usize;
        self.move_to(row, col);
    }

    pub fn save_cursor(&mut self) {
        self.saved = (self.row, self.col);
    }

    pub fn restore_cursor(&mut self) {
        self.move_to(self.saved.0, self.saved.1);
    }

    /// Sets the lines that scroll; an empty or reversed range means the
    /// whole screen. The cursor goes home.
    pub fn set_region(&mut self, top: usize, bottom: usize) {
        let last = self.rows() - 1;
        (self.top, self.bottom) = if top < bottom.min(last) { (top, bottom.min(last)) } else { (0, last) };
        self.move_to(0, 0);
    }

    /// Scrolls the region up by `count` lines, filling with `blank`.
    /// Returns the lines that left the screen at its top, for the
    /// history: only when the region starts at the first line.
    pub fn scroll_up(&mut self, count: usize, blank: Cell) -> Vec<Vec<Cell>> {
        let count = count.min(self.bottom - self.top + 1);
        let gone: Vec<Vec<Cell>> = self.lines.drain(self.top..self.top + count).collect();

        for _ in 0..count {
            self.lines.insert(self.bottom + 1 - count, vec![blank; self.cols]);
        }

        if self.top == 0 {
            gone
        } else {
            Vec::new()
        }
    }

    /// Scrolls the region down by `count` lines.
    pub fn scroll_down(&mut self, count: usize, blank: Cell) {
        let count = count.min(self.bottom - self.top + 1);
        self.lines.drain(self.bottom + 1 - count..=self.bottom);

        for _ in 0..count {
            self.lines.insert(self.top, vec![blank; self.cols]);
        }
    }

    /// Moves the cursor a line down, scrolling at the bottom of the
    /// region. Returns the line that left the screen, if one did.
    pub fn line_feed(&mut self, blank: Cell) -> Vec<Vec<Cell>> {
        self.wrap_pending = false;

        if self.row == self.bottom {
            return self.scroll_up(1, blank);
        }

        self.row = (self.row + 1).min(self.rows() - 1);
        Vec::new()
    }

    /// Moves the cursor a line up, scrolling down at the top of the region.
    pub fn reverse_index(&mut self, blank: Cell) {
        self.wrap_pending = false;

        if self.row == self.top {
            self.scroll_down(1, blank);
        } else {
            self.row = self.row.saturating_sub(1);
        }
    }

    /// Writes a character `width` cells wide at the cursor, wrapping to
    /// the next line when the line is full and `wrap` is on. Returns
    /// the line that left the screen, if one did.
    pub fn put(&mut self, cell: Cell, width: usize, wrap: bool) -> Vec<Vec<Cell>> {
        let mut gone = Vec::new();

        if wrap && (self.wrap_pending || self.col + width > self.cols) {
            self.lines[self.row][self.cols - 1].wraps = true;
            self.col = 0;
            gone = self.line_feed(Cell::erased(cell.style));
        }

        self.col = self.col.min(self.cols - width.min(self.cols));
        let line = &mut self.lines[self.row];
        line[self.col] = cell;

        if width == 2 && self.col + 1 < self.cols {
            line[self.col + 1] = Cell::new('\0', cell.style);
        }

        self.wrap_pending = self.col + width >= self.cols;
        self.col = (self.col + width).min(self.cols - 1);
        gone
    }

    /// Blanks a part of the line of the cursor.
    pub fn erase_line(&mut self, part: Erase, blank: Cell) {
        let (from, to) = match part {
            Erase::After => (self.col, self.cols),
            Erase::Before => (0, self.col + 1),
            Erase::All => (0, self.cols),
        };
        self.lines[self.row][from..to.min(self.cols)].fill(blank);
        self.wrap_pending = false;
    }

    pub fn erase_display(&mut self, part: Erase, blank: Cell) {
        let rows = match part {
            Erase::After => self.row + 1..self.rows(),
            Erase::Before => 0..self.row,
            Erase::All => 0..self.rows(),
        };

        for line in &mut self.lines[rows] {
            line.fill(blank);
        }

        if part != Erase::All {
            self.erase_line(part, blank);
        }
    }

    /// Inserts `count` blank lines at the cursor, inside the region.
    pub fn insert_lines(&mut self, count: usize, blank: Cell) {
        if (self.top..=self.bottom).contains(&self.row) {
            let top = std::mem::replace(&mut self.top, self.row);
            self.scroll_down(count, blank);
            self.top = top;
        }
    }

    /// Deletes `count` lines at the cursor, inside the region.
    pub fn delete_lines(&mut self, count: usize, blank: Cell) {
        if (self.top..=self.bottom).contains(&self.row) {
            let top = std::mem::replace(&mut self.top, self.row);
            // Lines deleted in the middle of the screen are not history.
            let count = count.min(self.bottom - self.top + 1);
            self.lines.drain(self.top..self.top + count);

            for _ in 0..count {
                self.lines.insert(self.bottom + 1 - count, vec![blank; self.cols]);
            }

            self.top = top;
        }
    }

    /// Opens room for `count` characters at the cursor.
    pub fn insert_chars(&mut self, count: usize, blank: Cell) {
        let count = count.min(self.cols - self.col);
        let line = &mut self.lines[self.row];
        line.truncate(self.cols - count);

        for _ in 0..count {
            line.insert(self.col, blank);
        }
    }

    /// Deletes `count` characters at the cursor; the rest moves left.
    pub fn delete_chars(&mut self, count: usize, blank: Cell) {
        let count = count.min(self.cols - self.col);
        let line = &mut self.lines[self.row];
        line.drain(self.col..self.col + count);
        line.resize(self.cols, blank);
    }

    /// Blanks `count` characters from the cursor on.
    pub fn erase_chars(&mut self, count: usize, blank: Cell) {
        let to = (self.col + count).min(self.cols);
        self.lines[self.row][self.col..to].fill(blank);
    }

    /// The next tab stop: every eighth column.
    pub fn tab(&mut self) {
        self.col = ((self.col / 8 + 1) * 8).min(self.cols - 1);
    }

    /// Gives the screen a new size. Lines are cut or filled on the
    /// right. With fewer lines, those above the cursor go first: they
    /// are returned for the history.
    pub fn resize(&mut self, rows: usize, cols: usize) -> Vec<Vec<Cell>> {
        let (rows, cols) = (rows.max(1), cols.max(1));
        let mut gone = Vec::new();

        while self.lines.len() > rows {
            if self.row > 0 && self.row >= rows - 1 {
                gone.push(self.lines.remove(0));
                self.row -= 1;
            } else {
                self.lines.pop();
            }
        }

        for line in &mut self.lines {
            line.resize(cols, Cell::BLANK);
        }

        self.lines.resize(rows, vec![Cell::BLANK; cols]);
        self.cols = cols;
        (self.top, self.bottom) = (0, rows - 1);
        self.move_to(self.row, self.col);
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::Style;

    fn cell(ch: char) -> Cell {
        Cell::new(ch, Style::default())
    }

    fn text(grid: &Grid) -> Vec<String> {
        grid.lines.iter().map(|line| line.iter().map(|cell| cell.ch).collect::<String>().trim_end().to_string()).collect()
    }

    fn write(grid: &mut Grid, text: &str) -> usize {
        text.chars().map(|ch| grid.put(cell(ch), 1, true).len()).sum()
    }

    #[test]
    fn text_wraps_at_the_last_column_and_scrolls_at_the_last_line() {
        let mut grid = Grid::new(2, 4);
        assert_eq!(write(&mut grid, "abcd"), 0);
        assert_eq!((grid.row, grid.col), (0, 3), "the cursor waits at the edge");
        assert_eq!(write(&mut grid, "efghi"), 1, "the first line left the screen");
        assert_eq!(text(&grid), ["efgh", "i"]);
    }

    #[test]
    fn only_the_region_scrolls() {
        let mut grid = Grid::new(4, 3);

        for (row, name) in ["a", "b", "c", "d"].iter().enumerate() {
            grid.move_to(row, 0);
            write(&mut grid, name);
        }

        grid.set_region(1, 2);
        grid.move_to(2, 0);
        assert!(grid.line_feed(Cell::BLANK).is_empty(), "what scrolls inside the screen is not history");
        assert_eq!(text(&grid), ["a", "c", "", "d"]);
        grid.move_to(1, 0);
        grid.reverse_index(Cell::BLANK);
        assert_eq!(text(&grid), ["a", "", "c", "d"]);
        grid.insert_lines(1, Cell::BLANK);
        assert_eq!(text(&grid), ["a", "", "", "d"]);
    }

    #[test]
    fn parts_of_lines_are_erased_inserted_and_deleted() {
        let mut grid = Grid::new(2, 6);
        write(&mut grid, "abcdef");
        grid.move_to(0, 2);
        grid.delete_chars(2, Cell::BLANK);
        assert_eq!(text(&grid)[0], "abef");
        grid.insert_chars(1, Cell::BLANK);
        assert_eq!(text(&grid)[0], "ab ef");
        grid.erase_chars(2, Cell::BLANK);
        assert_eq!(text(&grid)[0], "ab  f");
        grid.erase_line(Erase::Before, Cell::BLANK);
        assert_eq!(text(&grid)[0], "    f");
        grid.erase_display(Erase::All, Cell::BLANK);
        assert_eq!(text(&grid), ["", ""]);
    }

    #[test]
    fn a_smaller_screen_keeps_the_line_of_the_cursor() {
        let mut grid = Grid::new(4, 4);

        for name in ["a", "b", "c"] {
            write(&mut grid, name);
            grid.col = 0;
            grid.line_feed(Cell::BLANK);
        }

        let gone = grid.resize(2, 3);
        assert_eq!((gone.len(), text(&grid), grid.row, grid.cols), (2, vec!["c".to_string(), String::new()], 1, 3));
        grid.resize(3, 5);
        assert_eq!((grid.rows(), grid.lines[2].len(), grid.bottom), (3, 5, 2));
    }
}
