use crate::change::BytePoint;
use crate::point::Point;
use ropey::Rope;

/// Position conversions and line queries shared by the buffer and its users.
pub trait RopeExt {
    /// Number of lines; an empty buffer has one line.
    fn line_count(&self) -> usize;
    /// Chars in `line`, excluding its line break.
    fn line_len(&self, line: usize) -> usize;
    /// Text of `line` without its line break.
    fn line_text(&self, line: usize) -> String;
    /// The first `max_chars` characters of `line`. On a line of many
    /// megabytes this costs what is asked for, not the whole line.
    fn line_prefix(&self, line: usize, max_chars: usize) -> String;
    /// Up to `count` characters of `line` from character `from` on.
    fn line_window(&self, line: usize, from: usize, count: usize) -> String;
    /// Whether one of the first `chars` characters of `line` is a tab.
    fn line_has_tab(&self, line: usize, chars: usize) -> bool;
    fn line_start(&self, line: usize) -> usize;
    fn line_end(&self, line: usize) -> usize;
    fn offset_to_point(&self, offset: usize) -> Point;
    /// Converts a point to an offset, clamping line and column into range.
    fn point_to_offset(&self, point: Point) -> usize;
    fn byte_point(&self, offset: usize) -> BytePoint;
    fn offset_to_utf16_point(&self, offset: usize) -> Point;
    /// Converts an LSP position (line, UTF-16 column) to a char offset.
    fn utf16_point_to_offset(&self, point: Point) -> usize;
    fn clamp_offset(&self, offset: usize) -> usize;
    fn char_at(&self, offset: usize) -> Option<char>;
}

impl RopeExt for Rope {
    fn line_count(&self) -> usize {
        self.len_lines()
    }

    fn line_len(&self, line: usize) -> usize {
        if line >= self.len_lines() {
            return 0;
        }

        let slice = self.line(line);
        let mut len = slice.len_chars();

        while len > 0 && matches!(slice.char(len - 1), '\n' | '\r') {
            len -= 1;
        }

        len
    }

    fn line_text(&self, line: usize) -> String {
        self.line_prefix(line, usize::MAX)
    }

    fn line_prefix(&self, line: usize, max_chars: usize) -> String {
        self.line_window(line, 0, max_chars)
    }

    fn line_window(&self, line: usize, from: usize, count: usize) -> String {
        if line >= self.len_lines() {
            return String::new();
        }

        let (start, len) = (self.line_to_char(line), self.line_len(line));
        let from = from.min(len);
        self.slice(start + from..start + from.saturating_add(count).min(len)).to_string()
    }

    fn line_has_tab(&self, line: usize, chars: usize) -> bool {
        if line >= self.len_lines() {
            return false;
        }

        let start = self.line_to_char(line);
        let prefix = self.slice(start..start + self.line_len(line).min(chars));
        prefix.chunks().any(|chunk| chunk.as_bytes().contains(&b'\t'))
    }

    fn line_start(&self, line: usize) -> usize {
        self.line_to_char(line.min(self.len_lines().saturating_sub(1)))
    }

    fn line_end(&self, line: usize) -> usize {
        let line = line.min(self.len_lines().saturating_sub(1));
        self.line_to_char(line) + self.line_len(line)
    }

    fn offset_to_point(&self, offset: usize) -> Point {
        let offset = self.clamp_offset(offset);
        let line = self.char_to_line(offset);
        Point::new(line, offset - self.line_to_char(line))
    }

    fn point_to_offset(&self, point: Point) -> usize {
        let line = point.line.min(self.len_lines().saturating_sub(1));
        self.line_to_char(line) + point.column.min(self.line_len(line))
    }

    fn byte_point(&self, offset: usize) -> BytePoint {
        let offset = self.clamp_offset(offset);
        let row = self.char_to_line(offset);
        let column = self.char_to_byte(offset) - self.line_to_byte(row);
        BytePoint { row, column }
    }

    fn offset_to_utf16_point(&self, offset: usize) -> Point {
        let offset = self.clamp_offset(offset);
        let line = self.char_to_line(offset);
        let line_start = self.line_to_char(line);
        let column = self.char_to_utf16_cu(offset) - self.char_to_utf16_cu(line_start);
        Point::new(line, column)
    }

    fn utf16_point_to_offset(&self, point: Point) -> usize {
        if point.line >= self.len_lines() {
            return self.len_chars();
        }

        let line_start = self.line_to_char(point.line);
        let line_end = line_start + self.line_len(point.line);
        let start_cu = self.char_to_utf16_cu(line_start);
        let end_cu = self.char_to_utf16_cu(line_end);
        let target = (start_cu + point.column).min(end_cu);
        self.utf16_cu_to_char(target)
    }

    fn clamp_offset(&self, offset: usize) -> usize {
        offset.min(self.len_chars())
    }

    fn char_at(&self, offset: usize) -> Option<char> {
        if offset >= self.len_chars() {
            return None;
        }

        Some(self.char(offset))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_and_tab_checks_stay_inside_the_line() {
        let rope = Rope::from_str("abcdef\n\tx\ty\n");
        assert_eq!(
            (rope.line_prefix(0, 3), rope.line_window(0, 2, 3), rope.line_window(0, 4, 99), rope.line_window(0, 9, 2)),
            ("abc".into(), "cde".into(), "ef".into(), String::new())
        );
        assert_eq!(rope.line_window(5, 0, 2), "");
        assert!(!rope.line_has_tab(0, 99) && rope.line_has_tab(1, 1) && !rope.line_has_tab(1, 0) && !rope.line_has_tab(9, 5));
    }

    #[test]
    fn line_queries_ignore_line_breaks() {
        let rope = Rope::from_str("ab\r\ncde\n");
        assert_eq!(rope.line_count(), 3);
        assert_eq!(rope.line_len(0), 2);
        assert_eq!(rope.line_text(1), "cde");
        assert_eq!(rope.line_len(2), 0);
        assert_eq!(rope.line_end(1), 7);
    }

    #[test]
    fn point_round_trip_and_clamping() {
        let rope = Rope::from_str("one\ntwo\nthree");
        assert_eq!(rope.offset_to_point(5), Point::new(1, 1));
        assert_eq!(rope.point_to_offset(Point::new(1, 1)), 5);
        assert_eq!(rope.point_to_offset(Point::new(1, 99)), 7);
        assert_eq!(rope.point_to_offset(Point::new(99, 2)), 10);
    }

    #[test]
    fn utf16_conversions_handle_astral_chars() {
        let rope = Rope::from_str("a😀b\nx");
        assert_eq!(rope.offset_to_utf16_point(2), Point::new(0, 3));
        assert_eq!(rope.utf16_point_to_offset(Point::new(0, 3)), 2);
        assert_eq!(rope.utf16_point_to_offset(Point::new(0, 99)), 3);
        assert_eq!(rope.utf16_point_to_offset(Point::new(9, 0)), 5);
    }
}
