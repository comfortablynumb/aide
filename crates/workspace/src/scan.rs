use crate::paths::normalize_path;
use ignore::{DirEntry, WalkBuilder, WalkState};
use std::sync::Mutex;

/// File names that mark the root of a buildable project.
pub const PROJECT_MARKERS: &[&str] = &[
    "Cargo.toml",
    "go.mod",
    "go.work",
    "CMakeLists.txt",
    "meson.build",
    "Makefile",
    "compile_commands.json",
    "pyproject.toml",
    "setup.py",
    "manage.py",
    "requirements.txt",
    "pytest.ini",
    "package.json",
    "deno.json",
    "composer.json",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "build.sbt",
    "project.clj",
    "build.zig",
    "Package.swift",
    "pubspec.yaml",
    "mix.exs",
    "rebar.config",
    "gleam.toml",
    "stack.yaml",
    "dune-project",
    "shard.yml",
    "dub.json",
    "dub.sdl",
    "Rakefile",
];

/// Extensions of project files with names of their own.
const MARKER_EXTENSIONS: &[&str] = &["sln", "slnx", "csproj", "fsproj", "vbproj", "cabal", "nimble"];

/// Whether the file at `path` is one that tells what a project is.
pub fn is_project_marker(path: &str) -> bool {
    let name = crate::file_name_of(path);
    PROJECT_MARKERS.contains(&name) || name.rsplit_once('.').is_some_and(|(_, extension)| MARKER_EXTENSIONS.contains(&extension))
}

/// One entry found by a workspace scan. Content is never read here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanEntry {
    /// Absolute, `/`-separated path.
    pub path: String,
    pub is_dir: bool,
}

/// Lists the files of a workspace root.
pub trait WorkspaceScanner: Send + Sync {
    fn scan(&self, root: &str) -> Vec<ScanEntry>;
    /// Lists one folder of a workspace, without what is below its folders;
    /// `None` when it cannot be read.
    fn list(&self, folder: &str) -> Option<Vec<ScanEntry>>;
}

/// Gitignore-aware scanner built on the `ignore` crate (as ripgrep uses).
#[derive(Debug, Default, Clone, Copy)]
pub struct IgnoreScanner;

/// Threads that walk the folders: reading directories is mostly waiting
/// for the system, so a few threads cut the scan of a large project to a
/// fraction, and more than these gain little.
const WALKERS: usize = 6;

/// A walk that skips what the ignore rules of the folder and of those
/// above it leave out.
fn walk(folder: &str) -> WalkBuilder {
    let mut builder = WalkBuilder::new(folder);
    builder.hidden(false).git_ignore(true).git_exclude(true).require_git(false).parents(true).filter_entry(|entry| entry.file_name() != ".git");
    builder
}

fn entry_of(entry: &DirEntry) -> ScanEntry {
    let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
    ScanEntry { path: normalize_path(&entry.path().to_string_lossy()), is_dir }
}

impl WorkspaceScanner for IgnoreScanner {
    fn list(&self, folder: &str) -> Option<Vec<ScanEntry>> {
        let found: Result<Vec<DirEntry>, ignore::Error> = walk(folder).max_depth(Some(1)).build().collect();
        Some(found.ok()?.iter().filter(|entry| entry.depth() > 0).map(entry_of).collect())
    }

    fn scan(&self, root: &str) -> Vec<ScanEntry> {
        let walker = walk(root).threads(WALKERS).build_parallel();
        let found = Mutex::new(Vec::new());
        walker.run(|| {
            let mut batch = Batch { entries: Vec::new(), found: &found };
            Box::new(move |entry| {
                batch.take(entry);
                WalkState::Continue
            })
        });
        let mut entries = found.into_inner().unwrap_or_default();
        // The threads report in any order; the index wants one order.
        entries.sort_unstable_by(|a: &ScanEntry, b: &ScanEntry| a.path.cmp(&b.path));
        entries
    }
}

/// What one walking thread found; handed over when the thread is done.
struct Batch<'a> {
    entries: Vec<ScanEntry>,
    found: &'a Mutex<Vec<ScanEntry>>,
}

impl Batch<'_> {
    fn take(&mut self, entry: Result<DirEntry, ignore::Error>) {
        let Some(entry) = entry.ok().filter(|entry| entry.depth() > 0) else {
            return;
        };
        self.entries.push(entry_of(&entry));
    }
}

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        if let Ok(mut found) = self.found.lock() {
            found.append(&mut self.entries);
        }
    }
}
