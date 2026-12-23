//! Lines for a `.gitignore`.

/// The line that ignores exactly `path`, which is given from the folder of
/// the `.gitignore` and ends in a slash for a folder.
pub fn ignore_line(path: &str) -> String {
    let mut line = String::from("/");

    for character in path.chars() {
        if matches!(character, '\\' | '*' | '?' | '[') {
            line.push('\\');
        }

        line.push(character);
    }

    // Git drops spaces at the end of a line unless they are escaped.
    let kept = line.trim_end_matches(' ').len();
    let spaces = line.len() - kept;
    line.truncate(kept);
    line + &"\\ ".repeat(spaces)
}

/// What to put at the end of a `.gitignore` holding `text` so that it has
/// `line`; `None` when it has it already.
pub fn ignore_addition(text: &str, line: &str) -> Option<String> {
    if text.lines().any(|known| known == line) {
        return None;
    }

    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let before = if text.is_empty() || text.ends_with('\n') { "" } else { newline };
    Some(format!("{before}{line}{newline}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_name_one_path_and_nothing_else() {
        assert_eq!(ignore_line("target/"), "/target/");
        assert_eq!(ignore_line("notes/what? [1]*.txt"), "/notes/what\\? \\[1]\\*.txt");
        assert_eq!(ignore_line("odd  "), "/odd\\ \\ ");
        assert_eq!(ignore_line("#a/!b"), "/#a/!b");
    }

    #[test]
    fn a_line_is_added_once_and_on_a_line_of_its_own() {
        assert_eq!(ignore_addition("", "/a"), Some("/a\n".into()));
        assert_eq!(ignore_addition("x\n", "/a"), Some("/a\n".into()));
        assert_eq!(ignore_addition("x", "/a"), Some("\n/a\n".into()));
        assert_eq!(ignore_addition("x\r\ny", "/a"), Some("\r\n/a\r\n".into()));
        assert_eq!(ignore_addition("x\r\n/a\r\n", "/a"), None);
    }
}
