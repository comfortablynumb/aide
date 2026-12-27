use aide_workspace::{file_name_of, FileIndex};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

/// A visible row of the project tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub path: String,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
}

/// Expansion and selection state of the Project tool window.
#[derive(Debug, Clone, Default)]
pub struct ProjectTree {
    expanded: BTreeSet<String>,
    pub selected: Option<String>,
    /// The file or folder that was copied, for Paste.
    pub copied: Option<String>,
    /// What is to be moved, and the folder, while that is asked.
    pub(crate) moving: Option<(String, String)>,
    pub scroll: usize,
    /// Counts changes of `expanded`.
    revision: u64,
    /// The rows of the last call, reused while nothing changed.
    cache: RefCell<Option<RowCache>>,
}

#[derive(Debug, Clone)]
struct RowCache {
    /// Tree revision and index generation the rows were made from.
    key: (u64, u64),
    rows: Rc<Vec<TreeRow>>,
}

impl ProjectTree {
    pub fn toggle(&mut self, path: &str) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_string());
        }

        self.revision += 1;
    }

    pub fn expand(&mut self, path: &str) {
        if self.expanded.insert(path.to_string()) {
            self.revision += 1;
        }
    }

    /// Forgets the open folders and the selection that `exists` no
    /// longer knows, after the folder was read again.
    pub fn keep_existing(&mut self, exists: impl Fn(&str) -> bool) {
        self.expanded.retain(|path| exists(path));
        self.selected = self.selected.take().filter(|path| exists(path));
        self.revision += 1;
    }

    pub fn is_expanded(&self, path: &str) -> bool {
        self.expanded.contains(path)
    }

    /// Flattens the expanded part of the tree into rows, root first. The
    /// rows are computed once per change of the tree or the index, not
    /// once per frame.
    pub fn rows(&self, index: &FileIndex) -> Rc<Vec<TreeRow>> {
        let key = (self.revision, index.generation());

        if let Some(cache) = self.cache.borrow().as_ref().filter(|cache| cache.key == key) {
            return cache.rows.clone();
        }

        let root = index.root().to_string();
        let mut rows = vec![TreeRow { name: file_name_of(&root).to_string(), path: root.clone(), depth: 0, is_dir: true, expanded: true }];
        self.push_children(index, &root, 1, &mut rows);
        let rows = Rc::new(rows);
        *self.cache.borrow_mut() = Some(RowCache { key, rows: rows.clone() });
        rows
    }

    /// Expands every ancestor of `path` and selects it.
    pub fn reveal(&mut self, path: &str, root: &str) {
        let mut current = path;

        while let Some(parent) = aide_workspace::parent_of(current) {
            if parent.len() < root.len() {
                break;
            }

            self.expand(parent);
            current = parent;
        }

        self.selected = Some(path.to_string());
    }

    /// Moves the selection by `delta` rows.
    pub fn move_selection(&mut self, index: &FileIndex, delta: isize) {
        let rows = self.rows(index);
        let current = self.selected.as_ref().and_then(|path| rows.iter().position(|row| &row.path == path)).unwrap_or(0);
        let next = (current as isize + delta).clamp(0, rows.len() as isize - 1) as usize;
        self.selected = Some(rows[next].path.clone());
    }

    fn push_children(&self, index: &FileIndex, dir: &str, depth: usize, rows: &mut Vec<TreeRow>) {
        for child in index.children(dir) {
            let expanded = child.is_dir && self.is_expanded(&child.path);
            let name = file_name_of(&child.path).to_string();
            rows.push(TreeRow { name, path: child.path, depth, is_dir: child.is_dir, expanded });

            if expanded {
                let path = rows[rows.len() - 1].path.clone();
                self.push_children(index, &path, depth + 1, rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_workspace::ScanEntry;

    fn index() -> FileIndex {
        let entries = [("/w/src", true), ("/w/src/main.rs", false), ("/w/src/ui", true), ("/w/src/ui/a.rs", false), ("/w/Cargo.toml", false)]
            .map(|(path, is_dir)| ScanEntry { path: path.to_string(), is_dir });
        FileIndex::new("/w", &entries)
    }

    #[test]
    fn rows_follow_expansion() {
        let mut tree = ProjectTree::default();
        let names = |tree: &ProjectTree| tree.rows(&index()).iter().map(|row| row.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&tree), vec!["w", "src", "Cargo.toml"]);
        tree.toggle("/w/src");
        assert_eq!(names(&tree), vec!["w", "src", "ui", "main.rs", "Cargo.toml"]);
        assert_eq!(tree.rows(&index())[2].depth, 2);
        let index = index();
        assert!(Rc::ptr_eq(&tree.rows(&index), &tree.rows(&index)), "unchanged rows are reused");
        let before = tree.rows(&index);
        tree.toggle("/w/src");
        assert_eq!((before.len(), tree.rows(&index).len()), (5, 3));
    }

    #[test]
    fn reveal_expands_ancestors() {
        let mut tree = ProjectTree::default();
        tree.reveal("/w/src/ui/a.rs", "/w");
        assert!(tree.is_expanded("/w/src") && tree.is_expanded("/w/src/ui"));
        assert_eq!(tree.selected.as_deref(), Some("/w/src/ui/a.rs"));
        tree.move_selection(&index(), -1);
        assert_eq!(tree.selected.as_deref(), Some("/w/src/ui"));
    }
}
