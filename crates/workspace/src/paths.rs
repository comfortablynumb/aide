//! Path helpers. Paths are handled as `/`-separated strings so that the same
//! code and tests work on every platform.

/// Converts `\` to `/`, resolves `.` and `..` segments and drops a trailing
/// separator.
pub fn normalize_path(path: &str) -> String {
    let mut normalized = collapse_dots(&path.replace('\\', "/"));

    while normalized.len() > 1 && normalized.ends_with('/') && !normalized.ends_with(":/") {
        normalized.pop();
    }

    upper_drive(normalized)
}

/// Resolves `.` and `..` segments without touching the file system; `..`
/// never climbs above the root.
fn collapse_dots(path: &str) -> String {
    if !path.split('/').any(|segment| segment == "." || segment == "..") {
        return path.to_string();
    }

    let mut kept: Vec<&str> = Vec::new();

    for (index, segment) in path.split('/').enumerate() {
        let at_root = kept.last().is_some_and(|last| last.is_empty() || last.ends_with(':'));
        let can_pop = kept.last().is_some_and(|last| *last != ".." && *last != ".") && !at_root;

        match segment {
            "." if index > 0 => {}
            ".." if can_pop => {
                kept.pop();
            }
            ".." if at_root => {}
            _ => kept.push(segment),
        }
    }

    match kept.as_slice() {
        [root] if root.is_empty() || root.ends_with(':') => format!("{root}/"),
        _ => kept.join("/"),
    }
}

/// Upper-cases a Windows drive letter so paths from every tool compare equal.
fn upper_drive(mut path: String) -> String {
    let bytes = path.as_bytes();

    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_lowercase() {
        path[..1].make_ascii_uppercase();
    }

    path
}

/// Matches `text` against a pattern in which `*` stands for any run of
/// characters, `/` included.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);

    if parts.len() == 1 {
        return text == first;
    }

    if text.len() < first.len() + last.len() || !text.starts_with(first) || !text.ends_with(last) {
        return false;
    }

    let mut rest = &text[first.len()..text.len() - last.len()];

    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(index) => rest = &rest[index + part.len()..],
            None => return false,
        }
    }

    true
}

/// Final component of a path.
pub fn file_name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Lower-cased extension without the dot, or `""`.
pub fn extension_of(path: &str) -> String {
    let name = file_name_of(path);

    match name.rfind('.') {
        Some(index) if index > 0 => name[index + 1..].to_lowercase(),
        _ => String::new(),
    }
}

/// Whether `path` is a Markdown file.
pub fn is_markdown(path: &str) -> bool {
    matches!(extension_of(path).as_str(), "md" | "markdown" | "mdown")
}

/// `path` relative to `root`, or `path` itself when it is outside `root`.
pub fn relative_to<'a>(path: &'a str, root: &str) -> &'a str {
    match path.strip_prefix(root) {
        Some(rest) if rest.starts_with('/') => &rest[1..],
        Some("") => "",
        _ => path,
    }
}

/// Whether `path` is `folder` or something in it. On Windows it does not
/// matter how the letters are written.
pub fn is_inside(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    let starts = path.get(..folder.len()).is_some_and(|start| if cfg!(windows) { start.eq_ignore_ascii_case(folder) } else { start == folder });
    starts && matches!(path.as_bytes().get(folder.len()), None | Some(b'/'))
}

/// Parent directory of a path, or `None` at the top.
pub fn parent_of(path: &str) -> Option<&str> {
    let index = path.rfind('/')?;

    if index == 0 {
        return None;
    }

    Some(&path[..index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_patterns() {
        let matches = |text: &str, pattern: &str| glob_match(pattern, text);
        assert!(matches("src/main.rs", "src/*.rs"));
        assert!(matches("src/a/b.rs", "*.rs"));
        assert!(matches("Cargo.toml", "Cargo.toml"));
        assert!(!matches("src/main.go", "src/*.rs"));
        assert!(matches("a_test_b.go", "a*test*.go"));
        assert!(!matches("ab", "ab*ab"));
    }

    #[test]
    fn resolves_dot_segments() {
        assert_eq!(normalize_path("/w/../x/./secret.txt"), "/x/secret.txt");
        assert_eq!(normalize_path("c:\\w\\a\\..\\..\\..\\b"), "C:/b");
        assert_eq!(normalize_path("/.."), "/");
        assert_eq!(normalize_path("../a/./b/.."), "../a");
        assert_eq!(normalize_path("./a"), "./a");
    }

    #[test]
    fn normalizes_separators() {
        assert_eq!(normalize_path("C:\\a\\b\\"), "C:/a/b");
        assert_eq!(normalize_path("/"), "/");
    }

    #[test]
    fn extracts_name_extension_and_relative() {
        assert_eq!(file_name_of("a/b/main.RS"), "main.RS");
        assert_eq!(extension_of("a/b/main.RS"), "rs");
        assert_eq!(extension_of("a/.gitignore"), "");
        assert_eq!(relative_to("/w/src/a.rs", "/w"), "src/a.rs");
        assert_eq!(relative_to("/other/a.rs", "/w"), "/other/a.rs");
        assert_eq!(parent_of("/w/src/a.rs"), Some("/w/src"));
        let inside = [("/w/a", "/w"), ("/w", "/w"), ("/w", "/w/"), ("/w/a", "/")];
        assert!(inside.iter().all(|(path, folder)| is_inside(path, folder)));
        assert!(!is_inside("/wide", "/w") && !is_inside("/w", "/w/a"));
        assert_eq!(is_inside("d:/Work/x", "D:/work"), cfg!(windows));
    }
}
