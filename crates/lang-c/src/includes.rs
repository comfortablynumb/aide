//! What the `#include` lines of a file have to say after a file or a
//! folder was moved.

use std::collections::HashSet;
use std::ops::Range;

/// A file or folder that went from one path to another.
#[derive(Debug, Clone)]
pub struct Moved {
    from: String,
    to: String,
    /// Where the files were that moved with it.
    files: HashSet<String>,
}

struct Include<'a> {
    name: &'a str,
    range: Range<usize>,
    /// `"name"`, which is looked for beside the file first.
    quoted: bool,
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// `name` as seen from `folder`; `None` when it leaves the root.
fn joined(folder: &str, name: &str) -> Option<String> {
    let mut parts: Vec<&str> = folder.split('/').collect();

    for part in name.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }

    Some(parts.join("/"))
}

/// How `path` is reached from `folder`: `../net/socket.h`.
fn relative(folder: &str, path: &str) -> String {
    let (from, to): (Vec<&str>, Vec<&str>) = (folder.split('/').collect(), path.split('/').collect());
    let shared = from.iter().zip(&to[..to.len() - 1]).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..", from.len() - shared);
    up.chain(to[shared..].iter().copied()).collect::<Vec<_>>().join("/")
}

fn include_in(line: &str, start: usize) -> Option<Include<'_>> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start().strip_prefix("include")?.trim_start();
    let quoted = rest.starts_with('"');
    let inside = rest.strip_prefix(['"', '<'])?;
    let name = &inside[..inside.find(if quoted { '"' } else { '>' })?];
    let at = start + (name.as_ptr() as usize - line.as_ptr() as usize);
    Some(Include { name, range: at..at + name.len(), quoted })
}

impl Moved {
    pub fn new(from: &str, to: &str, files: impl IntoIterator<Item = String>) -> Self {
        Self { from: from.to_string(), to: to.to_string(), files: files.into_iter().collect() }
    }

    /// Where a path is now, if it moved.
    pub fn now(&self, path: &str) -> Option<String> {
        let rest = path.strip_prefix(&self.from).filter(|rest| rest.is_empty() || rest.starts_with('/'))?;
        Some(format!("{}{rest}", self.to))
    }

    /// Whether a path is what moved, or inside of it.
    pub fn came_to(&self, path: &str) -> bool {
        self.before(path).is_some()
    }

    fn before(&self, path: &str) -> Option<String> {
        let rest = path.strip_prefix(&self.to).filter(|rest| rest.is_empty() || rest.starts_with('/'))?;
        Some(format!("{}{rest}", self.from))
    }

    /// The name an include has to have now; `None` when it is right. The
    /// includes were written for the file at `old`, which is at `new`.
    fn renamed(&self, include: &Include, (old, new): (&str, &str), exists: &dyn Fn(&str) -> bool) -> Option<String> {
        let beside = joined(folder_of(old), include.name).filter(|_| include.quoted);

        if let Some(target) = beside.filter(|target| self.files.contains(target) || exists(target)) {
            let target = self.now(&target).filter(|_| self.files.contains(&target)).unwrap_or(target);
            let right = joined(folder_of(new), include.name).as_ref() == Some(&target);
            return (!right).then(|| relative(folder_of(new), &target));
        }

        // Found through a folder the compiler was told about.
        let ending = format!("/{}", include.name);
        let mut fits = self.files.iter().filter(|file| file.ends_with(&ending));
        let (file, None) = (fits.next()?, fits.next()) else {
            return None;
        };
        let target = self.now(file)?;
        let base = &file[..file.len() - include.name.len()];
        let name = target.strip_prefix(base).map(str::to_string);
        name.or_else(|| include.quoted.then(|| relative(folder_of(new), &target)))
    }

    /// The edits (in bytes) of a file whose text is `text` and which is
    /// at `path` now. `exists` tells whether there is a file at a path.
    pub fn edits(&self, path: &str, text: &str, exists: &dyn Fn(&str) -> bool) -> Vec<(Range<usize>, String)> {
        let old = self.before(path).unwrap_or_else(|| path.to_string());
        let mut edits = Vec::new();
        let mut start = 0;

        for line in text.split_inclusive('\n') {
            let include = include_in(line, start).and_then(|include| Some((self.renamed(&include, (&old, path), exists)?, include.range)));
            edits.extend(include.filter(|(name, range)| text[range.clone()] != **name).map(|(name, range)| (range, name)));
            start += line.len();
        }

        edits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(moved: &Moved, path: &str, text: &str, there: &[&str]) -> Vec<String> {
        moved.edits(path, text, &|path| there.contains(&path)).into_iter().map(|(_, name)| name).collect()
    }

    #[test]
    fn files_that_include_a_renamed_one_follow_it() {
        let moved = Moved::new("/w/inc/a.h", "/w/inc/b.h", ["/w/inc/a.h".to_string()]);
        assert_eq!(moved.edits("/w/inc/x.c", "#include \"a.h\"\n", &|_| false), [(10..13, "b.h".to_string())]);
        assert_eq!(names(&moved, "/w/src/x.c", " # include \"../inc/a.h\" // a\n#include <a.h>\n#include \"aa.h\"\n", &[]), ["../inc/b.h", "b.h"]);
        assert!(names(&moved, "/w/src/x.c", "#include \"a.h\"\n", &["/w/src/a.h"]).is_empty(), "a file of that name is beside it");
    }

    #[test]
    fn a_folder_that_was_renamed_changes_the_path() {
        let moved = Moved::new("/w/include/net", "/w/include/web", ["/w/include/net/a.h".to_string(), "/w/include/net/b.h".to_string()]);
        assert_eq!(names(&moved, "/w/src/x.cpp", "#include <net/a.h>\n#include \"net/b.h\"\n", &[]), ["web/a.h", "web/b.h"]);
        assert!(names(&moved, "/w/include/web/b.h", "#include \"a.h\"\n", &[]).is_empty(), "they moved together");
    }

    #[test]
    fn a_file_that_moved_still_reaches_what_it_includes() {
        let moved = Moved::new("/w/src/a.c", "/w/src/net/a.c", ["/w/src/a.c".to_string()]);
        let text = "#include \"util.h\"\n#include \"net/tcp.h\"\n#include <stdio.h>\n#include \"gone.h\"\n";
        assert_eq!(names(&moved, "/w/src/net/a.c", text, &["/w/src/util.h", "/w/src/net/tcp.h"]), ["../util.h", "tcp.h"]);
    }
}
