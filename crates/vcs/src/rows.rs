//! A change as rows for a diff view: every line with its number in the
//! old and in the new text.

use crate::linediff::{diff_lines, kept, starts_group, DiffLine, LineKind};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    pub kind: LineKind,
    pub text: String,
    /// 1-based line in the old text; `None` for added lines and headers.
    pub old_line: Option<usize>,
    /// 1-based line in the new text; `None` for removed lines and headers.
    pub new_line: Option<usize>,
}

/// The rows of the change from `old` to `new`: the whole text, or with
/// `context` only the changes and that many unchanged lines around them.
pub fn diff_rows(old: &str, new: &str, context: Option<usize>) -> Vec<DiffRow> {
    let rows = numbered(&diff_lines(old, new));

    match context {
        Some(context) => grouped(rows, context),
        None => rows,
    }
}

/// A row of a view with the old text on the left and the new one on the
/// right: indexes into the rows of [`diff_rows`]. Both are the same for a
/// line without a change; one is missing where only the other side has a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SideRow {
    pub left: Option<usize>,
    pub right: Option<usize>,
}

/// Puts the removed lines of every change beside the added ones.
pub fn side_by_side(rows: &[DiffRow]) -> Vec<SideRow> {
    let mut sides = Vec::new();
    let (mut removed, mut added): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    let flush = |sides: &mut Vec<SideRow>, removed: &mut Vec<usize>, added: &mut Vec<usize>| {
        let pair = |at: usize| SideRow { left: removed.get(at).copied(), right: added.get(at).copied() };
        sides.extend((0..removed.len().max(added.len())).map(pair));
        removed.clear();
        added.clear();
    };

    for (index, row) in rows.iter().enumerate() {
        match row.kind {
            LineKind::Removed => removed.push(index),
            LineKind::Added => added.push(index),
            LineKind::Same | LineKind::Hunk => {
                flush(&mut sides, &mut removed, &mut added);
                sides.push(SideRow { left: Some(index), right: Some(index) });
            }
        }
    }

    flush(&mut sides, &mut removed, &mut added);
    sides
}

/// The rows at which a group of changed lines starts.
pub fn side_starts(sides: &[SideRow]) -> Vec<usize> {
    let changed = |row: &SideRow| row.left != row.right;
    (0..sides.len()).filter(|at| changed(&sides[*at]) && (*at == 0 || !changed(&sides[at - 1]))).collect()
}

/// The characters of each of two lines between what they have in common
/// at the start and at the end.
pub fn changed_part(old: &str, new: &str) -> (Range<usize>, Range<usize>) {
    let (old_len, new_len) = (old.chars().count(), new.chars().count());
    let start = old.chars().zip(new.chars()).take_while(|(a, b)| a == b).count();
    let room = old_len.min(new_len) - start;
    let end = old.chars().rev().zip(new.chars().rev()).take(room).take_while(|(a, b)| a == b).count();
    (start..old_len - end, start..new_len - end)
}

fn numbered(lines: &[DiffLine]) -> Vec<DiffRow> {
    let mut old = 0;
    let row = |line: &DiffLine| {
        if line.kind != LineKind::Added {
            old += 1;
        }

        let old_line = (line.kind != LineKind::Added).then_some(old);
        let new_line = (line.kind != LineKind::Removed).then_some(line.new_line);
        DiffRow { kind: line.kind, text: line.text.clone(), old_line, new_line }
    };
    lines.iter().map(row).collect()
}

fn grouped(rows: Vec<DiffRow>, context: usize) -> Vec<DiffRow> {
    let kinds: Vec<LineKind> = rows.iter().map(|row| row.kind).collect();
    let mut result = Vec::new();
    let mut previous: Option<usize> = None;

    for index in kept(&kinds, context) {
        let row = &rows[index];

        if starts_group(previous, index) {
            let line = row.new_line.or(row.old_line).unwrap_or(1);
            result.push(DiffRow { kind: LineKind::Hunk, text: format!("@@ line {line} @@"), old_line: None, new_line: None });
        }

        result.push(row.clone());
        previous = Some(index);
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(rows: &[DiffRow]) -> Vec<String> {
        let number = |line: Option<usize>| line.map_or("-".to_string(), |line| line.to_string());
        rows.iter().map(|row| format!("{} {} {}", number(row.old_line), number(row.new_line), row.text)).collect()
    }

    #[test]
    fn every_line_has_its_number_on_both_sides() {
        let rows = diff_rows("a\nb\nc\n", "a\nx\ny\nc\n", None);
        assert_eq!(shown(&rows), ["1 1 a", "2 - b", "- 2 x", "- 3 y", "3 4 c"]);
        assert_eq!(rows[1].kind, LineKind::Removed);
        assert_eq!(rows[2].kind, LineKind::Added);
    }

    #[test]
    fn changed_lines_stand_beside_each_other() {
        let rows = diff_rows("a\nb\nc\nd\n", "a\nx\nd\ne\n", None);
        let sides: Vec<_> = side_by_side(&rows).iter().map(|row| [row.left, row.right].map(|at| at.map_or("", |at| rows[at].text.as_str()))).collect();
        assert_eq!(sides, [["a", "a"], ["b", "x"], ["c", ""], ["d", "d"], ["", "e"]]);
    }

    #[test]
    fn only_the_part_that_differs_is_marked() {
        assert_eq!(changed_part("let a = 1;", "let abc = 1;"), (5..5, 5..7));
        assert_eq!(changed_part("aa", "aaa"), (2..2, 2..3));
        assert_eq!(changed_part("x", "y"), (0..1, 0..1));
    }

    #[test]
    fn distant_changes_are_grouped_under_headers() {
        let old: String = (1..=12).map(|n| format!("l{n}\n")).collect();
        let new = old.replace("l2\n", "L2\n").replace("l11\n", "");
        let rows = diff_rows(&old, &new, Some(1));
        assert_eq!(shown(&rows), ["- - @@ line 1 @@", "1 1 l1", "2 - l2", "- 2 L2", "3 3 l3", "- - @@ line 10 @@", "10 10 l10", "11 - l11", "12 11 l12"]);
        assert!(diff_rows("a\n", "a\n", Some(3)).is_empty());
    }
}
