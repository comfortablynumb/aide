//! How a server finds out that other programs changed a file.

use crate::uri::path_to_uri;
use serde_json::{json, Value};

/// Types of `FileEvent` in the protocol.
const CREATED: u8 = 1;
const CHANGED: u8 = 2;
const DELETED: u8 = 3;

/// Files that came, changed or went on disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct FilesOnDisk<'a> {
    pub created: &'a [String],
    pub changed: &'a [String],
    pub deleted: &'a [String],
}

impl<'a> FilesOnDisk<'a> {
    fn all(self) -> impl Iterator<Item = (&'a String, u8)> {
        let of = |files: &'a [String], kind: u8| files.iter().map(move |file| (file, kind));
        of(self.created, CREATED).chain(of(self.changed, CHANGED)).chain(of(self.deleted, DELETED))
    }
}

/// What is left to do after a server was told about files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterTouch {
    Nothing,
    /// Each file has to be handed over for the server's index: see
    /// [`crate::LanguageServer::reread`].
    Reread,
    /// The compiler has to be asked to look: see
    /// [`crate::LanguageServer::check`].
    Check,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Watching {
    /// The client tells it, as the protocol has it.
    Told,
    /// clangd reads headers again when something is saved; files go into
    /// its index when it starts or when they are opened.
    Saved,
    /// rust-analyzer looks at the disk itself, but runs the compiler only
    /// when something is saved or when it is asked to.
    Checks,
}

impl Watching {
    /// The way of the server called `name`.
    pub(crate) fn of(name: Option<&str>) -> Self {
        match name {
            Some("rust-analyzer") => Self::Checks,
            Some("clangd") => Self::Saved,
            _ => Self::Told,
        }
    }

    pub(crate) fn after(self) -> AfterTouch {
        match self {
            Self::Told => AfterTouch::Nothing,
            Self::Saved => AfterTouch::Reread,
            Self::Checks => AfterTouch::Check,
        }
    }

    /// The notification about `files`, if one is due. Of files that are
    /// open the server has the text of the editor.
    pub(crate) fn message(self, files: FilesOnDisk, is_open: impl Fn(&str) -> bool) -> Option<(&'static str, Value)> {
        match self {
            Self::Checks => None,
            Self::Saved => files.all().next().map(|(file, _)| ("textDocument/didSave", json!({ "textDocument": { "uri": path_to_uri(file) } }))),
            Self::Told => {
                let changes: Vec<Value> =
                    files.all().filter(|(file, _)| !is_open(file)).map(|(file, kind)| json!({ "uri": path_to_uri(file), "type": kind })).collect();
                (!changes.is_empty()).then(|| ("workspace/didChangeWatchedFiles", json!({ "changes": changes })))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_server_is_told_in_its_own_way() {
        let (new, old, gone) = (["/w/new.go".to_string(), "/w/open.go".into()], ["/w/old.go".to_string()], ["/w/gone.go".to_string()]);
        let files = FilesOnDisk { created: &new, changed: &old, deleted: &gone };
        let is_open = |path: &str| path == "/w/open.go";
        let (method, params) = Watching::of(Some("gopls")).message(files, is_open).unwrap();
        assert_eq!(method, "workspace/didChangeWatchedFiles");
        let change = |path: &str, kind: u8| json!({ "uri": path_to_uri(path), "type": kind });
        assert_eq!(params["changes"], json!([change("/w/new.go", 1), change("/w/old.go", 2), change("/w/gone.go", 3)]));
        let (method, params) = Watching::of(Some("clangd")).message(files, is_open).unwrap();
        assert_eq!((method, &params["textDocument"]["uri"]), ("textDocument/didSave", &json!(path_to_uri("/w/new.go"))));
        assert_eq!(Watching::of(Some("rust-analyzer")).message(files, is_open), None, "it looks at the disk itself");
    }

    #[test]
    fn open_files_alone_are_no_news() {
        let changed = ["/w/a.py".to_string()];
        let files = FilesOnDisk { changed: &changed, ..FilesOnDisk::default() };
        assert_eq!(Watching::of(None).message(files, |_| true), None);
        assert!(Watching::of(None).message(files, |_| false).is_some());
        assert_eq!(Watching::Saved.message(FilesOnDisk::default(), |_| false), None);
    }
}
