//! File operations built on [`FileSystem`]: copying trees, names that do
//! not collide, and file masks for searches.

use crate::{extension_of, glob_match, FileKind, FileSystem, WorkspaceError};

/// Copies a file, or a folder with everything below it. Returns the
/// number of files written.
pub fn copy_tree(fs: &dyn FileSystem, from: &str, to: &str) -> Result<usize, WorkspaceError> {
    if fs.stat(from)?.kind == FileKind::File {
        fs.write(to, &fs.read(from)?)?;
        return Ok(1);
    }

    fs.create_dir_all(to)?;
    let mut copied = 0;

    for name in fs.read_dir(from)? {
        copied += copy_tree(fs, &format!("{from}/{name}"), &format!("{to}/{name}"))?;
    }

    Ok(copied)
}

/// A path in `dir` for `name` that does not exist yet: `name` itself, or
/// `stem copy.ext`, `stem copy 2.ext` and so on.
pub fn free_path(fs: &dyn FileSystem, dir: &str, name: &str) -> String {
    let extension = extension_of(name);
    let (stem, suffix) = match extension.is_empty() || name.len() == extension.len() + 1 {
        true => (name, String::new()),
        false => (&name[..name.len() - extension.len() - 1], format!(".{extension}")),
    };
    let candidates = std::iter::once(name.to_string())
        .chain(std::iter::once(format!("{stem} copy{suffix}")))
        .chain((2..).map(|number| format!("{stem} copy {number}{suffix}")));

    candidates.map(|candidate| format!("{dir}/{candidate}")).find(|path| !fs.exists(path)).unwrap_or_default()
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
