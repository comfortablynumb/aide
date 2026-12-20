use crate::edit::Edit;
use crate::point::Point;
use crate::rope_ext::RopeExt;
use ropey::Rope;

/// Row and byte column, the position form Tree-sitter expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BytePoint {
    pub row: usize,
    pub column: usize,
}

/// Everything parsers and language servers need to know about one edit.
///
/// A list of changes from one transaction is valid when replayed in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub start_char: usize,
    pub old_end_char: usize,
    pub new_end_char: usize,
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_point: BytePoint,
    pub old_end_point: BytePoint,
    pub new_end_point: BytePoint,
    /// Start as line and UTF-16 column (LSP form).
    pub start_utf16: Point,
    /// Old end as line and UTF-16 column (LSP form).
    pub old_end_utf16: Point,
    pub text: String,
}

/// Describes `edit` against the rope state right before it is applied.
pub(crate) fn describe_change(rope: &Rope, edit: &Edit) -> Change {
    let start_byte = rope.char_to_byte(edit.start);
    let start_point = rope.byte_point(edit.start);

    Change {
        start_char: edit.start,
        old_end_char: edit.end,
        new_end_char: edit.start + edit.text.chars().count(),
        start_byte,
        old_end_byte: rope.char_to_byte(edit.end),
        new_end_byte: start_byte + edit.text.len(),
        start_point,
        old_end_point: rope.byte_point(edit.end),
        new_end_point: end_point_after_insert(start_point, &edit.text),
        start_utf16: rope.offset_to_utf16_point(edit.start),
        old_end_utf16: rope.offset_to_utf16_point(edit.end),
        text: edit.text.clone(),
    }
}

fn end_point_after_insert(start: BytePoint, text: &str) -> BytePoint {
    match text.rfind('\n') {
        Some(index) => BytePoint { row: start.row + text.matches('\n').count(), column: text.len() - index - 1 },
        None => BytePoint { row: start.row, column: start.column + text.len() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_multiline_insert() {
        let rope = Rope::from_str("aé\nxyz");
        let change = describe_change(&rope, &Edit::new(4, 5, "1\n22"));
        assert_eq!(change.start_byte, 5);
        assert_eq!(change.old_end_byte, 6);
        assert_eq!(change.new_end_byte, 9);
        assert_eq!(change.start_point, BytePoint { row: 1, column: 1 });
        assert_eq!(change.new_end_point, BytePoint { row: 2, column: 2 });
        assert_eq!(change.start_utf16, Point::new(1, 1));
    }
}
