//! The changed files as a tree: a group for the changes to tracked files
//! and one for the files git does not know, folders inside, files last.

use crate::status::{FileState, StatusEntry};
use std::collections::BTreeSet;

const GROUPS: [(&str, &str); 2] = [("changes", "Changes"), ("unversioned", "Unversioned Files")];

/// Whether a row is part of the next commit: staged, not staged, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Off,
    Mixed,
    On,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeNode {
    Group,
    Folder,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeRow {
    /// Names the row across refreshes: `group:<id>`, `dir:<group>:<folder>/`
    /// or `file:<path>`.
    pub key: String,
    pub node: ChangeNode,
    pub depth: usize,
    pub label: String,
    pub check: Check,
    pub expanded: bool,
    /// Files the row stands for.
    pub count: usize,
    /// What happened to the file; `None` for groups and folders.
    pub state: Option<FileState>,
}

fn group_of(entry: &StatusEntry) -> &'static str {
    let untracked = entry.unstaged == FileState::Untracked && entry.staged == FileState::Unchanged;
    GROUPS[usize::from(untracked)].0
}

fn check_of(entry: &StatusEntry) -> Check {
    match (entry.staged != FileState::Unchanged, entry.unstaged != FileState::Unchanged) {
        (true, false) => Check::On,
        (true, true) => Check::Mixed,
        (false, _) => Check::Off,
    }
}

fn check_of_all(entries: &[&StatusEntry]) -> Check {
    let all = |check: Check| entries.iter().all(|entry| check_of(entry) == check);

    match (all(Check::On), all(Check::Off)) {
        (true, _) if !entries.is_empty() => Check::On,
        (_, true) => Check::Off,
        _ => Check::Mixed,
    }
}

/// What a file row is coloured by: the staged change, else the other.
fn state_of(entry: &StatusEntry) -> FileState {
    if entry.staged == FileState::Unchanged {
        entry.unstaged
    } else {
        entry.staged
    }
}

struct Builder<'a> {
    group: &'static str,
    collapsed: &'a BTreeSet<String>,
    rows: Vec<ChangeRow>,
}

impl Builder<'_> {
    fn push(&mut self, row: ChangeRow) -> bool {
        let open = row.expanded;
        self.rows.push(row);
        open
    }

    /// Rows of the entries inside the folder `prefix` (empty, or ending
    /// in a slash): its folders first, then its files.
    fn level(&mut self, entries: &[&StatusEntry], prefix: &str, depth: usize) {
        let is_file = |entry: &&&StatusEntry| !entry.path[prefix.len()..].contains('/');
        let folders: Vec<&StatusEntry> = entries.iter().filter(|entry| !is_file(entry)).copied().collect();
        let mut rest = folders.as_slice();

        while let Some(first) = rest.first() {
            let folder = folder_of(rest, prefix, first);
            let inside = rest.iter().take_while(|entry| entry.path.starts_with(&folder)).count();
            self.folder(&rest[..inside], (prefix, &folder), depth);
            rest = &rest[inside..];
        }

        for entry in entries.iter().filter(is_file) {
            let label = entry.path[prefix.len()..].to_string();
            let key = format!("file:{}", entry.path);
            self.rows.push(ChangeRow {
                key,
                node: ChangeNode::File,
                depth,
                label,
                check: check_of(entry),
                expanded: false,
                count: 1,
                state: Some(state_of(entry)),
            });
        }
    }

    fn folder(&mut self, entries: &[&StatusEntry], (prefix, folder): (&str, &str), depth: usize) {
        let key = format!("dir:{}:{folder}", self.group);
        let label = folder[prefix.len()..].trim_end_matches('/').to_string();
        let expanded = !self.collapsed.contains(&key);
        let row = ChangeRow { key, node: ChangeNode::Folder, depth, label, check: check_of_all(entries), expanded, count: entries.len(), state: None };

        if self.push(row) {
            self.level(entries, folder, depth + 1);
        }
    }
}

/// The folder under `prefix` that `first` is in, going down while it
/// holds nothing but one folder: `crates/app/src/`.
fn folder_of(entries: &[&StatusEntry], prefix: &str, first: &StatusEntry) -> String {
    let mut folder = prefix.to_string();

    loop {
        let rest = &first.path[folder.len()..];
        let Some((name, _)) = rest.split_once('/') else {
            return folder;
        };
        let next = format!("{folder}{name}/");
        let alone = entries.iter().filter(|entry| entry.path.starts_with(&folder)).all(|entry| entry.path.starts_with(&next));

        if !alone && folder != prefix {
            return folder;
        }

        folder = next;
    }
}

/// The rows of the tree; the keys in `collapsed` are closed.
pub fn change_tree(entries: &[StatusEntry], collapsed: &BTreeSet<String>) -> Vec<ChangeRow> {
    let mut sorted: Vec<&StatusEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let mut rows = Vec::new();

    for (group, title) in GROUPS {
        let inside: Vec<&StatusEntry> = sorted.iter().filter(|entry| group_of(entry) == group).copied().collect();

        if inside.is_empty() {
            continue;
        }

        let key = format!("group:{group}");
        let expanded = !collapsed.contains(&key);
        let mut builder = Builder { group, collapsed, rows: Vec::new() };
        let row = ChangeRow {
            key,
            node: ChangeNode::Group,
            depth: 0,
            label: title.to_string(),
            check: check_of_all(&inside),
            expanded,
            count: inside.len(),
            state: None,
        };

        if builder.push(row) {
            builder.level(&inside, "", 1);
        }

        rows.extend(builder.rows);
    }

    rows
}

/// The files the row `key` stands for, as paths from the repository root.
pub fn paths_of(entries: &[StatusEntry], key: &str) -> Vec<String> {
    let inside = |group: &str, folder: &str| {
        let wanted = |entry: &&StatusEntry| group_of(entry) == group && entry.path.starts_with(folder);
        entries.iter().filter(wanted).map(|entry| entry.path.clone()).collect::<Vec<_>>()
    };

    match key.split_once(':') {
        Some(("file", path)) => vec![path.to_string()],
        Some(("group", group)) => inside(group, ""),
        Some(("dir", rest)) => rest.split_once(':').map(|(group, folder)| inside(group, folder)).unwrap_or_default(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::parse_status;

    const STATUS: &str = "## main\n M crates/app/src/a.rs\nM  crates/app/src/paint/b.rs\nMM crates/ui/c.rs\nA  README.md\n?? notes/todo.txt\n?? new.rs\n";

    fn shown(rows: &[ChangeRow]) -> Vec<String> {
        let mark = |check: Check| ["[ ]", "[-]", "[x]"][check as usize];
        rows.iter().map(|row| format!("{}{} {} ({})", "  ".repeat(row.depth), mark(row.check), row.label, row.count)).collect()
    }

    #[test]
    fn files_are_grouped_into_folders_with_single_chains_joined() {
        let status = parse_status(STATUS);
        let rows = change_tree(&status.entries, &BTreeSet::new());
        let expected = [
            "[-] Changes (4)",
            "  [-] crates (3)",
            "    [-] app/src (2)",
            "      [x] paint (1)",
            "        [x] b.rs (1)",
            "      [ ] a.rs (1)",
            "    [-] ui (1)",
            "      [-] c.rs (1)",
            "  [x] README.md (1)",
            "[ ] Unversioned Files (2)",
            "  [ ] notes (1)",
            "    [ ] todo.txt (1)",
            "  [ ] new.rs (1)",
        ];
        assert_eq!(shown(&rows), expected);
        assert_eq!(rows[4].key, "file:crates/app/src/paint/b.rs");
        assert_eq!(rows[4].state, Some(FileState::Modified));
        assert_eq!(rows[2].key, "dir:changes:crates/app/src/");
    }

    #[test]
    fn closed_rows_hide_what_is_inside_and_rows_name_their_files() {
        let status = parse_status(STATUS);
        let collapsed = BTreeSet::from(["dir:changes:crates/".to_string(), "group:unversioned".to_string()]);
        let rows = change_tree(&status.entries, &collapsed);
        assert_eq!(shown(&rows), ["[-] Changes (4)", "  [-] crates (3)", "  [x] README.md (1)", "[ ] Unversioned Files (2)"]);
        assert_eq!(paths_of(&status.entries, "dir:changes:crates/app/src/"), ["crates/app/src/a.rs", "crates/app/src/paint/b.rs"]);
        assert_eq!(paths_of(&status.entries, "group:unversioned"), ["notes/todo.txt", "new.rs"]);
        assert_eq!(paths_of(&status.entries, "file:README.md"), ["README.md"]);
        assert!(change_tree(&[], &BTreeSet::new()).is_empty());
    }
}
