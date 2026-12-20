//! Pure cursor movement and range queries over a rope.

use crate::chars::{char_class, CharClass};
use crate::point::Point;
use crate::rope_ext::RopeExt;
use ropey::Rope;
use std::ops::Range;

/// A vertical move result: the new offset and the column to remember.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerticalMove {
    pub offset: usize,
    pub goal_column: usize,
}

pub fn left(rope: &Rope, offset: usize) -> usize {
    rope.clamp_offset(offset).saturating_sub(1)
}

pub fn right(rope: &Rope, offset: usize) -> usize {
    rope.clamp_offset(offset + 1)
}

/// Moves `delta` lines up (negative) or down, keeping `goal_column`.
pub fn vertical(rope: &Rope, offset: usize, delta: isize, goal_column: Option<usize>) -> VerticalMove {
    let point = rope.offset_to_point(offset);
    let goal = goal_column.unwrap_or(point.column);
    let last_line = rope.line_count() - 1;
    let target = point.line as isize + delta;

    if target < 0 {
        return VerticalMove { offset: 0, goal_column: goal };
    }

    if target as usize > last_line {
        return VerticalMove { offset: rope.len_chars(), goal_column: goal };
    }

    let offset = rope.point_to_offset(Point::new(target as usize, goal));
    VerticalMove { offset, goal_column: goal }
}

pub fn line_end(rope: &Rope, offset: usize) -> usize {
    rope.line_end(rope.offset_to_point(offset).line)
}

/// Smart home: first non-blank char, or column 0 when already there.
pub fn line_start(rope: &Rope, offset: usize) -> usize {
    let line = rope.offset_to_point(offset).line;
    let start = rope.line_start(line);
    let indent = first_non_blank(rope, line);

    if offset == indent {
        return start;
    }

    indent
}

/// Offset of the first non-whitespace char of `line` (line end if blank).
pub fn first_non_blank(rope: &Rope, line: usize) -> usize {
    let start = rope.line_start(line);
    let end = rope.line_end(line);
    let mut offset = start;

    while offset < end && rope.char(offset).is_whitespace() {
        offset += 1;
    }

    offset
}

/// Start of the word left of `offset` (Ctrl+Left).
pub fn word_left(rope: &Rope, offset: usize) -> usize {
    let mut offset = rope.clamp_offset(offset);

    while offset > 0 && class_before(rope, offset) == CharClass::Whitespace {
        offset -= 1;
    }

    if offset == 0 {
        return 0;
    }

    let class = class_before(rope, offset);

    while offset > 0 && class_before(rope, offset) == class {
        offset -= 1;
    }

    offset
}

/// End of the word right of `offset` (Ctrl+Right).
pub fn word_right(rope: &Rope, offset: usize) -> usize {
    let len = rope.len_chars();
    let mut offset = rope.clamp_offset(offset);

    while offset < len && class_at(rope, offset) == CharClass::Whitespace {
        offset += 1;
    }

    if offset == len {
        return len;
    }

    let class = class_at(rope, offset);

    while offset < len && class_at(rope, offset) == class {
        offset += 1;
    }

    offset
}

/// Range of the word (or run of equal-class chars) under `offset`.
pub fn word_range_at(rope: &Rope, offset: usize) -> Range<usize> {
    let offset = rope.clamp_offset(offset);
    let line = rope.offset_to_point(offset).line;
    let line_start = rope.line_start(line);
    let line_end = rope.line_end(line);

    if line_start == line_end {
        return offset..offset;
    }

    let probe = if offset == line_end { offset - 1 } else { offset };
    let class = class_at(rope, probe);
    let mut start = probe;
    let mut end = probe + 1;

    while start > line_start && class_at(rope, start - 1) == class {
        start -= 1;
    }

    while end < line_end && class_at(rope, end) == class {
        end += 1;
    }

    start..end
}

/// Range covering whole lines `first..=last`, including the final line break.
pub fn lines_range(rope: &Rope, first: usize, last: usize) -> Range<usize> {
    let start = rope.line_start(first);
    let last = last.min(rope.line_count() - 1);

    if last + 1 < rope.line_count() {
        return start..rope.line_start(last + 1);
    }

    start..rope.len_chars()
}

fn class_at(rope: &Rope, offset: usize) -> CharClass {
    char_class(rope.char(offset))
}

fn class_before(rope: &Rope, offset: usize) -> CharClass {
    char_class(rope.char(offset - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rope() -> Rope {
        Rope::from_str("let x = foo_bar(1);\n\n    indented line\nend")
    }

    #[test]
    fn horizontal_moves_clamp() {
        let rope = rope();
        assert_eq!(left(&rope, 0), 0);
        assert_eq!(right(&rope, rope.len_chars()), rope.len_chars());
        assert_eq!(right(&rope, 3), 4);
    }

    #[test]
    fn vertical_keeps_goal_column_through_short_lines() {
        let rope = rope();
        let down = vertical(&rope, 10, 1, None);
        assert_eq!(rope.offset_to_point(down.offset), Point::new(1, 0));
        let again = vertical(&rope, down.offset, 1, Some(down.goal_column));
        assert_eq!(rope.offset_to_point(again.offset), Point::new(2, 10));
    }

    #[test]
    fn vertical_clamps_at_document_edges() {
        let rope = rope();
        assert_eq!(vertical(&rope, 5, -3, None).offset, 0);
        assert_eq!(vertical(&rope, 5, 30, None).offset, rope.len_chars());
    }

    #[test]
    fn smart_home_toggles() {
        let rope = rope();
        let line_start_offset = rope.line_start(2);
        let indent = line_start_offset + 4;
        assert_eq!(line_start(&rope, indent + 3), indent);
        assert_eq!(line_start(&rope, indent), line_start_offset);
        assert_eq!(line_start(&rope, line_start_offset), indent);
    }

    #[test]
    fn word_moves_stop_at_class_changes() {
        let rope = rope();
        assert_eq!(word_right(&rope, 0), 3);
        assert_eq!(word_right(&rope, 7), 15);
        assert_eq!(word_right(&rope, 15), 16);
        assert_eq!(word_left(&rope, 15), 8);
        assert_eq!(word_left(&rope, 8), 6);
        assert_eq!(word_left(&rope, 1), 0);
    }

    #[test]
    fn selects_word_under_cursor() {
        let rope = rope();
        assert_eq!(word_range_at(&rope, 10), 8..15);
        assert_eq!(word_range_at(&rope, 19), 17..19);
        assert_eq!(word_range_at(&rope, 20), 20..20);
    }

    #[test]
    fn line_ranges_include_trailing_break() {
        let rope = rope();
        assert_eq!(lines_range(&rope, 0, 0), 0..20);
        let last = rope.line_count() - 1;
        assert_eq!(lines_range(&rope, last, last), rope.len_chars() - 3..rope.len_chars());
    }
}
