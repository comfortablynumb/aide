//! The changed passages of a file, one by one, so that a single one can
//! be staged, taken back or undone.

use crate::linediff::{diff_lines, LineKind};
use std::ops::Range;

/// Lines of a text, and the lines of another that take their place.
type Replacement = (Range<usize>, Range<usize>);

/// Lines of the old text that others took the place of. Both ranges are
/// 0-based; an empty one says where the lines of the other went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// The passages that differ, first to last. Line ends do not count.
pub fn changes(old: &str, new: &str) -> Vec<Change> {
    let mut found: Vec<Change> = Vec::new();
    let (mut old_line, mut new_line, mut open) = (0, 0, false);

    for line in diff_lines(old, new) {
        if line.kind == LineKind::Same {
            (old_line, new_line, open) = (old_line + 1, new_line + 1, false);
            continue;
        }

        if !open {
            found.push(Change { old: old_line..old_line, new: new_line..new_line });
            open = true;
        }

        match line.kind {
            LineKind::Removed => old_line += 1,
            _ => new_line += 1,
        }

        if let Some(change) = found.last_mut() {
            (change.old.end, change.new.end) = (old_line, new_line);
        }
    }

    found
}

/// Whether two ranges have a line in common; an empty one stands for the
/// place between two lines.
pub fn touches(a: &Range<usize>, b: &Range<usize>) -> bool {
    match a.is_empty() || b.is_empty() {
        true => a.start <= b.end && b.start <= a.end,
        false => a.start < b.end && b.start < a.end,
    }
}

/// A line without its end, and whether it had one.
fn split_end(line: &str) -> (&str, bool) {
    match line.strip_suffix('\n') {
        Some(line) => (line.strip_suffix('\r').unwrap_or(line), true),
        None => (line, false),
    }
}

/// `text` with its lines `at` replaced by the lines `lines` of `from`.
/// They get the line ends that `text` uses.
pub fn take_lines(text: &str, at: Range<usize>, from: &str, lines: Range<usize>) -> String {
    let end = if text.contains("\r\n") || (!text.contains('\n') && from.contains("\r\n")) { "\r\n" } else { "\n" };
    let own: Vec<(&str, bool)> = text.split_inclusive('\n').map(split_end).collect();
    let taken = from.split_inclusive('\n').map(split_end).skip(lines.start).take(lines.len());
    let (start, stop) = (at.start.min(own.len()), at.end.min(own.len()));
    let whole: Vec<(&str, bool)> = own[..start].iter().copied().chain(taken).chain(own[stop..].iter().copied()).collect();
    let mut result = String::with_capacity(text.len() + 64);

    for (index, (line, ended)) in whole.iter().enumerate() {
        result.push_str(line);

        // Only the last line can be without an end.
        if *ended || index + 1 < whole.len() {
            result.push_str(end);
        }
    }

    result
}

/// The three texts of a file a partly staged change is between.
#[derive(Debug, Clone, Copy)]
pub struct Versions<'a> {
    /// In the last commit.
    pub head: &'a str,
    /// What goes into the next one.
    pub index: &'a str,
    /// On disk.
    pub disk: &'a str,
}

impl Versions<'_> {
    /// What is on disk against the last commit.
    pub fn changes(&self) -> Vec<Change> {
        changes(self.head, self.disk)
    }

    /// Whether each change goes into the next commit.
    pub fn staged(&self) -> Vec<bool> {
        let left = changes(self.index, self.disk);
        self.changes().iter().map(|change| !left.iter().any(|other| touches(&other.new, &change.new))).collect()
    }

    /// The text for the next commit with `change` in it, or without it.
    pub fn index_with(&self, change: &Change, staged: bool) -> String {
        let (from, parts): (&str, Vec<Replacement>) = match staged {
            true => {
                let parts = changes(self.index, self.disk).into_iter().filter(|other| touches(&other.new, &change.new));
                (self.disk, parts.map(|other| (other.old, other.new)).collect())
            }
            false => {
                let parts = changes(self.head, self.index).into_iter().filter(|other| touches(&other.old, &change.old));
                (self.head, parts.map(|other| (other.new, other.old)).collect())
            }
        };
        // From the last to the first, so that the lines before stay put.
        parts.into_iter().rev().fold(self.index.to_string(), |text, (at, lines)| take_lines(&text, at, from, lines))
    }

    /// The text on disk without `change`.
    pub fn disk_without(&self, change: &Change) -> String {
        take_lines(self.disk, change.new.clone(), self.head, change.old.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "a\nb\nc\nd\ne\nf\n";
    const DISK: &str = "a\nB\nc\nd\nnew\ne\n";

    #[test]
    fn a_text_has_a_change_for_every_passage() {
        let found = changes(HEAD, DISK);
        let ranges: Vec<_> = found.iter().map(|change| (change.old.clone(), change.new.clone())).collect();
        assert_eq!(ranges, [(1..2, 1..2), (4..4, 4..5), (5..6, 6..6)]);
        assert!(changes("a\r\nb\r\n", "a\nb\n").is_empty());
        assert_eq!(changes("", "x\n"), [Change { old: 0..0, new: 0..1 }]);
    }

    #[test]
    fn one_change_is_staged_and_taken_back() {
        let versions = Versions { head: HEAD, index: HEAD, disk: DISK };
        let all = versions.changes();
        assert_eq!(versions.staged(), [false; 3]);
        let index = versions.index_with(&all[1], true);
        assert_eq!(index, "a\nb\nc\nd\nnew\ne\nf\n");
        let versions = Versions { index: &index, ..versions };
        assert_eq!(versions.staged(), [false, true, false]);
        let both = versions.index_with(&all[2], true);
        assert_eq!(both, "a\nb\nc\nd\nnew\ne\n");
        assert_eq!(Versions { index: &both, ..versions }.index_with(&all[1], false), "a\nb\nc\nd\ne\n");
        assert_eq!(versions.index_with(&all[1], false), HEAD);
    }

    #[test]
    fn a_change_is_undone_and_the_others_stay() {
        let versions = Versions { head: HEAD, index: HEAD, disk: DISK };
        let all = versions.changes();
        assert_eq!(versions.disk_without(&all[0]), "a\nb\nc\nd\nnew\ne\n");
        assert_eq!(versions.disk_without(&all[2]), "a\nB\nc\nd\nnew\ne\nf\n");
    }

    #[test]
    fn line_ends_are_those_of_the_text_that_is_changed() {
        assert_eq!(take_lines("a\r\nb\r\n", 1..2, "x\ny\n", 0..2), "a\r\nx\r\ny\r\n");
        assert_eq!(take_lines("a\nb", 1..1, "x\n", 0..1), "a\nx\nb", "the last line keeps having no end");
        assert_eq!(take_lines("a", 1..1, "x\n", 0..1), "a\nx\n");
        assert_eq!(take_lines("a\nb\n", 1..2, "z", 0..1), "a\nz");
        assert_eq!(take_lines("", 0..0, "x\r\n", 0..1), "x\r\n");
    }
}
