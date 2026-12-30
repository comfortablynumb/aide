//! File operations built on [`FileSystem`]: copying trees, names that do
//! not collide, and file masks for searches.

use crate::{glob_match, FileKind, FileSystem, WorkspaceError};

/// Copies a file, or a folder with everything below it. Returns the
/// number of files written.
pub fn copy_tree(fs: &dyn FileSystem, from: &str, to: &str) -> Result<usize, WorkspaceError> {
    // Listed before anything is written: a copy that lands inside the
    // folder must not find its own files.
    let mut entries = Vec::new();
    list_tree(fs, from, String::new(), &mut entries)?;
    let mut copied = 0;

    for (inner, kind) in entries {
        let target = format!("{to}{inner}");

        if kind == FileKind::Directory {
            fs.create_dir_all(&target)?;
        } else {
            fs.copy(&format!("{from}{inner}"), &target)?;
            copied += 1;
        }
    }

    Ok(copied)
}

/// Lists `root` followed by `inner`, and what is below, folders first.
fn list_tree(fs: &dyn FileSystem, root: &str, inner: String, entries: &mut Vec<(String, FileKind)>) -> Result<(), WorkspaceError> {
    let path = format!("{root}{inner}");
    let kind = fs.stat(&path)?.kind;
    let names = if kind == FileKind::Directory { fs.read_dir(&path)? } else { Vec::new() };
    let below = format!("{inner}/");
    entries.push((inner, kind));
    names.iter().try_for_each(|name| list_tree(fs, root, format!("{below}{name}"), entries))
}

/// A path in `dir` for `name` that does not exist yet: `name` itself, or
/// `stem copy.ext`, `stem copy 2.ext` and so on.
pub fn free_path(fs: &dyn FileSystem, dir: &str, name: &str) -> String {
    free_path_unless(dir, name, |path| fs.exists(path))
}

/// A file name without its extension, and the extension with its dot;
/// a name such as `.gitignore` has none.
pub fn split_extension(name: &str) -> (&str, &str) {
    name.split_at(name.rfind('.').filter(|at| *at > 0).unwrap_or(name.len()))
}

/// The same with `taken` telling which paths cannot be used.
pub fn free_path_unless(dir: &str, name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (stem, suffix) = split_extension(name);
    let candidates = std::iter::once(name.to_string())
        .chain(std::iter::once(format!("{stem} copy{suffix}")))
        .chain((2..).map(|number| format!("{stem} copy {number}{suffix}")));

    candidates.map(|candidate| format!("{dir}/{candidate}")).find(|path| !taken(path)).unwrap_or_default()
}

/// Which files a search looks at, written as a list such as
/// `*.rs, toml, !src/gen/*`: patterns separated by commas or spaces, a bare
/// word meaning that extension, and `!` excluding what follows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileMask {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl FileMask {
    pub fn parse(text: &str) -> Self {
        let mut mask = Self::default();

        for word in text.split([',', ';', ' ']).filter(|word| !word.is_empty()) {
            match word.strip_prefix('!') {
                Some(excluded) => mask.exclude.push(pattern_of(excluded)),
                None => mask.include.push(pattern_of(word)),
            }
        }

        mask
    }

    /// Whether a path relative to the project root is searched.
    pub fn matches(&self, relative: &str) -> bool {
        let hit = |pattern: &String| glob_match(pattern, relative) || glob_match(&format!("*/{pattern}"), relative);
        (self.include.is_empty() || self.include.iter().any(hit)) && !self.exclude.iter().any(hit)
    }
}

/// `rs` and `.rs` mean `*.rs`; anything with a wildcard, dot or slash is
/// taken as written.
fn pattern_of(word: &str) -> String {
    match word.strip_prefix('.') {
        Some(extension) if !extension.contains(['*', '/', '.']) => format!("*.{extension}"),
        _ if word.contains(['*', '/', '.']) => word.to_string(),
        _ => format!("*.{word}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryFs;

    #[test]
    fn copies_files_and_whole_folders() {
        let fs = MemoryFs::new().with_file("/w/a.txt", "one").with_file("/w/src/b.rs", "two").with_file("/w/src/deep/c.rs", "three");
        assert_eq!(copy_tree(&fs, "/w/a.txt", "/w/a copy.txt").unwrap(), 1);
        assert_eq!(fs.read_to_string("/w/a copy.txt").unwrap(), "one");
        assert_eq!(copy_tree(&fs, "/w/src", "/w/lib").unwrap(), 2);
        assert_eq!(fs.read_to_string("/w/lib/deep/c.rs").unwrap(), "three");
        assert!(copy_tree(&fs, "/w/missing", "/w/x").is_err());
    }

    #[test]
    fn free_paths_do_not_collide() {
        let fs = MemoryFs::new().with_file("/w/a.txt", "").with_file("/w/a copy.txt", "").with_file("/w/Makefile", "");
        assert_eq!(free_path(&fs, "/w", "new.txt"), "/w/new.txt");
        assert_eq!(free_path(&fs, "/w", "a.txt"), "/w/a copy 2.txt");
        assert_eq!(free_path(&fs, "/w", "Makefile"), "/w/Makefile copy");
    }

    #[test]
    fn a_copy_that_lands_inside_the_folder_does_not_copy_itself() {
        let fs = MemoryFs::new().with_file("/w/a.txt", "a").with_file("/w/sub/b.txt", "b");
        assert_eq!(copy_tree(&fs, "/w", "/w/sub/w").unwrap(), 2);
        assert_eq!(fs.read_to_string("/w/sub/w/sub/b.txt").unwrap(), "b");
        assert!(!fs.exists("/w/sub/w/sub/w"));
    }

    #[test]
    fn masks_filter_by_extension_folder_and_exclusion() {
        let mask = FileMask::parse("rs, *.toml !src/gen/*");
        assert!(mask.matches("src/main.rs") && mask.matches("Cargo.toml") && mask.matches("crates/app/Cargo.toml"));
        assert!(!mask.matches("README.md") && !mask.matches("src/gen/out.rs"));
        assert!(FileMask::parse("").matches("anything.bin"));
        assert!(FileMask::parse(".go").matches("cmd/main.go"));
        assert!(FileMask::parse("Makefile.am").matches("sub/Makefile.am"));
        assert!(FileMask::parse("!*.md").matches("a.rs") && !FileMask::parse("!*.md").matches("docs/a.md"));
    }
}
