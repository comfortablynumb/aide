use crate::status::unquote;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkKind {
    Added,
    Modified,
    /// Lines were removed right below this line (line 0: at the top).
    Deleted,
}

/// A changed line of the working file, 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LineMark {
    pub line: usize,
    pub kind: MarkKind,
}

/// How many lines of a file a diff adds and takes away; nothing for one
/// that is no text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCount {
    pub path: String,
    pub lines: Option<(usize, usize)>,
}

/// Parses the output of `git diff --numstat`.
pub fn parse_numstat(text: &str) -> Vec<FileCount> {
    let parse = |line: &str| {
        let mut fields = line.splitn(3, '\t');
        let (added, removed, path) = (fields.next()?, fields.next()?, fields.next()?);
        Some(FileCount { path: unquote(path), lines: added.parse().ok().zip(removed.parse().ok()) })
    };
    text.lines().filter_map(parse).collect()
}

/// Changed lines of the new file from a unified diff made with `-U0`.
pub fn parse_marks(diff: &str) -> Vec<LineMark> {
    diff.lines().filter_map(parse_hunk_header).flat_map(hunk_marks).collect()
}

struct Hunk {
    old_count: usize,
    new_start: usize,
    new_count: usize,
}

/// Parses `@@ -a,b +c,d @@`; a missing count is 1.
fn parse_hunk_header(line: &str) -> Option<Hunk> {
    let mut parts = line.strip_prefix("@@ -")?.split(' ');
    let (_, old_count) = parse_range(parts.next()?)?;
    let (new_start, new_count) = parse_range(parts.next()?.strip_prefix('+')?)?;
    Some(Hunk { old_count, new_start, new_count })
}

fn parse_range(range: &str) -> Option<(usize, usize)> {
    let (start, count) = range.split_once(',').unwrap_or((range, "1"));
    Some((start.parse().ok()?, count.parse().ok()?))
}

fn hunk_marks(hunk: Hunk) -> Vec<LineMark> {
    if hunk.new_count == 0 {
        return vec![LineMark { line: hunk.new_start, kind: MarkKind::Deleted }];
    }

    let kind = if hunk.old_count == 0 { MarkKind::Added } else { MarkKind::Modified };
    (hunk.new_start..hunk.new_start + hunk.new_count).map(|line| LineMark { line, kind }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_added_modified_and_deleted_lines() {
        let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -2 +2,2 @@ fn a()\n-old\n+new\n+more\n@@ -9,0 +11 @@\n+added\n@@ -20,3 +21,0 @@\n-a\n-b\n-c\n";
        let marks: Vec<_> = parse_marks(diff).into_iter().map(|mark| (mark.line, mark.kind)).collect();
        assert_eq!(marks, vec![(2, MarkKind::Modified), (3, MarkKind::Modified), (11, MarkKind::Added), (21, MarkKind::Deleted)]);
        assert!(parse_marks("").is_empty());
    }

    #[test]
    fn counts_the_lines_of_each_file() {
        let counts = parse_numstat("10\t2\tsrc/a.rs\n-\t-\tlogo.png\n1\t0\tdocs/{old => new}/a b.md\n2\t1\t\"a\\\"b.md\"\n\n");
        let counts: Vec<_> = counts.iter().map(|file| (file.path.as_str(), file.lines)).collect();
        assert_eq!(counts, [("src/a.rs", Some((10, 2))), ("logo.png", None), ("docs/{old => new}/a b.md", Some((1, 0))), ("a\"b.md", Some((2, 1)))]);
    }
}
