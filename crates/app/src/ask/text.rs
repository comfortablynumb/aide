//! The text of a question for the agent: pieces of code and output, cut
//! to a size that is worth sending.

use crate::util::truncate;
use aide_text::{Rope, RopeExt};
use std::ops::RangeInclusive;

/// Longer pieces of code are named, not shown: the agent reads the file.
const MOST_CODE_LINES: usize = 200;
pub(super) const LINE_CHARS: usize = 400;
/// Lines of diffs or conflicts that go along with a question; what does
/// not fit is named.
pub(super) const MOST_LINES: usize = 600;

/// A block of code; the marks around it are longer than any in `text`.
pub(super) fn fenced(language: &str, text: &str) -> String {
    let runs = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let mark = "`".repeat(runs.max(2) + 1);
    format!("{mark}{language}\n{}\n{mark}", text.trim_end_matches('\n'))
}

/// `line 4` or `lines 4-9`, of 1-based lines.
pub(super) fn lines_label(lines: &RangeInclusive<usize>) -> String {
    match lines.start() == lines.end() {
        true => format!("line {}", lines.start()),
        false => format!("lines {}-{}", lines.start(), lines.end()),
    }
}

/// The text of 1-based `lines`; `None` when there are too many to show.
pub(super) fn lines_of(rope: &Rope, lines: &RangeInclusive<usize>) -> Option<String> {
    let line = |line: usize| truncate(&rope.line_prefix(line - 1, LINE_CHARS + 1), LINE_CHARS);
    let last = (*lines.end()).min(rope.line_count());
    (lines.clone().count() <= MOST_CODE_LINES).then(|| (*lines.start()..=last).map(line).collect::<Vec<_>>().join("\n"))
}

/// The last `most` lines, with a note about those left out.
pub(super) fn tail<'a>(lines: impl DoubleEndedIterator<Item = &'a str> + Clone, most: usize) -> String {
    let left_out = lines.clone().count().saturating_sub(most);
    let note = (left_out > 0).then(|| format!("... ({} before this)", crate::util::count_of(left_out, "line", "s")));
    note.into_iter().chain(lines.skip(left_out).map(|line| truncate(line, LINE_CHARS))).collect::<Vec<_>>().join("\n")
}

/// Puts what is not empty under one another, an empty line between.
pub(super) fn paragraphs(parts: impl IntoIterator<Item = String>) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_is_longer_than_the_ones_inside() {
        assert_eq!(fenced("rust", "a\nb\n"), "```rust\na\nb\n```");
        assert_eq!(fenced("markdown", "```\nx\n```"), "````markdown\n```\nx\n```\n````");
    }

    #[test]
    fn long_code_is_not_shown_and_long_lines_are_cut() {
        let rope = Rope::from_str(&format!("{}\nb\nc\n", "a".repeat(1000)));
        assert_eq!(lines_of(&rope, &(2..=3)).unwrap(), "b\nc");
        assert_eq!(lines_of(&rope, &(1..=1)).unwrap().chars().count(), LINE_CHARS);
        assert_eq!(lines_of(&rope, &(1..=MOST_CODE_LINES + 1)), None);
    }

    #[test]
    fn output_keeps_its_end() {
        assert_eq!(tail(["a", "b", "c"].into_iter(), 2), "... (1 line before this)\nb\nc");
        assert_eq!(tail(["a", "b"].into_iter(), 2), "a\nb");
    }
}
