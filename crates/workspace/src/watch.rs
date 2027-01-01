//! Notices files and folders that other programs add, delete or rename.
//! A folder's time of change moves when something in it comes or goes, so
//! asking for that time is enough; only folders that changed are listed.
//! Files whose text somebody wants to follow are asked one by one: see
//! `touched.rs`.

use crate::fs::FileSystem;
use crate::index::{FileIndex, Paths};
use crate::paths::{file_name_of, parent_of};
use crate::scan::{ScanEntry, WorkspaceScanner};
use crate::touched::{key_of, FileStamps, Touched};
use std::collections::{HashMap, HashSet};

/// Files whose text decides which others belong to the project.
const IGNORE_FILES: [&str; 2] = [".gitignore", ".ignore"];

/// What a look reads from.
#[derive(Clone, Copy)]
pub struct Disk<'a> {
    pub fs: &'a dyn FileSystem,
    pub scanner: &'a dyn WorkspaceScanner,
}

/// A project as far as it is known: its folder, and what is in it.
#[derive(Clone, Copy)]
pub struct KnownProject<'a> {
    pub root: &'a str,
    pub paths: &'a Paths,
}

/// When each folder of a project last changed. Folders are kept as hashes
/// of their paths: sixteen bytes each, however long the path.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FolderWatch {
    stamps: HashMap<u64, u64>,
    files: FileStamps,
}

/// What a look at the folders found.
#[derive(Debug)]
pub struct Look {
    /// The folders as they are now, for the next look.
    pub folders: FolderWatch,
    /// The files as they are now; `None` when none came or went.
    pub index: Option<FileIndex>,
    /// What happened to the files somebody follows.
    pub touched: Touched,
}

/// What came and went in the folders that changed.
#[derive(Debug, Default)]
struct Changes {
    added: Vec<ScanEntry>,
    removed: HashSet<String>,
}

impl Changes {
    fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    fn touches_rules(&self) -> bool {
        self.added.iter().map(|entry| entry.path.as_str()).chain(self.removed.iter().map(String::as_str)).any(is_ignore_file)
    }
}

fn is_ignore_file(path: &str) -> bool {
    IGNORE_FILES.contains(&file_name_of(path))
}

/// The entries known so far of each of `folders`, and which are folders.
fn known_in<'a>(paths: &'a Paths, folders: &[&'a str]) -> HashMap<&'a str, HashMap<&'a str, bool>> {
    let mut known: HashMap<&str, HashMap<&str, bool>> = folders.iter().map(|folder| (*folder, HashMap::new())).collect();

    for (path, is_dir) in paths.iter() {
        if let Some(entries) = parent_of(path).and_then(|parent| known.get_mut(parent)) {
            entries.insert(path, is_dir);
        }
    }

    known
}

/// The whole project read again; `None` when it holds the same files.
fn read_again(disk: Disk, root: &str, paths: &Paths) -> Option<FileIndex> {
    let index = FileIndex::new(root, &disk.scanner.scan(root));
    let same = index.len() == paths.iter().count() && paths.iter().all(|(path, _)| index.contains(path));
    (!same).then_some(index)
}

impl FolderWatch {
    /// Looks at the folders of a project, and at its files with the
    /// extensions `kinds`. The first look only remembers them; a later
    /// one compares with the look before.
    pub fn look(&self, disk: Disk, known: KnownProject, kinds: &[String]) -> Look {
        // The project folder itself is gone, or its drive is.
        if !disk.fs.exists(known.root) {
            return Look { folders: self.clone(), index: None, touched: Touched::default() };
        }

        let paths = known.paths;
        let (mut folders, index) = self.look_at_folders(disk, known);
        let now = index.as_ref().map(FileIndex::snapshot);
        let (files, touched) = self.files.look(disk.fs, (paths, now.as_deref().unwrap_or(paths)), kinds);
        folders.files = files;
        Look { folders, index, touched }
    }

    /// The folders as they are now, and the files when some came or went.
    fn look_at_folders(&self, disk: Disk, KnownProject { root, paths }: KnownProject) -> (FolderWatch, Option<FileIndex>) {
        let mut folders = FolderWatch { stamps: HashMap::with_capacity(self.stamps.len()), files: FileStamps::default() };
        let inside = paths.iter().filter(|(_, is_dir)| *is_dir).map(|(path, _)| path);
        let changed: Vec<&str> = std::iter::once(root).chain(inside).filter(|folder| folders.sees_change(self, disk.fs, folder) == Some(true)).collect();
        let rules: Vec<&str> = paths.files().filter(|path| is_ignore_file(path)).collect();
        let new_rules = rules.into_iter().filter(|file| folders.sees_change(self, disk.fs, file) == Some(true)).count() > 0;
        let index = match (self.stamps.is_empty(), new_rules) {
            (true, _) => None,
            (false, true) => read_again(disk, root, paths),
            (false, false) => folders.compare(disk, paths, &changed).and_then(|changes| match changes.touches_rules() {
                true => read_again(disk, root, paths),
                false => Some(FileIndex::with_changes(root, paths, &changes.added, &changes.removed)),
            }),
        };
        (folders, index)
    }

    /// Remembers when `path` last changed, and tells whether that is news
    /// to `before`; `None` when it is not there.
    fn sees_change(&mut self, before: &FolderWatch, fs: &dyn FileSystem, path: &str) -> Option<bool> {
        let (key, modified) = (key_of(path), fs.stat(path).ok()?.modified_ms);
        self.stamps.insert(key, modified);
        Some(before.stamps.get(&key) != Some(&modified))
    }

    /// Lists the changed folders; `None` when they hold what they held.
    fn compare(&mut self, disk: Disk, paths: &Paths, changed: &[&str]) -> Option<Changes> {
        if changed.is_empty() {
            return None;
        }

        let mut changes = Changes::default();

        for (folder, mut known) in known_in(paths, changed) {
            let Some(listed) = disk.scanner.list(folder) else {
                // Not readable right now: looked at again next time.
                self.stamps.remove(&key_of(folder));
                continue;
            };

            for entry in listed {
                if known.get(entry.path.as_str()) == Some(&entry.is_dir) {
                    known.remove(entry.path.as_str());
                    continue;
                }

                let below = if entry.is_dir { disk.scanner.scan(&entry.path) } else { Vec::new() };
                changes.added.push(entry);
                changes.added.extend(below);
            }

            changes.removed.extend(known.into_keys().map(str::to_string));
        }

        (!changes.is_empty()).then_some(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::{FileKind, MemoryFs};

    /// Lists a [`MemoryFs`]; the names in its `.gitignore` are left out.
    struct Lister<'a>(&'a MemoryFs);

    impl WorkspaceScanner for Lister<'_> {
        fn scan(&self, root: &str) -> Vec<ScanEntry> {
            let mut entries = self.list(root).unwrap_or_default();
            let mut next = 0;

            while next < entries.len() {
                let entry = entries[next].clone();
                next += 1;

                if entry.is_dir {
                    entries.extend(self.list(&entry.path).unwrap_or_default());
                }
            }

            entries
        }

        fn list(&self, folder: &str) -> Option<Vec<ScanEntry>> {
            let ignored = self.0.read_to_string("/w/.gitignore").unwrap_or_default();
            let names = self.0.read_dir(folder).ok()?;
            let entry = |name: String| {
                let path = format!("{folder}/{name}");
                let is_dir = self.0.stat(&path).is_ok_and(|stat| stat.kind == FileKind::Directory);
                ScanEntry { path, is_dir }
            };
            Some(names.into_iter().filter(|name| !ignored.lines().any(|line| line == name)).map(entry).collect())
        }
    }

    struct Project {
        fs: MemoryFs,
        folders: FolderWatch,
        index: FileIndex,
        touched: Touched,
    }

    impl Project {
        fn new(fs: MemoryFs) -> Self {
            let index = FileIndex::new("/w", &Lister(&fs).scan("/w"));
            let mut project = Self { fs, folders: FolderWatch::default(), index, touched: Touched::default() };
            assert!(!project.look(), "the first look only remembers");
            project
        }

        /// Looks once; true when files came or went.
        fn look(&mut self) -> bool {
            let scanner = Lister(&self.fs);
            let known = KnownProject { root: "/w", paths: &self.index.snapshot() };
            let look = self.folders.look(Disk { fs: &self.fs, scanner: &scanner }, known, &["rs".to_string()]);
            self.folders = look.folders;
            let changed = look.index.is_some();
            self.index = look.index.unwrap_or_else(|| self.index.clone());
            self.touched = look.touched;
            changed
        }

        fn files(&self) -> Vec<&str> {
            let mut files: Vec<&str> = self.index.files().collect();
            files.sort_unstable();
            files
        }
    }

    fn project() -> Project {
        Project::new(MemoryFs::new().with_file("/w/a.rs", "").with_file("/w/src/b.rs", "").with_file("/w/src/deep/c.rs", ""))
    }

    #[test]
    fn files_that_come_and_go_are_noticed() {
        let mut project = project();
        assert!(!project.look());
        project.fs.write("/w/src/new.rs", b"").unwrap();
        project.fs.remove("/w/a.rs").unwrap();
        assert!(project.look());
        assert_eq!(project.files(), ["/w/src/b.rs", "/w/src/deep/c.rs", "/w/src/new.rs"]);
        assert!(!project.look(), "told once");
        project.fs.write("/w/src/new.rs", b"other text").unwrap();
        assert!(!project.look(), "the same files with other text");
    }

    #[test]
    fn files_of_folders_that_come_and_go_are_told_one_by_one() {
        let mut project = project();
        project.fs.rename("/w/src", "/w/lib").unwrap();
        project.fs.write("/w/a.rs", b"text").unwrap();
        project.look();
        let Touched { mut created, changed, mut deleted } = project.touched.clone();
        created.sort_unstable();
        deleted.sort_unstable();
        assert_eq!(created, ["/w/lib/b.rs", "/w/lib/deep/c.rs"]);
        assert_eq!((changed.as_slice(), deleted), (["/w/a.rs".to_string()].as_slice(), vec!["/w/src/b.rs".to_string(), "/w/src/deep/c.rs".into()]));
        project.look();
        assert!(project.touched.is_empty());
    }

    #[test]
    fn whole_folders_come_and_go() {
        let mut project = project();
        project.fs.write("/w/lib/x/one.rs", b"").unwrap();
        project.fs.remove("/w/src").unwrap();
        assert!(project.look());
        assert_eq!(project.files(), ["/w/a.rs", "/w/lib/x/one.rs"]);
        assert!(project.index.contains("/w/lib/x") && !project.index.contains("/w/src/deep"));
        project.look();
        project.fs.write("/w/lib/x/two.rs", b"").unwrap();
        assert!(project.look(), "new folders are watched too");
        assert_eq!(project.files().len(), 3);
    }

    #[test]
    fn a_change_of_the_ignore_rules_reads_everything_again() {
        let mut project = project();
        project.fs.write("/w/.gitignore", b"deep").unwrap();
        assert!(project.look());
        assert_eq!(project.files(), ["/w/.gitignore", "/w/a.rs", "/w/src/b.rs"]);
        project.look();
        project.fs.write("/w/.gitignore", b"a.rs").unwrap();
        assert!(project.look());
        assert_eq!(project.files(), ["/w/.gitignore", "/w/src/b.rs", "/w/src/deep/c.rs"]);
        project.fs.write("/w/a.rs", b"").unwrap();
        assert!(!project.look(), "ignored files are no news");
    }

    #[test]
    fn a_project_folder_that_is_gone_empties_nothing() {
        let mut project = project();
        project.fs.rename("/w", "/away").unwrap();
        assert!(!project.look());
        assert_eq!(project.files().len(), 3);
        project.fs.rename("/away", "/w").unwrap();
        project.look();
        assert_eq!(project.files().len(), 3);
    }
}
