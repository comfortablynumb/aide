//! Line diff of two texts, for reviewing a change before it is applied.

/// Above this many cell comparisons the middle of the texts is shown as
/// replaced whole instead of being aligned line by line.
const MAX_CELLS: usize = 4_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Same,
    Added,
    Removed,
    /// A `@@ -old +new @@` header between distant changes.
    Hunk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub text: String,
    /// 1-based line in the new text (the next kept line for removals).
    pub new_line: usize,
}

/// Longest common subsequence table of two line lists, filled from the end.
fn lcs_table(old: &[&str], new: &[&str]) -> Vec<Vec<u32>> {
    let mut table = vec![vec![0u32; new.len() + 1]; old.len() + 1];

    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            table[i][j] = if old[i] == new[j] { table[i + 1][j + 1] + 1 } else { table[i + 1][j].max(table[i][j + 1]) };
        }
    }

    table
}

/// Kinds of the lines of the differing middle part, in output order.
fn align(old: &[&str], new: &[&str]) -> Vec<(LineKind, usize)> {
    if old.len().saturating_mul(new.len()) > MAX_CELLS {
        return (0..old.len()).map(|i| (LineKind::Removed, i)).chain((0..new.len()).map(|j| (LineKind::Added, j))).collect();
    }

    let table = lcs_table(old, new);
    let (mut i, mut j) = (0, 0);
    let mut steps = Vec::with_capacity(old.len() + new.len());

    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            steps.push((LineKind::Same, j));
            (i, j) = (i + 1, j + 1);
        } else if j == new.len() || (i < old.len() && table[i + 1][j] >= table[i][j + 1]) {
            steps.push((LineKind::Removed, i));
            i += 1;
        } else {
            steps.push((LineKind::Added, j));
            j += 1;
        }
    }

    steps
}

/// Every line of the change from `old` to `new`, unchanged ones included.
pub fn diff_lines(old: &str, new: &str) -> Vec<DiffLine> {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old_middle, new_middle) = (&old[prefix..old.len() - suffix], &new[prefix..new.len() - suffix]);
    let same = |range: std::ops::Range<usize>| range.map(|j| DiffLine { kind: LineKind::Same, text: new[j].to_string(), new_line: j + 1 });
    let mut lines: Vec<DiffLine> = same(0..prefix).collect();
    let mut next_new = prefix;

    for (kind, index) in align(old_middle, new_middle) {
        let text = if kind == LineKind::Removed { old_middle[index] } else { new_middle[index] };
        lines.push(DiffLine { kind, text: text.to_string(), new_line: next_new + 1 });

        if kind != LineKind::Removed {
            next_new += 1;
        }
    }

    lines.extend(same(new.len() - suffix..new.len()));
    lines
}

/// Indexes of the changed lines of `kinds` and of the `context` unchanged
/// lines around each.
pub(crate) fn kept(kinds: &[LineKind], context: usize) -> Vec<usize> {
    let changed: Vec<usize> = kinds.iter().enumerate().filter(|(_, kind)| **kind != LineKind::Same).map(|(index, _)| index).collect();
    let near = |index: &usize| {
        let after = changed.partition_point(|at| at < index);
        let close = |at: Option<&usize>| at.is_some_and(|at| at.abs_diff(*index) <= context);
        close(changed.get(after)) || close(after.checked_sub(1).and_then(|before| changed.get(before)))
    };
    (0..kinds.len()).filter(near).collect()
}

/// Whether the kept line `index` starts a group: it does not follow the
/// kept line before it.
pub(crate) fn starts_group(previous: Option<usize>, index: usize) -> bool {
    previous.is_none() || previous != index.checked_sub(1)
}

/// Keeps changed lines with `context` unchanged lines around them and puts
/// a header before each group.
pub fn hunks(lines: &[DiffLine], context: usize) -> Vec<DiffLine> {
    let kinds: Vec<LineKind> = lines.iter().map(|line| line.kind).collect();
    let mut result = Vec::new();
    let mut previous: Option<usize> = None;

    for index in kept(&kinds, context) {
        let line = &lines[index];

        if starts_group(previous, index) {
            result.push(DiffLine { kind: LineKind::Hunk, text: format!("@@ line {} @@", line.new_line), new_line: line.new_line });
        }

        result.push(line.clone());
        previous = Some(index);
    }

    result
}

/// Number of added and removed lines.
pub fn count_changes(lines: &[DiffLine]) -> (usize, usize) {
    let count = |kind: LineKind| lines.iter().filter(|line| line.kind == kind).count();
    (count(LineKind::Added), count(LineKind::Removed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(lines: &[DiffLine]) -> Vec<String> {
        let mark = |kind: LineKind| match kind {
            LineKind::Same => ' ',
            LineKind::Added => '+',
            LineKind::Removed => '-',
            LineKind::Hunk => '@',
        };
        lines.iter().map(|line| format!("{}{}", mark(line.kind), line.text)).collect()
    }

    #[test]
    fn aligns_changed_lines() {
        let lines = diff_lines("a\nb\nc\nd\n", "a\nx\nc\nd\ne\n");
        assert_eq!(marks(&lines), [" a", "-b", "+x", " c", " d", "+e"]);
        assert_eq!(lines.iter().map(|line| line.new_line).collect::<Vec<_>>(), [1, 2, 2, 3, 4, 5]);
        assert_eq!(count_changes(&lines), (2, 1));
    }

    #[test]
    fn handles_new_and_emptied_files() {
        assert_eq!(marks(&diff_lines("", "a\nb\n")), ["+a", "+b"]);
        assert_eq!(marks(&diff_lines("a\n", "")), ["-a"]);
        assert!(hunks(&diff_lines("a\n", "a\n"), 3).is_empty());
    }

    #[test]
    fn groups_changes_with_context() {
        let old: String = (1..=20).map(|n| format!("l{n}\n")).collect();
        let new = old.replace("l3\n", "L3\n").replace("l15\n", "");
        let shown = marks(&hunks(&diff_lines(&old, &new), 1));
        assert_eq!(shown, ["@@@ line 2 @@", " l2", "-l3", "+L3", " l4", "@@@ line 14 @@", " l14", "-l15", " l16"]);
    }
}
