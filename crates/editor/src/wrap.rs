//! Word wrap: how a line of the text is broken into rows when it is wider
//! than the view. Rows are worked out from the line alone and only for
//! the lines in view, so a file of any size costs the same.

use aide_text::{Rope, RopeExt};
use std::ops::Range;

/// Lines with more characters are cut every so many cells instead of
/// between words, without walking them.
const LONG_LINE: usize = 10_000;
/// Rows are never narrower than this.
const MIN_WIDTH: usize = 10;

/// Whether `line` is too long to be walked: each of its characters, tabs
/// too, takes one cell when it is wrapped.
pub(crate) fn is_long(rope: &Rope, line: usize) -> bool {
    rope.line_len(line) > LONG_LINE
}

/// How wide the rows are, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wrap {
    pub width: usize,
    pub tab_width: usize,
}

/// One row of a line. Cells are counted from the start of the line, tabs
/// expanded; the row is drawn `indent` cells from the left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub chars: Range<usize>,
    pub cells: Range<usize>,
    pub indent: usize,
}

/// The rows of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineRows {
    /// The line is not wrapped.
    One,
    /// A very long line, cut every `width` characters.
    Even {
        width: usize,
        len: usize,
    },
    Broken(Vec<Row>),
}

impl LineRows {
    pub fn of(rope: &Rope, line: usize, wrap: Option<Wrap>) -> Self {
        let Some(wrap) = wrap else {
            return Self::One;
        };
        let (width, len) = (wrap.width.max(MIN_WIDTH), rope.line_len(line));

        if is_long(rope, line) {
            return Self::Even { width, len };
        }

        if len <= width && !rope.line_has_tab(line, len) {
            return Self::One;
        }

        let rows = break_line(&rope.line_text(line), Wrap { width, ..wrap });

        if rows.len() < 2 {
            Self::One
        } else {
            Self::Broken(rows)
        }
    }

    pub fn is_wrapped(&self) -> bool {
        *self != Self::One
    }

    pub fn count(&self) -> usize {
        match self {
            Self::One => 1,
            Self::Even { width, len } => len.div_ceil(*width),
            Self::Broken(rows) => rows.len(),
        }
    }

    /// Row number `index`, the last one when there are fewer.
    pub fn row(&self, index: usize) -> Row {
        let index = index.min(self.count() - 1);

        match self {
            Self::One => Row { chars: 0..usize::MAX, cells: 0..usize::MAX, indent: 0 },
            Self::Even { width, len } => {
                let cut = index * width..((index + 1) * width).min(*len);
                Row { chars: cut.clone(), cells: cut, indent: 0 }
            }
            Self::Broken(rows) => rows[index].clone(),
        }
    }

    /// The row that the character at `column` is on.
    pub fn row_of_column(&self, column: usize) -> usize {
        match self {
            Self::One => 0,
            Self::Even { width, .. } => (column / width).min(self.count() - 1),
            Self::Broken(rows) => rows.partition_point(|row| row.chars.start <= column).max(1) - 1,
        }
    }

    /// The cell of the line under cell `x` of row `index`. Past the end of
    /// a row it is the last one there: the next would be on the row below.
    pub fn cell_at(&self, index: usize, x: usize) -> usize {
        let row = self.row(index);
        let last = if index + 1 < self.count() { row.cells.end - 1 } else { usize::MAX };
        (row.cells.start + x.saturating_sub(row.indent)).min(last)
    }
}

/// Breaks `text` after white space, or inside a word that is wider than a
/// row. The rows after the first are indented like the line.
fn break_line(text: &str, wrap: Wrap) -> Vec<Row> {
    let indent = text.chars().take_while(|c| c.is_whitespace()).fold(0, |cell, c| cell + cells_of(c, cell, wrap.tab_width)).min(wrap.width / 2);
    let mut rows: Vec<Row> = Vec::new();
    // Where the row begins, and where it can end: (character, cell).
    let (mut start, mut chance, mut at) = ((0, 0), (0, 0), (0, 0));

    for c in text.chars() {
        let next = (at.0 + 1, at.1 + cells_of(c, at.1, wrap.tab_width));

        // White space may hang over the edge, so words begin the rows.
        while !c.is_whitespace() && next.1 - start.1 > wrap.width - row_indent(&rows, indent) {
            let end = if chance.0 > start.0 { chance } else { at };

            if end == start {
                break;
            }

            rows.push(Row { chars: start.0..end.0, cells: start.1..end.1, indent: row_indent(&rows, indent) });
            start = end;
        }

        if c.is_whitespace() {
            chance = next;
        }

        at = next;
    }

    rows.push(Row { chars: start.0..at.0, cells: start.1..at.1, indent: row_indent(&rows, indent) });
    rows
}

/// The indentation of the row after `rows`.
fn row_indent(rows: &[Row], indent: usize) -> usize {
    if rows.is_empty() {
        0
    } else {
        indent
    }
}

fn cells_of(c: char, cell: usize, tab_width: usize) -> usize {
    crate::display::char_width(c, cell, tab_width.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, width: usize) -> LineRows {
        LineRows::of(&Rope::from_str(text), 0, Some(Wrap { width, tab_width: 4 }))
    }

    fn parts(text: &str, width: usize) -> Vec<(String, usize)> {
        let rows = rows(text, width);
        let part = |row: Row| (text.chars().skip(row.chars.start).take(row.chars.len()).collect(), row.indent);
        (0..rows.count()).map(|index| part(rows.row(index))).collect()
    }

    #[test]
    fn lines_break_between_words() {
        assert_eq!(rows("short", 12), LineRows::One);
        assert_eq!(parts("one two three four", 10), [("one two ".into(), 0), ("three four".into(), 0)]);
        assert_eq!(parts("abcdefghijklmnop", 10), [("abcdefghij".into(), 0), ("klmnop".into(), 0)], "a word wider than a row is cut");
        assert_eq!(parts("0123456789  next", 10), [("0123456789  ".into(), 0), ("next".into(), 0)], "white space hangs over the edge");
    }

    #[test]
    fn rows_are_indented_like_their_line() {
        assert_eq!(parts("    one two three", 12), [("    one two ".into(), 0), ("three".into(), 4)]);
        let tabbed = rows("\tone two three", 12);
        assert_eq!((tabbed.row(1).cells, tabbed.row(1).chars), (12..17, 9..14), "cells count what a tab takes");
    }

    #[test]
    fn places_are_found_on_their_row() {
        let rows = rows("one two three four", 10);
        assert_eq!([0, 7, 8, 18].map(|column| rows.row_of_column(column)), [0, 0, 1, 1]);
        assert_eq!((rows.cell_at(0, 3), rows.cell_at(0, 50), rows.cell_at(1, 2), rows.cell_at(1, 50)), (3, 7, 10, 58));
    }

    #[test]
    fn very_long_lines_are_cut_evenly() {
        let rows = rows(&"x y ".repeat(5000), 100);
        assert_eq!((rows.count(), rows.row(199).chars, rows.row_of_column(19_999), rows.row_of_column(20_000)), (200, 19_900..20_000, 199, 199));
    }
}
