//! Keeps breakpoints on their statement while the text around them changes.

use aide_dap::SourceBreakpoint;
use aide_text::Change;

/// Where 1-based `line` ends up after `change`.
pub fn shift_line(line: usize, change: &Change) -> usize {
    let row = line - 1;
    let (start, old_end, new_end) = (change.start_point.row, change.old_end_point.row, change.new_end_point.row);
    let whole_lines_above = change.start_point.column == 0 && start == old_end && change.text.ends_with('\n');

    if row < start || (row == start && !whole_lines_above) {
        return line;
    }

    if row >= old_end {
        return row + new_end - old_end + 1;
    }

    new_end + 1
}

/// Moves the breakpoints of one file through `changes`; true if any moved.
pub fn shift_breakpoints(list: &mut Vec<SourceBreakpoint>, changes: &[Change]) -> bool {
    let before: Vec<usize> = list.iter().map(|breakpoint| breakpoint.line).collect();

    for breakpoint in list.iter_mut() {
        breakpoint.line = changes.iter().fold(breakpoint.line, shift_line);
    }

    list.sort_by_key(|breakpoint| breakpoint.line);
    list.dedup_by_key(|breakpoint| breakpoint.line);
    before != list.iter().map(|breakpoint| breakpoint.line).collect::<Vec<_>>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_text::BytePoint;

    fn change(start: (usize, usize), old_end: (usize, usize), text: &str) -> Change {
        let rows = text.matches('\n').count();
        let last = text.rsplit('\n').next().unwrap_or("").len();
        let new_end = BytePoint { row: start.0 + rows, column: if rows == 0 { start.1 + last } else { last } };
        Change {
            start_char: 0,
            old_end_char: 0,
            new_end_char: 0,
            start_byte: 0,
            old_end_byte: 0,
            new_end_byte: 0,
            start_point: BytePoint { row: start.0, column: start.1 },
            old_end_point: BytePoint { row: old_end.0, column: old_end.1 },
            new_end_point: new_end,
            start_utf16: Default::default(),
            old_end_utf16: Default::default(),
            text: text.to_string(),
        }
    }

    #[test]
    fn lines_inserted_above_push_a_breakpoint_down() {
        assert_eq!(shift_line(5, &change((1, 3), (1, 3), "\n\n")), 7);
        assert_eq!(shift_line(5, &change((4, 0), (4, 0), "let x = 1;\n")), 6);
        assert_eq!(shift_line(5, &change((4, 2), (4, 2), "\n")), 5);
        assert_eq!(shift_line(5, &change((6, 0), (6, 0), "\n")), 5);
        assert_eq!(shift_line(5, &change((4, 1), (4, 1), "abc")), 5);
    }

    #[test]
    fn deleted_lines_pull_breakpoints_up() {
        assert_eq!(shift_line(5, &change((1, 0), (3, 0), "")), 3);
        assert_eq!(shift_line(3, &change((1, 2), (4, 1), "")), 2);
        assert_eq!(shift_line(5, &change((1, 2), (4, 1), "")), 2);
    }

    #[test]
    fn breakpoints_that_meet_are_merged() {
        let mut list = vec![SourceBreakpoint::at(2), SourceBreakpoint::at(3), SourceBreakpoint::at(9)];
        assert!(shift_breakpoints(&mut list, &[change((1, 0), (3, 0), "")]));
        assert_eq!(list.iter().map(|breakpoint| breakpoint.line).collect::<Vec<_>>(), vec![2, 7]);
        assert!(!shift_breakpoints(&mut list, &[change((8, 0), (8, 0), "x")]));
    }
}
