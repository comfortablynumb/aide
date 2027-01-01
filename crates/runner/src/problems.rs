use crate::sanitizer::{own_frame, report_title};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

/// A located message from a compiler, linter or language server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub severity: Severity,
    pub message: String,
    /// Path as printed by the tool; may be relative to its working directory.
    pub path: String,
    /// 1-based line.
    pub line: usize,
    /// 1-based column; 1 when the tool printed none.
    pub column: usize,
    /// Tool that reported it, e.g. `rustc` or `clangd`.
    pub source: String,
}

/// Recognises compiler messages in build output, line by line. Understands
/// rustc, clang/gcc, MSVC and Go formats.
#[derive(Debug, Default, Clone)]
pub struct ProblemParser {
    /// A rustc header waiting for its `-->` location line.
    pending: Option<(Severity, String)>,
    /// What a sanitizer reports, waiting for a line of the project.
    report: Option<String>,
}

const CLANG_MARKERS: &[(&str, Severity)] = &[(": fatal error: ", Severity::Error), (": error: ", Severity::Error), (": warning: ", Severity::Warning)];
/// What a running program says: checks of the compiler and of tests.
const CHECK_MARKERS: [(&str, &str); 4] =
    [(": runtime error: ", ""), (": Failure", "the test failed here"), (": FAILED:", "the test failed here"), (": ERROR: ", "")];
const MSVC_MARKERS: &[(&str, Severity)] =
    &[("): fatal error ", Severity::Error), ("): error ", Severity::Error), ("): error: ", Severity::Error), ("): warning ", Severity::Warning)];

impl ProblemParser {
    pub fn feed(&mut self, line: &str) -> Option<Problem> {
        let trimmed = line.trim_start();

        if let Some(location) = trimmed.strip_prefix("--> ") {
            let (severity, message) = self.pending.take()?;
            let (path, line, column) = split_location(location.trim())?;
            return Some(Problem { severity, message, path, line, column, source: "rustc".into() });
        }

        if let Some(header) = rustc_header(line) {
            self.pending = Some(header);
            return None;
        }

        if let Some(title) = report_title(line) {
            self.report = Some(title);
            return None;
        }

        if let Some((path, line, column)) = self.report.as_ref().and_then(|_| own_frame(line)) {
            let message = self.report.take()?;
            return Some(Problem { severity: Severity::Error, message, path, line, column, source: "sanitizer".into() });
        }

        check_problem(line).or_else(|| clang_problem(line)).or_else(|| msvc_problem(line)).or_else(|| go_problem(trimmed))
    }
}

/// `error[E0308]: message`, `error: message` or `warning: message`.
fn rustc_header(line: &str) -> Option<(Severity, String)> {
    let (severity, rest) = match (line.strip_prefix("error"), line.strip_prefix("warning")) {
        (Some(rest), _) => (Severity::Error, rest),
        (_, Some(rest)) => (Severity::Warning, rest),
        _ => return None,
    };
    let rest = match rest.strip_prefix('[') {
        Some(coded) => coded.split_once(']')?.1,
        None => rest,
    };
    Some((severity, rest.strip_prefix(": ")?.to_string()))
}

/// Splits `path:line:column` or `path:line`, tolerating `C:` drive prefixes.
pub(crate) fn split_location(text: &str) -> Option<(String, usize, usize)> {
    let (head, last) = text.rsplit_once(':')?;
    let last: usize = last.trim().parse().ok()?;

    match head.rsplit_once(':').and_then(|(path, line)| Some((path, line.parse::<usize>().ok()?))) {
        Some((path, line)) if !path.is_empty() => Some((path.to_string(), line, last)),
        _ if !head.is_empty() => Some((head.to_string(), last, 1)),
        _ => None,
    }
}

fn clang_problem(line: &str) -> Option<Problem> {
    let (marker, severity) = CLANG_MARKERS.iter().find(|(marker, _)| line.contains(marker))?;
    let (location, message) = line.split_once(marker)?;
    let (path, line, column) = split_location(location)?;
    Some(Problem { severity: *severity, message: message.to_string(), path, line, column, source: "cc".into() })
}

/// `path:line: runtime error: message` and the failures of test programs,
/// which write `path(line)` on Windows.
fn check_problem(line: &str) -> Option<Problem> {
    let (marker, fixed) = CHECK_MARKERS.iter().find(|(marker, _)| line.contains(marker))?;
    let (place, message) = line.split_once(marker)?;
    let place = place.strip_suffix(')').and_then(|place| place.rsplit_once('(')).map_or(place.to_string(), |(path, line)| format!("{path}:{line}"));
    let (path, line, column) = split_location(&place)?;
    let message = if message.trim().is_empty() || !fixed.is_empty() { fixed } else { message.trim() };
    Some(Problem { severity: Severity::Error, message: message.to_string(), path, line, column, source: "test".into() })
}

/// `path(line,column): error C2065: message`.
fn msvc_problem(line: &str) -> Option<Problem> {
    let (marker, severity) = MSVC_MARKERS.iter().find(|(marker, _)| line.contains(marker))?;
    let (location, message) = line.split_once(marker)?;
    let (path, position) = location.rsplit_once('(')?;
    let mut numbers = position.split(',').map(|number| number.trim().parse::<usize>());
    let line = numbers.next()?.ok()?;
    let column = numbers.next().and_then(Result::ok).unwrap_or(1);
    let message = message.split_once(": ").map_or(message, |(_, text)| text);
    Some(Problem { severity: *severity, message: message.to_string(), path: path.trim().to_string(), line, column, source: "msvc".into() })
}

/// `./main.go:5:2: message` as printed by `go build` and `go vet`.
fn go_problem(line: &str) -> Option<Problem> {
    let end = line.find(".go:")? + 3;
    let (path, rest) = line.split_at(end);
    let mut parts = rest[1..].splitn(3, ':');
    let line_number: usize = parts.next()?.parse().ok()?;
    let second = parts.next()?;
    let (column, message) = match second.trim().parse::<usize>() {
        Ok(column) => (column, parts.next()?.trim().to_string()),
        Err(_) => (1, format!("{second}{}", parts.next().map(|rest| format!(":{rest}")).unwrap_or_default()).trim().to_string()),
    };
    Some(Problem { severity: Severity::Error, message, path: path.to_string(), line: line_number, column, source: "go".into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(output: &str) -> Vec<Problem> {
        let mut parser = ProblemParser::default();
        output.lines().filter_map(|line| parser.feed(line)).collect()
    }

    #[test]
    fn a_report_points_at_the_first_line_of_the_project() {
        let output = "==8==ERROR: AddressSanitizer: heap-use-after-free on address 0x1 at pc 0x2\nREAD of size 4\n    #0 0x1 in memcpy D:\\a\\src\\vctools\\asan\\x.cpp:4\n    #1 0x2 in load C:\\w\\a.cpp:8\n    #2 0x3 in main C:\\w\\a.cpp:20\n";
        let problems = parse(output);
        assert_eq!(problems.len(), 1);
        assert_eq!((problems[0].message.as_str(), problems[0].path.as_str(), problems[0].line), ("heap-use-after-free", "C:\\w\\a.cpp", 8));
    }

    #[test]
    fn failures_of_tests_and_checks_have_a_place() {
        let shown = |line: &str| parse(line).pop().map(|problem| (problem.path, problem.line, problem.message)).unwrap();
        let failed = "the test failed here".to_string();
        assert_eq!(shown("/w/a.c:5:3: runtime error: signed integer overflow"), ("/w/a.c".into(), 5, "signed integer overflow".into()));
        assert_eq!(shown("/w/t.cc:12: Failure"), ("/w/t.cc".into(), 12, failed.clone()));
        assert_eq!(shown("C:\\w\\t.cc(12): error: Expected equality of these values:").1, 12);
        assert_eq!(shown("C:\\w\\t.cpp(12): FAILED:"), ("C:\\w\\t.cpp".into(), 12, failed));
        assert_eq!(shown("t.cpp:7: ERROR: CHECK( a == b ) is NOT correct!").2, "CHECK( a == b ) is NOT correct!");
    }

    #[test]
    fn parses_rustc_messages() {
        let output = "error[E0308]: mismatched types\n  --> src\\main.rs:3:9\n   |\nwarning: unused variable: `x`\n --> src/lib.rs:10:5\nerror: could not compile `app` due to 1 previous error";
        let problems = parse(output);
        assert_eq!(problems.len(), 2);
        assert_eq!((problems[0].path.as_str(), problems[0].line, problems[0].column), ("src\\main.rs", 3, 9));
        assert_eq!((problems[0].severity, problems[0].message.as_str()), (Severity::Error, "mismatched types"));
        assert_eq!((problems[1].severity, problems[1].line), (Severity::Warning, 10));
    }

    #[test]
    fn parses_clang_and_msvc_messages() {
        let problems = parse("C:\\w\\main.c:4:5: error: use of undeclared identifier 'y'\nutil.c:9:1: warning: unused\nmain.c(7,3): error C2065: 'z': undeclared identifier\nIn file included from x.h:1:");
        assert_eq!(problems.len(), 3);
        assert_eq!((problems[0].path.as_str(), problems[0].line, problems[0].column), ("C:\\w\\main.c", 4, 5));
        assert_eq!(problems[1].severity, Severity::Warning);
        assert_eq!((problems[2].path.as_str(), problems[2].line, problems[2].column), ("main.c", 7, 3));
        assert_eq!(problems[2].message, "'z': undeclared identifier");
    }

    #[test]
    fn parses_go_messages() {
        let problems = parse("# example.com/app\n./main.go:5:2: undefined: fmt.Printl\nvet: ./x.go:3: bad thing: here");
        assert_eq!((problems[0].path.as_str(), problems[0].line, problems[0].column), ("./main.go", 5, 2));
        assert_eq!(problems[0].message, "undefined: fmt.Printl");
        assert_eq!((problems[1].line, problems[1].column, problems[1].message.as_str()), (3, 1, "bad thing: here"));
    }

    #[test]
    fn ignores_ordinary_output() {
        assert!(parse("   Compiling app v0.1.0\nHello, world!\nwarning: `app` (bin) generated 1 warning\ntime: 12:30:01").is_empty());
    }
}
