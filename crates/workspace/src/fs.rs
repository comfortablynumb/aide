use crate::error::WorkspaceError;
use crate::paths::{normalize_path, parent_of};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    File,
    Directory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStat {
    pub kind: FileKind,
    pub len: u64,
    pub modified_ms: u64,
}

/// File access used by every crate, so tests never touch the real disk.
pub trait FileSystem: Send + Sync {
    /// The text of a file, however it is stored.
    fn read_to_string(&self, path: &str) -> Result<String, WorkspaceError>;
    fn read(&self, path: &str) -> Result<Vec<u8>, WorkspaceError>;
    fn write(&self, path: &str, content: &[u8]) -> Result<(), WorkspaceError>;
    fn stat(&self, path: &str) -> Result<FileStat, WorkspaceError>;
    /// Names (not full paths) of the entries of a directory, sorted.
    fn read_dir(&self, path: &str) -> Result<Vec<String>, WorkspaceError>;
    fn create_dir_all(&self, path: &str) -> Result<(), WorkspaceError>;
    /// Deletes a file or a folder for good.
    fn remove(&self, path: &str) -> Result<(), WorkspaceError>;
    /// Moves a file or a folder to the system's trash; an error, and the
    /// file stays, where there is none.
    fn trash(&self, path: &str) -> Result<(), WorkspaceError>;
    fn rename(&self, from: &str, to: &str) -> Result<(), WorkspaceError>;

    /// Copies a file.
    fn copy(&self, from: &str, to: &str) -> Result<(), WorkspaceError> {
        self.write(to, &self.read(from)?)
    }

    /// Absolute, normalized form of `path`.
    fn absolute(&self, path: &str) -> String {
        crate::paths::normalize_path(path)
    }

    fn exists(&self, path: &str) -> bool {
        self.stat(path).is_ok()
    }

    fn is_file(&self, path: &str) -> bool {
        matches!(self.stat(path), Ok(stat) if stat.kind == FileKind::File)
    }
}

/// The operating system's file system.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealFs;

impl FileSystem for RealFs {
    fn absolute(&self, path: &str) -> String {
        let absolute = std::path::absolute(path).map(|path| path.to_string_lossy().into_owned());
        crate::paths::normalize_path(&absolute.unwrap_or_else(|_| path.to_string()))
    }

    fn read_to_string(&self, path: &str) -> Result<String, WorkspaceError> {
        Ok(crate::encoding::decode(self.read(path)?).0)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, WorkspaceError> {
        std::fs::read(path).map_err(|error| WorkspaceError::io(path, error))
    }

    fn write(&self, path: &str, content: &[u8]) -> Result<(), WorkspaceError> {
        std::fs::write(path, content).map_err(|error| WorkspaceError::io(path, error))
    }

    /// The system copies it, so a large file is never held in memory.
    fn copy(&self, from: &str, to: &str) -> Result<(), WorkspaceError> {
        std::fs::copy(from, to).map(|_| ()).map_err(|error| WorkspaceError::io(from, error))
    }

    fn stat(&self, path: &str) -> Result<FileStat, WorkspaceError> {
        let metadata = std::fs::metadata(path).map_err(|error| WorkspaceError::io(path, error))?;
        let modified_ms =
            metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map(|duration| duration.as_millis() as u64).unwrap_or(0);
        let kind = if metadata.is_dir() { FileKind::Directory } else { FileKind::File };
        Ok(FileStat { kind, len: metadata.len(), modified_ms })
    }

    fn read_dir(&self, path: &str) -> Result<Vec<String>, WorkspaceError> {
        let entries = std::fs::read_dir(path).map_err(|error| WorkspaceError::io(path, error))?;
        let mut names: Vec<String> = entries.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        Ok(names)
    }

    fn create_dir_all(&self, path: &str) -> Result<(), WorkspaceError> {
        std::fs::create_dir_all(path).map_err(|error| WorkspaceError::io(path, error))
    }

    fn remove(&self, path: &str) -> Result<(), WorkspaceError> {
        let result = if std::path::Path::new(path).is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        result.map_err(|error| WorkspaceError::io(path, error))
    }

    fn trash(&self, path: &str) -> Result<(), WorkspaceError> {
        crate::trash::move_to_trash(path)
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), WorkspaceError> {
        std::fs::rename(from, to).map_err(|error| WorkspaceError::io(from, error))
    }
}

/// In-memory file system for tests and for headless experiments.
#[derive(Debug)]
pub struct MemoryFs {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// Counts writes; the count at its last write stands for the time
    /// a file was modified.
    written: Mutex<(u64, BTreeMap<String, u64>)>,
    /// What was moved to the trash; `None` for a drive without one.
    trashed: Mutex<Option<Vec<String>>>,
}

impl Default for MemoryFs {
    fn default() -> Self {
        Self { files: Mutex::default(), written: Mutex::default(), trashed: Mutex::new(Some(Vec::new())) }
    }
}

impl MemoryFs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Builder-style helper: adds a file and returns the file system.
    pub fn with_file(self, path: &str, content: &str) -> Self {
        self.files.lock().unwrap().insert(normalize_path(path), content.as_bytes().to_vec());
        self
    }

    /// Builder-style helper: a drive that has no trash.
    pub fn without_trash(self) -> Self {
        *self.trashed.lock().unwrap() = None;
        self
    }

    fn missing(path: &str) -> WorkspaceError {
        WorkspaceError::io(path, "not found")
    }

    /// Something came or went in the folders above `path`: they count as
    /// changed, as on a real disk.
    fn touch_folders(&self, path: &str) {
        let mut written = self.written.lock().unwrap();
        written.0 += 1;
        let count = written.0;
        written.1.extend(std::iter::successors(parent_of(path), |folder| parent_of(folder)).map(|folder| (folder.to_string(), count)));
    }

    /// When a file or folder was last changed.
    fn changed_at(&self, path: &str) -> u64 {
        self.written.lock().unwrap().1.get(path).copied().unwrap_or(0)
    }

    fn is_dir(&self, path: &str) -> bool {
        let prefix = format!("{}/", path.trim_end_matches('/'));
        self.files.lock().unwrap().keys().any(|key| key.starts_with(&prefix))
    }
}

impl FileSystem for MemoryFs {
    fn read_to_string(&self, path: &str) -> Result<String, WorkspaceError> {
        Ok(crate::encoding::decode(self.read(path)?).0)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, WorkspaceError> {
        let path = normalize_path(path);
        self.files.lock().unwrap().get(&path).cloned().ok_or_else(|| Self::missing(&path))
    }

    fn write(&self, path: &str, content: &[u8]) -> Result<(), WorkspaceError> {
        let path = normalize_path(path);
        let mut written = self.written.lock().unwrap();
        written.0 += 1;
        let count = written.0;
        written.1.insert(path.clone(), count);
        drop(written);
        let is_new = self.files.lock().unwrap().insert(path.clone(), content.to_vec()).is_none();

        if is_new {
            self.touch_folders(&path);
        }

        Ok(())
    }

    fn stat(&self, path: &str) -> Result<FileStat, WorkspaceError> {
        let path = normalize_path(path);

        if let Some(content) = self.files.lock().unwrap().get(&path) {
            return Ok(FileStat { kind: FileKind::File, len: content.len() as u64, modified_ms: self.changed_at(&path) });
        }

        if self.is_dir(&path) {
            return Ok(FileStat { kind: FileKind::Directory, len: 0, modified_ms: self.changed_at(&path) });
        }

        Err(Self::missing(&path))
    }

    fn read_dir(&self, path: &str) -> Result<Vec<String>, WorkspaceError> {
        let prefix = format!("{}/", normalize_path(path).trim_end_matches('/'));
        let files = self.files.lock().unwrap();
        let mut names: Vec<String> =
            files.keys().filter_map(|key| key.strip_prefix(&prefix)).map(|rest| rest.split('/').next().unwrap_or(rest).to_string()).collect();
        names.dedup();
        Ok(names)
    }

    fn create_dir_all(&self, _path: &str) -> Result<(), WorkspaceError> {
        Ok(())
    }

    fn remove(&self, path: &str) -> Result<(), WorkspaceError> {
        let path = normalize_path(path);
        let prefix = format!("{path}/");
        let mut files = self.files.lock().unwrap();
        let before = files.len();
        files.retain(|key, _| key != &path && !key.starts_with(&prefix));

        if files.len() == before {
            return Err(Self::missing(&path));
        }

        drop(files);
        self.touch_folders(&path);
        Ok(())
    }

    fn trash(&self, path: &str) -> Result<(), WorkspaceError> {
        let mut trashed = self.trashed.lock().unwrap();
        let trashed = trashed.as_mut().ok_or_else(|| WorkspaceError::io(path, "this drive has no trash"))?;
        self.remove(path)?;
        trashed.push(normalize_path(path));
        Ok(())
    }

    /// Moves a file, or a folder with everything below it.
    fn rename(&self, from: &str, to: &str) -> Result<(), WorkspaceError> {
        let (from, to) = (normalize_path(from), normalize_path(to));
        let inside = format!("{from}/");
        let mut files = self.files.lock().unwrap();
        let moved: Vec<String> = files.keys().filter(|key| **key == from || key.starts_with(&inside)).cloned().collect();

        if moved.is_empty() {
            return Err(Self::missing(&from));
        }

        for key in moved {
            let content = files.remove(&key).unwrap_or_default();
            files.insert(format!("{to}{}", &key[from.len()..]), content);
        }

        drop(files);
        self.touch_folders(&from);
        self.touch_folders(&to);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_fs_lists_directories() {
        let fs = MemoryFs::new().with_file("/w/src/a.rs", "a").with_file("/w/src/b.rs", "b").with_file("/w/x.toml", "");
        assert_eq!(fs.read_dir("/w").unwrap(), vec!["src", "x.toml"]);
        assert_eq!(fs.stat("/w/src").unwrap().kind, FileKind::Directory);
        assert!(fs.is_file("/w/src/a.rs"));
        assert!(!fs.exists("/w/nope"));
        fs.write("/w/old.txt", &[b'a', 0xff]).unwrap();
        assert_eq!(fs.read_to_string("/w/old.txt").unwrap(), "a\u{ff}", "not UTF-8: no byte is lost");
    }

    #[test]
    fn memory_fs_renames_and_removes() {
        let fs = MemoryFs::new().with_file("/w/a.rs", "a");
        fs.rename("/w/a.rs", "/w/b.rs").unwrap();
        assert_eq!(fs.read_to_string("/w/b.rs").unwrap(), "a");
        fs.remove("/w/b.rs").unwrap();
        assert!(fs.remove("/w/b.rs").is_err());
    }
}
