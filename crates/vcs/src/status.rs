use serde::Serialize;

/// How a file differs, in git's one-letter vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileState {
    Unchanged,
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

impl FileState {
    fn from_code(code: char) -> Self {
        match code {
            'M' | 'T' => Self::Modified,
            'A' | 'C' => Self::Added,
            'D' => Self::Deleted,
            'R' => Self::Renamed,
            '?' => Self::Untracked,
            'U' => Self::Conflicted,
            _ => Self::Unchanged,
        }
    }

    pub fn letter(self) -> char {
        match self {
            Self::Unchanged => ' ',
            Self::Modified => 'M',
            Self::Added => 'A',
            Self::Deleted => 'D',
            Self::Renamed => 'R',
            Self::Untracked => '?',
            Self::Conflicted => 'U',
        }
    }
}

/// One changed file; `path` is relative to the repository root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusEntry {
    pub path: String,
    /// State of the index against the last commit.
    pub staged: FileState,
    /// State of the working tree against the index.
    pub unstaged: FileState,
    /// Former path of a renamed file.
    pub renamed_from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Status {
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub entries: Vec<StatusEntry>,
}

/// Parses `git status --porcelain=v1 -b`.
pub fn parse_status(text: &str) -> Status {
    let mut status = Status::default();

    for line in text.lines() {
        match line.strip_prefix("## ") {
            Some(header) => parse_header(header, &mut status),
            None => status.entries.extend(parse_entry(line)),
        }
    }

    status
}

fn parse_header(header: &str, status: &mut Status) {
    let header = header.strip_prefix("No commits yet on ").unwrap_or(header);
    let (names, counts) = header.split_once(" [").unwrap_or((header, ""));
    let (branch, upstream) = names.split_once("...").map_or((names, None), |(branch, upstream)| (branch, Some(upstream.to_string())));
    status.branch = branch.to_string();
    status.upstream = upstream;

    for part in counts.trim_end_matches(']').split(", ") {
        let (word, count) = part.split_once(' ').unwrap_or((part, ""));
        let count = count.parse().unwrap_or(0);

        match word {
            "ahead" => status.ahead = count,
            "behind" => status.behind = count,
            _ => {}
        }
    }
}

fn parse_entry(line: &str) -> Option<StatusEntry> {
    let mut codes = line.chars();
    let (staged, unstaged) = (codes.next()?, codes.next()?);
    let rest = line.get(3..)?;
    let (renamed_from, path) = match rest.split_once(" -> ") {
        Some((from, to)) => (Some(unquote(from)), unquote(to)),
        None => (None, unquote(rest)),
    };
    let conflicted = staged == 'U' || unstaged == 'U' || (staged == unstaged && matches!(staged, 'A' | 'D'));
    let state = |code: char| if conflicted { FileState::Conflicted } else { FileState::from_code(code) };
    let staged_state = if staged == '?' { FileState::Unchanged } else { state(staged) };
    Some(StatusEntry { path, staged: staged_state, unstaged: state(unstaged), renamed_from })
}

/// Removes the quotes git puts around paths with special characters.
pub(crate) fn unquote(path: &str) -> String {
    let Some(inner) = path.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')) else {
        return path.to_string();
    };

    inner.replace("\\\"", "\"").replace("\\\\", "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_branch_and_tracking_counts() {
        let status = parse_status("## main...origin/main [ahead 2, behind 1]\n");
        assert_eq!((status.branch.as_str(), status.upstream.as_deref(), status.ahead, status.behind), ("main", Some("origin/main"), 2, 1));
        assert_eq!(parse_status("## No commits yet on trunk\n").branch, "trunk");
        assert_eq!(parse_status("## feature/x\n").upstream, None);
    }

    #[test]
    fn parses_entries() {
        let status = parse_status("## main\n M src/a.rs\nA  new.rs\n?? notes.txt\nR  old.rs -> \"new name.rs\"\nUU both.rs\nMM c.rs\n");
        let states: Vec<_> = status.entries.iter().map(|entry| (entry.path.as_str(), entry.staged, entry.unstaged)).collect();
        assert_eq!(
            states,
            vec![
                ("src/a.rs", FileState::Unchanged, FileState::Modified),
                ("new.rs", FileState::Added, FileState::Unchanged),
                ("notes.txt", FileState::Unchanged, FileState::Untracked),
                ("new name.rs", FileState::Renamed, FileState::Unchanged),
                ("both.rs", FileState::Conflicted, FileState::Conflicted),
                ("c.rs", FileState::Modified, FileState::Modified),
            ]
        );
        assert_eq!(status.entries[3].renamed_from.as_deref(), Some("old.rs"));
    }
}
