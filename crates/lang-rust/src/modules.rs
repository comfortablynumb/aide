//! The `mod` lines that name the file of a module.

use std::ops::Range;

/// The name of the module in a file or folder; `None` for the root of a
/// crate, `mod.rs`, and names that are no identifiers.
pub fn module_name(path: &str, is_folder: bool) -> Option<&str> {
    let name = path.rsplit('/').next()?;
    let name = if is_folder { name } else { name.strip_suffix(".rs")? };
    let usable = name.starts_with(|first: char| first.is_alphabetic() || first == '_') && name.chars().all(|letter| letter.is_alphanumeric() || letter == '_');
    let root = !is_folder && ["mod", "lib", "main", "build"].contains(&name);
    (usable && !root).then_some(name)
}

/// The files that can declare the modules in `folder`.
pub fn declaring_files(folder: &str) -> [String; 4] {
    [format!("{folder}/mod.rs"), format!("{folder}/lib.rs"), format!("{folder}/main.rs"), format!("{folder}.rs")]
}

/// Where a line that is a `mod name;` has the name.
fn declared(line: &str) -> Option<Range<usize>> {
    let code = line.trim_start();
    let visible = match code.strip_prefix("pub") {
        Some(rest) => rest.trim_start().strip_prefix('(').map_or(rest, |rest| rest.split_once(')').map_or("", |(_, rest)| rest)),
        None => code,
    };
    let name = visible.trim_start().strip_prefix("mod")?.strip_prefix(char::is_whitespace)?.trim_start();
    let name = name[..name.find(';')?].trim_end();
    let start = name.as_ptr() as usize - line.as_ptr() as usize;
    Some(start..start + name.len())
}

/// The edits (in bytes) that make `mod old;` a `mod new;`.
pub fn rename_module(text: &str, old: &str, new: &str) -> Vec<(Range<usize>, String)> {
    let mut start = 0;
    let mut edits = Vec::new();

    for line in text.split_inclusive('\n') {
        let name = declared(line).filter(|name| line[name.clone()] == *old);
        edits.extend(name.map(|name| (start + name.start..start + name.end, new.to_string())));
        start += line.len();
    }

    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_declaration_of_the_module_changes() {
        let text = "//! mod shapes;\nmod other;\npub(crate) mod shapes;\n#[cfg(test)]\n  mod  shapes ;\nmod shapes_more;\nmod shapes {}\n";
        assert_eq!(rename_module(text, "shapes", "forms"), [(42..48, "forms".to_string()), (70..76, "forms".to_string())]);
    }

    #[test]
    fn a_module_is_named_by_its_file_or_folder() {
        assert_eq!(["/w/src/a_b.rs", "/w/src/mod.rs", "/w/src/x-y.rs", "/w/a.toml"].map(|path| module_name(path, false)), [Some("a_b"), None, None, None]);
        assert_eq!(module_name("/w/src/net", true), Some("net"));
        assert_eq!(declaring_files("/w/src")[3], "/w/src.rs");
    }
}
