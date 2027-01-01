//! Notices files whose text other programs changed. Somebody who reads
//! files by themselves, as language servers do, has to hear about it.

use crate::fs::FileSystem;
use crate::index::Paths;
use crate::paths::file_name_of;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

/// Files that came, changed or went on disk.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Touched {
    pub created: Vec<String>,
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
}

impl Touched {
    pub fn is_empty(&self) -> bool {
        self.created.is_empty() && self.changed.is_empty() && self.deleted.is_empty()
    }

    /// All of them, whatever happened.
    pub fn into_files(self) -> Vec<String> {
        [self.created, self.changed, self.deleted].concat()
    }

    /// Only the files with these extensions.
    pub fn of_kinds(&self, kinds: &[String]) -> Self {
        let pick = |files: &[String]| files.iter().filter(|file| is_of_kind(file, kinds)).cloned().collect();
        Self { created: pick(&self.created), changed: pick(&self.changed), deleted: pick(&self.deleted) }
    }
}

/// Whether the extension of a file is one of `kinds`.
pub fn is_of_kind(path: &str, kinds: &[String]) -> bool {
    let extension = file_name_of(path).rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|extension| kinds.iter().any(|kind| kind.eq_ignore_ascii_case(extension)))
}

pub(crate) fn key_of(path: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish()
}

/// When the files of some kinds last changed: a hash of the path and a
/// time for each, sorted, so a file costs sixteen bytes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct FileStamps {
    kinds: Vec<String>,
    stamps: Vec<(u64, u64)>,
}

impl FileStamps {
    fn get(&self, key: u64) -> Option<u64> {
        self.stamps.binary_search_by_key(&key, |(key, _)| *key).ok().map(|at| self.stamps[at].1)
    }

    /// The files of `kinds` in `now`, and what happened to them since
    /// this look, which saw those in `before`. Kinds that were not looked
    /// at then are only remembered.
    pub(crate) fn look(&self, fs: &dyn FileSystem, (before, now): (&Paths, &Paths), kinds: &[String]) -> (Self, Touched) {
        let known: Vec<String> = kinds.iter().filter(|kind| self.kinds.contains(kind)).cloned().collect();
        let mut found = Self { kinds: kinds.to_vec(), stamps: Vec::with_capacity(self.stamps.len()) };
        let mut touched = Touched::default();

        for path in now.files().filter(|path| is_of_kind(path, kinds)) {
            let Ok(stat) = fs.stat(path) else {
                continue;
            };
            let key = key_of(path);
            found.stamps.push((key, stat.modified_ms));

            match self.get(key) {
                _ if !is_of_kind(path, &known) => {}
                None => touched.created.push(path.to_string()),
                Some(modified) if modified != stat.modified_ms => touched.changed.push(path.to_string()),
                Some(_) => {}
            }
        }

        found.stamps.sort_unstable();
        let is_gone = |path: &&str| is_of_kind(path, &known) && self.get(key_of(path)).is_some() && found.get(key_of(path)).is_none();
        touched.deleted = before.files().filter(is_gone).map(str::to_string).collect();
        (found, touched)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::MemoryFs;
    use crate::index::FileIndex;
    use crate::scan::ScanEntry;
    use std::sync::Arc;

    fn paths(files: &[&str]) -> Arc<Paths> {
        let entries: Vec<ScanEntry> = files.iter().map(|path| ScanEntry { path: path.to_string(), is_dir: false }).collect();
        FileIndex::new("/w", &entries).snapshot()
    }

    fn kinds(kinds: &[&str]) -> Vec<String> {
        kinds.iter().map(|kind| kind.to_string()).collect()
    }

    fn touched(created: &[&str], changed: &[&str], deleted: &[&str]) -> Touched {
        Touched { created: kinds(created), changed: kinds(changed), deleted: kinds(deleted) }
    }

    #[test]
    fn files_that_came_changed_and_went_are_told_apart() {
        let fs = MemoryFs::new().with_file("/w/a.go", "").with_file("/w/b.go", "").with_file("/w/notes.txt", "");
        let before = paths(&["/w/a.go", "/w/b.go", "/w/notes.txt"]);
        let (first, news) = FileStamps::default().look(&fs, (&before, &before), &kinds(&["go"]));
        assert!(news.is_empty(), "the first look only remembers");
        fs.write("/w/a.go", b"package a").unwrap();
        fs.write("/w/c.go", b"").unwrap();
        fs.write("/w/notes.txt", b"nobody reads this").unwrap();
        fs.remove("/w/b.go").unwrap();
        let now = paths(&["/w/a.go", "/w/c.go", "/w/notes.txt"]);
        let (second, news) = first.look(&fs, (&before, &now), &kinds(&["go"]));
        assert_eq!(news, touched(&["/w/c.go"], &["/w/a.go"], &["/w/b.go"]));
        assert!(second.look(&fs, (&now, &now), &kinds(&["go"])).1.is_empty(), "told once");
    }

    #[test]
    fn kinds_somebody_starts_to_read_are_no_news() {
        let fs = MemoryFs::new().with_file("/w/a.go", "").with_file("/w/a.c", "");
        let all = paths(&["/w/a.go", "/w/a.c"]);
        let first = FileStamps::default().look(&fs, (&all, &all), &kinds(&["go"])).0;
        fs.write("/w/a.c", b"int x;").unwrap();
        let (second, news) = first.look(&fs, (&all, &all), &kinds(&["go", "c"]));
        assert!(news.is_empty());
        fs.write("/w/a.c", b"int y;").unwrap();
        assert_eq!(second.look(&fs, (&all, &all), &kinds(&["go", "c"])).1, touched(&[], &["/w/a.c"], &[]));
        assert!(second.look(&fs, (&all, &all), &[]).0.stamps.is_empty(), "nobody reads them any more");
    }

    #[test]
    fn news_can_be_narrowed_to_some_kinds() {
        let news = touched(&["/w/a.go"], &["/w/go.mod", "/w/a.C"], &["/w/b.py", "/w/go"]);
        assert_eq!(news.of_kinds(&kinds(&["go", "mod"])), touched(&["/w/a.go"], &["/w/go.mod"], &[]));
        assert_eq!(news.of_kinds(&kinds(&["c"])), touched(&[], &["/w/a.C"], &[]));
        assert!(news.of_kinds(&[]).is_empty());
    }
}
