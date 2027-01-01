//! Places in files that interpreters name in their errors and stacks,
//! each in its own way.

use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

/// A place in a file that a line of output names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// The characters of the line that name it.
    pub columns: Range<usize>,
    /// As it was written; may be relative, or only the name of the file.
    pub path: String,
    pub line: usize,
    pub column: usize,
}

/// The path is the first group, the line the second, the column the
/// third. The first that fits counts.
static FORMS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let forms = [
        // Python: `File "/w/app.py", line 3, in main`
        r#"File "([^"]+)", line (\d+)"#,
        // .NET: `in D:\w\Program.cs:line 5`
        r" in (.+):line (\d+)",
        // PHP: `in /w/app.php on line 5`
        r" in (.+\.\w+) on line (\d+)",
        // Perl: `at app.pl line 5.`
        r" at (\S+\.\w+) line (\d+)",
        // The Java world: `at app.Main.run(Main.java:5)`
        r"\(([\w$-]+\.(?:java|kt|kts|scala|groovy|clj)):(\d+)\)",
        // Node.js, Deno and Dart: `file:///w/app.js:3:5`
        r"file://([^\s()]+?):(\d+)(?::(\d+))?\b",
        // Node.js: `at main (/my files/app.js:3:5)` and `at /w/app.js:3:5`
        r"^\s+at .*\((.+?):(\d+):(\d+)\)$",
        r"^\s+at (?:async )?(.+?):(\d+):(\d+)$",
        // Ruby: `app.rb:3:in 'run'`
        r"^\s*(?:from )?(\S.*?):(\d+):in ['`]",
    ];
    forms.iter().map(|form| Regex::new(form).expect("a valid pattern")).collect()
});

/// How names start that stand in the place of a file: parts of Node.js
/// and Deno themselves, and code that was given as text.
const NO_FILES: [&str; 4] = ["node:", "ext:", "[", "<"];

/// `/C:/w/a%20b.js` of an address as a path: `C:/w/a b.js`.
fn path_of_address(path: &str) -> String {
    let drive = path.strip_prefix('/').filter(|rest| rest.as_bytes().get(1) == Some(&b':'));
    drive.unwrap_or(path).replace("%20", " ")
}

/// The place that `line` names in the way of some interpreter.
pub fn frame_in(line: &str) -> Option<Frame> {
    let line = line.trim_end();
    let found = FORMS.iter().find_map(|form| form.captures(line))?;
    let number = |group: usize| found.get(group).and_then(|digits| digits.as_str().parse().ok());
    let path = found.get(1).filter(|path| !NO_FILES.iter().any(|start| path.as_str().starts_with(start)))?;
    let last = found.iter().flatten().last()?;
    let column = |byte: usize| line[..byte].chars().count();
    let address = line[..path.start()].ends_with("file://");
    Some(Frame {
        columns: column(path.start())..column(last.end()),
        path: if address { path_of_address(path.as_str()) } else { path.as_str().to_string() },
        line: number(2)?,
        column: number(3).unwrap_or(1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(line: &str) -> Option<(String, usize, usize)> {
        frame_in(line).map(|frame| (frame.path, frame.line, frame.column))
    }

    fn at(path: &str, line: usize, column: usize) -> Option<(String, usize, usize)> {
        Some((path.to_string(), line, column))
    }

    #[test]
    fn each_interpreter_names_places_in_its_own_way() {
        assert_eq!(place("  File \"D:\\my files\\app.py\", line 3, in <module>"), at("D:\\my files\\app.py", 3, 1));
        assert_eq!(place("    at main (file:///D:/w/my%20app.mjs:3:5)"), at("D:/w/my app.mjs", 3, 5));
        assert_eq!(place("file:///w/app.js:3"), at("/w/app.js", 3, 1));
        assert_eq!(place("    at Object.<anonymous> (D:\\my files\\app.js:3:7)"), at("D:\\my files\\app.js", 3, 7));
        assert_eq!(place("    at async /w/app.js:12:9"), at("/w/app.js", 12, 9));
        assert_eq!(place("\tat com.app.Main.run(Main.java:5)"), at("Main.java", 5, 1));
        assert_eq!(place("   at Program.<Main>$(String[] args) in D:\\w\\Program.cs:line 5"), at("D:\\w\\Program.cs", 5, 1));
        assert_eq!(place("PHP Fatal error:  Uncaught Exception: no in /w/app.php on line 5"), at("/w/app.php", 5, 1));
        assert_eq!(place("Died at app.pl line 5."), at("app.pl", 5, 1));
        assert_eq!(place("app.rb:3:in 'Integer#/': divided by 0 (ZeroDivisionError)"), at("app.rb", 3, 1));
        assert_eq!(place("\tfrom app.rb:7:in `run'"), at("app.rb", 7, 1));
    }

    #[test]
    fn the_columns_cover_the_place() {
        let line = "  Datei: File \"/w/ä.py\", line 30, in run";
        let frame = frame_in(line).unwrap();
        let covered: String = line.chars().skip(frame.columns.start).take(frame.columns.len()).collect();
        assert_eq!(covered, "/w/ä.py\", line 30");
    }

    #[test]
    fn ordinary_output_names_no_place() {
        let lines = ["Listening on http://localhost:8080", "at the end of line 5", "12:30:01 started", "    at work (since 9:30)", "done in 5 s on line 3"];
        assert_eq!(lines.map(place), [None, None, None, None, None]);
    }

    #[test]
    fn the_parts_of_an_interpreter_are_no_files() {
        let lines = [
            "    at ModuleJob.run (node:internal/modules/esm/module_job:413:25)",
            "    at async node:internal/modules/run_main:101:5",
            "    at [eval]:1:7",
            "  File \"<frozen importlib._bootstrap>\", line 241, in load",
        ];
        assert_eq!(lines.map(place), [None, None, None, None]);
    }
}
