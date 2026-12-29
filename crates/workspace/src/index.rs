use crate::fuzzy::{fuzzy_score, is_subsequence};
use crate::paths::{file_name_of, parent_of, relative_to};
use crate::scan::{ScanEntry, PROJECT_MARKERS};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Source of [`FileIndex::generation`] values; no two states share one.
static GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// A fuzzy file search hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatch {
    pub path: String,
    /// Path relative to the workspace root, for display.
    pub relative: String,
    pub score: i32,
}

/// Compact in-memory list of workspace paths. All paths live in one string
/// arena; an entry is three integers, so 50k files cost a few megabytes.
/// The children of every folder are kept sorted, so listing a folder costs
/// its own size, not the size of the project.
#[derive(Debug, Default, Clone)]
pub struct FileIndex {
    root: String,
    /// Shared with the searches under way; see [`FileIndex::snapshot`].
    paths: Arc<Paths>,
    /// Entry numbers of each folder's direct children, in display order.
    by_parent: HashMap<String, Vec<u32>>,
    generation: u64,
}

/// Room added to the arena when it is full. The arena is sized to what
/// it holds: letting it double would waste megabytes on a large project.
const ARENA_STEP: usize = 64 * 1024;
const ENTRY_STEP: usize = 1024;

/// The paths of a project in one string, and where each one is in it.
/// Cheap to hand to another thread: a search reads a snapshot while the
/// index goes on changing.
#[derive(Debug, Default, Clone)]
pub struct Paths {
    arena: String,
    entries: Vec<IndexEntry>,
}

impl Paths {
    fn with_room_for(scanned: &[ScanEntry]) -> Self {
        let bytes = scanned.iter().map(|entry| entry.path.len()).sum();
        Self { arena: String::with_capacity(bytes), entries: Vec::with_capacity(scanned.len()) }
    }

    /// Absolute paths of every file (directories excluded).
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().filter(|entry| !entry.is_dir).map(|entry| self.path(entry))
    }

    /// Every path, and whether it is a folder.
    pub fn iter(&self) -> impl Iterator<Item = (&str, bool)> + Clone {
        self.entries.iter().map(|entry| (self.path(entry), entry.is_dir))
    }

    /// Bytes the paths take in memory.
    fn bytes(&self) -> usize {
        self.arena.capacity() + self.entries.capacity() * std::mem::size_of::<IndexEntry>()
    }

    fn push(&mut self, path: &str, is_dir: bool) {
        if self.arena.capacity() - self.arena.len() < path.len() {
            self.arena.reserve_exact(path.len() + ARENA_STEP);
        }

        if self.entries.capacity() == self.entries.len() {
            self.entries.reserve_exact(ENTRY_STEP);
        }

        let start = self.arena.len() as u32;
        self.arena.push_str(path);
        self.entries.push(IndexEntry { start, len: path.len() as u32, is_dir });
    }

    fn path(&self, entry: &IndexEntry) -> &str {
        &self.arena[entry.start as usize..(entry.start + entry.len) as usize]
    }
}

#[derive(Debug, Clone, Copy)]
struct IndexEntry {
    start: u32,
    len: u32,
    is_dir: bool,
}

impl FileIndex {
    pub fn new(root: &str, scanned: &[ScanEntry]) -> Self {
        let mut paths = Paths::with_room_for(scanned);

        for entry in scanned {
            paths.push(&entry.path, entry.is_dir);
        }

        Self::of(root, paths)
    }

    /// The files of `paths` without those `removed`, nor what was below
    /// them, and with those `added`.
    pub fn with_changes(root: &str, paths: &Paths, added: &[ScanEntry], removed: &HashSet<String>) -> Self {
        let is_gone = |path: &str| std::iter::successors(Some(path), |path| parent_of(path)).any(|path| removed.contains(path));
        let left = paths.iter().filter(|(path, _)| removed.is_empty() || !is_gone(path));
        let all = || left.clone().chain(added.iter().map(|entry| (entry.path.as_str(), entry.is_dir)));
        let (count, bytes) = all().fold((0, 0), |(count, bytes), (path, _)| (count + 1, bytes + path.len()));
        let mut changed = Paths { arena: String::with_capacity(bytes), entries: Vec::with_capacity(count) };

        for (path, is_dir) in all() {
            changed.push(path, is_dir);
        }

        Self::of(root, changed)
    }

    fn of(root: &str, paths: Paths) -> Self {
        let mut index = Self { root: root.to_string(), paths: Arc::new(paths), ..Self::default() };
        index.rebuild();
        index
    }

    /// Changes whenever the index does; lets callers cache what they
    /// derive from it.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    pub fn len(&self) -> usize {
        self.paths.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paths.entries.is_empty()
    }

    /// Bytes the paths take in memory.
    pub fn path_bytes(&self) -> usize {
        self.paths.bytes()
    }

    /// Absolute paths of every file (directories excluded).
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.paths.files()
    }

    /// The paths as they are now, for another thread to read. Nothing is
    /// copied unless the index changes while the snapshot is in use.
    pub fn snapshot(&self) -> Arc<Paths> {
        self.paths.clone()
    }

    /// Files whose name is one of the known project markers.
    pub fn project_markers(&self) -> Vec<&str> {
        self.files().filter(|path| PROJECT_MARKERS.contains(&file_name_of(path))).collect()
    }

    /// Direct children of `dir`, directories first, then by name.
    pub fn children(&self, dir: &str) -> Vec<ScanEntry> {
        let numbers = self.by_parent.get(dir).map(Vec::as_slice).unwrap_or_default();
        numbers
            .iter()
            .map(|number| &self.paths.entries[*number as usize])
            .map(|entry| ScanEntry { path: self.path(entry).to_string(), is_dir: entry.is_dir })
            .collect()
    }

    /// Best `limit` files for `query`, matching the path relative to the root.
    pub fn fuzzy_files(&self, query: &str, limit: usize) -> Vec<FileMatch> {
        // Scores are compared before any path is copied: of a large
        // project nearly every file is ruled out or left unlisted.
        let mut scored: Vec<(i32, &str)> = self.files().filter_map(|path| self.score_file(query, path).map(|score| (score, path))).collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.len().cmp(&b.1.len())));
        scored.truncate(limit);
        let found = |(score, path): (i32, &str)| FileMatch { path: path.to_string(), relative: relative_to(path, &self.root).to_string(), score };
        scored.into_iter().map(found).collect()
    }

    pub fn insert(&mut self, path: &str, is_dir: bool) {
        if self.contains(path) {
            return;
        }

        self.push(path, is_dir);
        let number = self.paths.entries.len() as u32 - 1;
        let parent = parent_of(path).unwrap_or_default().to_string();
        let mut siblings = self.by_parent.remove(&parent).unwrap_or_default();
        siblings.push(number);
        self.sort_children(&mut siblings);
        self.by_parent.insert(parent, siblings);
        self.generation = next_generation();
    }

    /// Adds many entries at once, such as a folder that was just copied.
    pub fn insert_all(&mut self, entries: &[ScanEntry]) {
        for entry in entries {
            if !self.contains(&entry.path) {
                self.push(&entry.path, entry.is_dir);
            }
        }

        self.rebuild();
    }

    /// Removes `path` and everything below it.
    pub fn remove(&mut self, path: &str) {
        let prefix = format!("{path}/");
        let paths = Arc::make_mut(&mut self.paths);
        let arena = &paths.arena;
        paths.entries.retain(|entry| {
            let candidate = &arena[entry.start as usize..(entry.start + entry.len) as usize];
            candidate != path && !candidate.starts_with(&prefix)
        });
        self.rebuild();
    }

    pub fn contains(&self, path: &str) -> bool {
        let siblings = parent_of(path).and_then(|parent| self.by_parent.get(parent));
        siblings.is_some_and(|siblings| siblings.iter().any(|number| self.path(&self.paths.entries[*number as usize]) == path))
    }

    /// Groups the entries by folder again, each group in display order.
    fn rebuild(&mut self) {
        let mut by_parent: HashMap<String, Vec<u32>> = HashMap::new();

        for (number, entry) in self.paths.entries.iter().enumerate() {
            let parent = parent_of(self.path(entry)).unwrap_or_default();

            match by_parent.get_mut(parent) {
                Some(siblings) => siblings.push(number as u32),
                None => {
                    by_parent.insert(parent.to_string(), vec![number as u32]);
                }
            }
        }

        for siblings in by_parent.values_mut() {
            self.sort_children(siblings);
        }

        self.by_parent = by_parent;
        self.generation = next_generation();
    }

    /// Display order: folders first, then by name without regard to case.
    fn sort_children(&self, siblings: &mut [u32]) {
        siblings.sort_by_cached_key(|number| {
            let entry = &self.paths.entries[*number as usize];
            (!entry.is_dir, file_name_of(self.path(entry)).to_lowercase())
        });
    }

    fn score_file(&self, query: &str, path: &str) -> Option<i32> {
        let relative = relative_to(path, &self.root);
        let by_path = is_subsequence(query, relative).then(|| fuzzy_score(query, relative)).flatten()?;
        let by_name = fuzzy_score(query, file_name_of(path)).map(|found| found.score + 20).unwrap_or(i32::MIN);
        Some(by_path.score.max(by_name))
    }

    fn push(&mut self, path: &str, is_dir: bool) {
        Arc::make_mut(&mut self.paths).push(path, is_dir);
    }

    fn path(&self, entry: &IndexEntry) -> &str {
        self.paths.path(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> FileIndex {
        let entries = ["/w/src", "/w/src/main.rs", "/w/src/buffer.rs", "/w/Cargo.toml", "/w/docs", "/w/docs/main_notes.md"]
            .iter()
            .map(|path| ScanEntry { path: path.to_string(), is_dir: !path.contains('.') })
            .collect::<Vec<_>>();
        FileIndex::new("/w", &entries)
    }

    #[test]
    fn lists_children_directories_first() {
        let children = index().children("/w");
        let names: Vec<&str> = children.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(names, vec!["/w/docs", "/w/src", "/w/Cargo.toml"]);
    }

    #[test]
    fn fuzzy_search_ranks_file_name_matches_first() {
        let matches = index().fuzzy_files("main", 10);
        assert_eq!(matches[0].relative, "src/main.rs");
        assert_eq!(matches.len(), 2);
    }

    #[test]
    fn finds_project_markers() {
        assert_eq!(index().project_markers(), vec!["/w/Cargo.toml"]);
    }

    #[test]
    fn insert_and_remove_keep_index_consistent() {
        let mut index = index();
        index.insert("/w/src/new.rs", false);
        index.insert("/w/src/new.rs", false);
        assert_eq!(index.len(), 7);
        assert_eq!(
            index.children("/w/src").iter().map(|entry| entry.path.as_str()).collect::<Vec<_>>(),
            ["/w/src/buffer.rs", "/w/src/main.rs", "/w/src/new.rs"]
        );
        let before = index.generation();
        index.remove("/w/src");
        assert_eq!(index.files().count(), 2);
        assert!(index.children("/w/src").is_empty() && !index.contains("/w/src/main.rs") && index.generation() != before);
        index.insert_all(&[ScanEntry { path: "/w/lib".into(), is_dir: true }, ScanEntry { path: "/w/lib/a.rs".into(), is_dir: false }]);
        assert!(index.contains("/w/lib/a.rs") && index.children("/w")[1].path == "/w/lib");
    }

    #[test]
    fn a_snapshot_keeps_the_paths_it_was_taken_with_and_the_index_stays_small() {
        let mut index = index();
        let before: Vec<String> = index.files().map(str::to_string).collect();
        let snapshot = index.snapshot();
        index.insert("/w/later.rs", false);
        index.remove(&before[0]);
        assert_eq!(snapshot.files().collect::<Vec<_>>(), before);
        assert!(index.contains("/w/later.rs") && !index.contains(&before[0]));
        let scanned: Vec<ScanEntry> = (0..5000).map(|number| ScanEntry { path: format!("/w/src/file{number}.rs"), is_dir: false }).collect();
        let large = FileIndex::new("/w", &scanned);
        let text: usize = scanned.iter().map(|entry| entry.path.len()).sum();
        assert_eq!(large.path_bytes(), text + 5000 * std::mem::size_of::<IndexEntry>(), "no spare room is kept");
    }
}
