//! Where the function of a test is. Tools name their tests, but rarely
//! say where these are: the name tells what to look for, and what the
//! test belongs to tells which of several places is the right one.

use crate::test_report::{Place, TestResult, TestTool};
use aide_workspace::{file_name_of, normalize_path, parent_of};
use std::cmp::Reverse;
use std::ops::Range;

/// What to look for among the files of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestSearch {
    /// Regular expressions for the line the test begins with, the one to
    /// prefer first.
    pub patterns: Vec<String>,
    /// Endings of the names of the files it may be in.
    pub endings: &'static [&'static str],
    /// The file it is in, or the end of its path, when the name tells.
    pub file: Option<String>,
    /// Folders, files and modules on the way to it.
    pub near: Vec<String>,
}

const SCRIPTS: &[&str] = &[".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts", ".php", ".swift", ".bats", ".t", ".dart"];
const CPP: &[&str] = &[".cpp", ".cc", ".cxx", ".c", ".h", ".hpp", ".hh", "CMakeLists.txt"];
const JVM: &[&str] = &[".java", ".kt", ".groovy", ".scala"];

/// A word with what has a meaning in a regular expression taken back.
fn plain(text: &str) -> String {
    regex::escape(text)
}

/// Parts of paths that say nothing about what is in the file.
const NEUTRAL: [&str; 16] = ["src", "lib", "main", "mod", "index", "crates", "packages", "app", "rs", "go", "py", "js", "ts", "java", "kt", "cs"];

/// The parts of a path, a module or the name of a class.
fn words(text: &str) -> Vec<String> {
    let parts = text.split(['/', '\\', ':', '.', ' ', '(', ')']).filter(|part| !part.is_empty() && !matches!(*part, "tests" | "test" | ">"));
    parts.map(|part| part.replace('-', "_")).collect()
}

fn patterns(tool: TestTool, test: &TestResult) -> Vec<String> {
    let (own, rest) = test.title();
    let name = plain(test.function());

    match tool {
        // A test that a macro makes of a function has the name of the
        // function one level up.
        TestTool::Cargo => [own, rest.rsplit("::").next().unwrap_or_default()]
            .iter()
            .filter(|name| !name.is_empty())
            .map(|name| format!(r"\bfn\s+{}\b", plain(name)))
            .collect(),
        TestTool::Go => vec![format!(r"^func\s+{name}\s*\(")],
        TestTool::Cpp => cpp_patterns(test),
        TestTool::Pytest | TestTool::Unittest => vec![format!(r"^\s*(?:async\s+)?def\s+{name}\b")],
        TestTool::Titles => {
            vec![format!(r#"["'`]{name}["'`]"#), format!(r"(?i)func(?:tion)?\s+(?:test_?)?{}\b", plain(own.trim_end_matches("()")).replace(' ', "_?"))]
        }
        TestTool::Dotnet | TestTool::Jvm => vec![format!(r"(?:\b{name}|`{name}`)\s*(?:<[^>]*>)?\s*\(")],
        TestTool::Ruby => vec![format!(r"\bdef\s+{name}\b")],
        TestTool::Php => vec![format!(r"\bfunction\s+{name}\b")],
        TestTool::Elixir => vec![format!(r#"^\s*(?:test|property)\s+"{}""#, plain(own.split_once(' ').map_or(own, |(_, title)| title)))],
        TestTool::Swift => vec![format!(r"\bfunc\s+{name}\b")],
        TestTool::Zig => vec![format!(r#"\btest\s+"?{}\b"#, plain(test.name.split_once(".test.").map_or(own, |(_, title)| title)))],
        TestTool::File => vec![format!(r"\bclass\s+{}\b", plain(test.name.rsplit('.').next().unwrap_or(&test.name)))],
    }
}

/// `TEST(Suite, name)`, `TEST_CASE("name")` and `add_test(NAME name ...)`.
/// Tests with values have them around their names: `All/Suite.name/2`.
fn cpp_patterns(test: &TestResult) -> Vec<String> {
    let bare = test.name.split('/').find(|part| part.contains('.')).unwrap_or(&test.name);
    let name = plain(&test.name);
    let google = bare.split_once('.').map(|(suite, name)| format!(r"TEST\w*\s*\(\s*{}\s*,\s*{}\b", plain(suite), plain(name)));
    let others = [format!(r#"(?:TEST_CASE|SCENARIO)\w*\s*\(.*"{name}""#), format!(r#"\badd_test\s*\(\s*(?:NAME\s+)?"?{name}\b"#)];
    google.into_iter().chain(others).collect()
}

impl TestResult {
    /// What to look for to find the function of this test.
    pub fn search(&self) -> TestSearch {
        let (_, rest) = self.title();
        let endings: &'static [&'static str] = match self.tool {
            TestTool::Cargo => &[".rs"],
            TestTool::Go => &["_test.go"],
            TestTool::Cpp => CPP,
            TestTool::Pytest | TestTool::Unittest => &[".py"],
            TestTool::Titles => SCRIPTS,
            TestTool::Dotnet => &[".cs", ".fs", ".vb"],
            TestTool::Jvm | TestTool::File => JVM,
            TestTool::Ruby => &[".rb"],
            TestTool::Php => &[".php"],
            TestTool::Elixir => &[".exs"],
            TestTool::Swift => &[".swift"],
            TestTool::Zig => &[".zig"],
        };
        let file = match self.tool {
            TestTool::Pytest => Some(self.group.to_string()),
            TestTool::Unittest if !self.group.is_empty() => Some(format!("{}.py", self.group.replace('.', "/"))),
            TestTool::Titles if self.group.contains('.') => Some(normalize_path(&self.group)),
            TestTool::File if self.name.contains('/') => Some(normalize_path(&self.name)),
            _ => None,
        };
        TestSearch { patterns: patterns(self.tool, self), endings, file, near: words(rest).into_iter().chain(words(&self.group)).collect() }
    }

    /// The place that the name itself tells, as those of the examples in
    /// Rust's documentation do: `src/lib.rs - add (line 3)`.
    pub fn own_place(&self) -> Option<Place> {
        if let Some(place) = &self.place {
            return Some((**place).clone());
        }

        let (path, rest) = self.name.split_once(" - ").filter(|(path, _)| self.tool == TestTool::Cargo && path.ends_with(".rs"))?;
        let line = rest.rsplit_once("(line ")?.1.trim_end_matches(')').parse().ok()?;
        Some((normalize_path(path), line))
    }

    /// The folder of the package the test belongs to. `manifests` are the
    /// `Cargo.toml` and `go.mod` files of the project: path and text.
    pub fn package_folder(&self, manifests: &[(String, String)]) -> Option<String> {
        let of = |name: &'static str| manifests.iter().filter(move |(path, _)| file_name_of(path) == name);
        let dir = |path: &str| parent_of(path).unwrap_or_default().to_string();

        match self.tool {
            TestTool::Cargo => {
                let wanted = self.group.split([' ', ':']).next().filter(|name| !name.is_empty())?.replace('-', "_");
                let names = |text: &str| {
                    text.lines()
                        .filter_map(|line| Some(line.trim().strip_prefix("name")?.trim().strip_prefix('=')?.trim().trim_matches(['"', '\'']).replace('-', "_")))
                        .any(|name| name == wanted)
                };
                of("Cargo.toml").find(|(_, text)| names(text)).map(|(path, _)| dir(path))
            }
            TestTool::Go => {
                let package = if self.group.is_empty() { self.name.as_str() } else { &self.group };
                let inside = |text: &str| {
                    let module = text.lines().find_map(|line| line.trim().strip_prefix("module "))?.trim().to_string();
                    package.strip_prefix(&module).filter(|rest| rest.is_empty() || rest.starts_with('/')).map(str::to_string)
                };
                of("go.mod").filter_map(|(path, text)| Some(format!("{}{}", dir(path), inside(text)?))).max_by_key(String::len)
            }
            _ => None,
        }
    }

    /// Whether `line` begins what the tool tells about a test that failed.
    fn begins_details(&self, line: &str) -> bool {
        match self.tool {
            TestTool::Cargo => line.starts_with("---- ") && line.ends_with(" stdout ----"),
            TestTool::Cpp => line.starts_with("[ RUN      ] "),
            TestTool::Pytest => line.starts_with("___"),
            TestTool::Unittest => line.starts_with("FAIL: ") || line.starts_with("ERROR: "),
            TestTool::Titles => {
                line.trim_start().starts_with(['\u{25cf}', '\u{2716}', '\u{2717}', '\u{2718}', '\u{d7}']) || line.trim_start().starts_with("FAIL ")
            }
            _ => false,
        }
    }

    /// The lines of a test run that are about this test: how it failed, or
    /// else the line that says how it ended.
    pub fn details<'a>(&self, lines: impl Iterator<Item = &'a str> + Clone) -> Option<Range<usize>> {
        if self.tool == TestTool::Go {
            return last_turn(&self.name, lines);
        }

        let (own, _) = self.title();
        // pytest writes `TestX.test_y`.
        let name = match self.tool {
            TestTool::Pytest => self.name.replace("::", "."),
            TestTool::Titles | TestTool::Unittest => own.to_string(),
            _ => self.name.clone(),
        };
        let is_word = |line: &str| {
            line.match_indices(name.as_str()).any(|(at, _)| {
                let joins = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
                !joins(line[..at].chars().next_back()) && !joins(line[at + name.len()..].chars().next())
            })
        };
        // What failed is told once more at the end, and there with the
        // reason.
        let begin = lines.clone().enumerate().filter(|(_, line)| self.begins_details(line) && is_word(line)).map(|(at, _)| at);
        let begin = if self.tool == TestTool::Titles { begin.last() } else { begin.min() };

        if let Some(begin) = begin {
            let end = lines
                .enumerate()
                .skip(begin + 1)
                .find(|(_, line)| self.begins_details(line) || line.starts_with("--- ") || *line == "failures:")
                .map(|(at, _)| at);
            return Some(begin..end.unwrap_or(usize::MAX));
        }

        lines.enumerate().find(|(_, line)| !line.starts_with("> ") && is_word(line)).map(|(at, _)| at..at + 1)
    }

    /// Which of the lines about this test names the place where it failed;
    /// `fits` says whether a line names one of the project.
    pub fn failure_line(&self, lines: &[&str], fits: impl Fn(usize) -> bool) -> Option<usize> {
        let mut all = 0..lines.len();

        match self.tool {
            // The call that failed comes last.
            TestTool::Pytest | TestTool::Unittest => all.rev().find(|at| fits(*at)),
            // What was only logged comes before, and behind the message of
            // a panic the calls that led to it, the last one first.
            TestTool::Go => match lines.iter().position(|line| line.starts_with("panic: ")) {
                Some(panic) => (panic..lines.len()).find(|at| fits(*at)),
                None => all.rev().find(|at| fits(*at)),
            },
            _ => all.find(|at| fits(*at)),
        }
    }
}

/// The test that a line of Go names: whose turn it is, or how it ended.
fn named_by_go(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let rest = line.strip_prefix("=== ").or_else(|| line.strip_prefix("--- "))?;
    rest.split_whitespace().nth(1)
}

/// What Go tells about a test and its parts. Tests that run at the same
/// time take turns, each of which names its test; the last one in which
/// something was said tells the most.
fn last_turn<'a>(name: &str, lines: impl Iterator<Item = &'a str>) -> Option<Range<usize>> {
    let (mut mine, mut open) = (None::<Range<usize>>, false);
    let mut told: Option<Range<usize>> = None;

    for (at, line) in lines.enumerate() {
        let named = named_by_go(line);
        let was = open;
        open = match named {
            Some(other) => other.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')),
            None => was && !matches!(line, "FAIL" | "PASS") && super::go_package(line).is_none(),
        };

        if open {
            let turn = at..at + 1;
            let turn = if was { mine.take().map_or(turn.clone(), |mine| mine.start..at + 1) } else { turn };
            told = if named.is_none() || (was && told.as_ref().is_some_and(|told| told.start == turn.start)) { Some(turn.clone()) } else { told };
            mine = Some(turn);
        }
    }

    told.or(mine)
}

impl TestSearch {
    /// Whether the test may be in the file at `path`.
    pub fn covers(&self, path: &str) -> bool {
        match &self.file {
            Some(file) => path == file || path.strip_suffix(file.as_str()).is_some_and(|rest| rest.ends_with('/')),
            None => self.endings.iter().any(|ending| path.ends_with(ending)),
        }
    }

    /// How well a place fits: the pattern that found it, how many of the
    /// words its path has, and how few others.
    pub fn rank(&self, path: &str, pattern: usize) -> (usize, usize, Reverse<usize>) {
        let parts = words(path);
        let known = self.near.iter().filter(|word| parts.contains(word)).count();
        let others = parts.iter().filter(|part| !self.near.contains(part) && !NEUTRAL.contains(&part.as_str())).count();
        (self.patterns.len().saturating_sub(pattern), known, Reverse(others))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_report::TestOutcome;

    fn test(tool: TestTool, group: &str, name: &str) -> TestResult {
        TestResult { group: group.into(), ..TestResult::new(tool, name, TestOutcome::Failed) }
    }

    /// Whether a test called `name` is found in `line`.
    fn finds(tool: TestTool, name: &str, line: &str) -> bool {
        test(tool, "", name).search().patterns.iter().any(|pattern| regex::Regex::new(pattern).unwrap().is_match(line))
    }

    #[test]
    fn each_language_declares_tests_in_its_way() {
        assert!(finds(TestTool::Cargo, "a::tests::adds", "    fn adds() {") && !finds(TestTool::Cargo, "a::adds", "fn adds_more() {"));
        assert!(finds(TestTool::Cargo, "a::adds::case_1", "fn adds(#[case] x: i32) {"), "one that a macro made");
        assert!(finds(TestTool::Go, "TestAdd/negative", "func TestAdd(t *testing.T) {"));
        assert!(finds(TestTool::Cpp, "All/Sum.adds/2", "TEST_P(Sum, adds) {") && finds(TestTool::Cpp, "adds two", "TEST_CASE(\"adds two\", \"[sum]\") {"));
        assert!(finds(TestTool::Cpp, "sum_ok", "add_test(NAME sum_ok COMMAND sum)"));
        assert!(finds(TestTool::Pytest, "TestX::test_y[1]", "    def test_y(self, x):"));
        assert!(
            finds(TestTool::Titles, "math > adds (x)", "  it('adds (x)', () => {")
                && finds(TestTool::Titles, "Calc > Adds two", "public function testAddsTwo(): void")
        );
        assert!(finds(TestTool::Dotnet, "Calc.Tests.Adds(x: 1)", "public void Adds(int x)") && finds(TestTool::Jvm, "adds two()", "fun `adds two`() {"));
        assert!(finds(TestTool::Elixir, "test adds", "  test \"adds\" do") && finds(TestTool::Zig, "calc.test.adds two", "test \"adds two\" {"));
        assert!(finds(TestTool::Ruby, "CalcTest#test_adds", "def test_adds") && finds(TestTool::Swift, "CalcTests.testAdd", "func testAdd() {"));
    }

    #[test]
    fn the_name_tells_which_file_is_the_right_one() {
        let search = test(TestTool::Cargo, "app (src/lib.rs)", "debug::ui::tests::works").search();
        assert!(search.covers("/w/src/debug/ui.rs") && !search.covers("/w/src/debug/ui.py"));
        assert!(
            search.rank("/w/src/debug/ui.rs", 0) > search.rank("/w/src/debug/mod.rs", 0)
                && search.rank("/w/src/x.rs", 0) > search.rank("/w/src/debug/ui.rs", 1)
        );
        let search = test(TestTool::Cargo, "app (src/lib.rs)", "debug::tests::works").search();
        assert!(search.rank("/w/src/debug/mod.rs", 0) > search.rank("/w/src/debug/ui.rs", 0), "the module itself, not one inside it");
        let search = test(TestTool::Unittest, "tests.test_calc", "CalcTest.test_add").search();
        assert!(search.covers("/w/tests/test_calc.py") && !search.covers("/w/tests/my_test_calc.py") && !search.covers("/w/other/test_calc.py"));
        assert!(test(TestTool::Titles, "src/a.test.js", "math > adds").search().covers("/w/src/a.test.js"));
    }

    #[test]
    fn packages_are_known_by_their_manifests() {
        let manifests = [
            ("/w/Cargo.toml".to_string(), "[workspace]\n".to_string()),
            ("/w/crates/app/Cargo.toml".to_string(), "[package]\nname = \"my-app\"\n\n[[bin]]\nname = \"app\"\n".to_string()),
            ("/w/go.mod".to_string(), "module x.com/tl\n".to_string()),
        ];
        let folder = |tool, group: &str| test(tool, group, "t").package_folder(&manifests);
        assert_eq!(folder(TestTool::Cargo, "my_app (src/lib.rs)").as_deref(), Some("/w/crates/app"));
        assert_eq!(folder(TestTool::Cargo, "app (src/main.rs)").as_deref(), Some("/w/crates/app"));
        assert_eq!(folder(TestTool::Cargo, "other (src/lib.rs)"), None);
        assert_eq!((folder(TestTool::Go, "x.com/tl/calc").as_deref(), folder(TestTool::Go, "x.com/tl").as_deref()), (Some("/w/calc"), Some("/w")));
        assert_eq!(test(TestTool::Cargo, "", "src\\lib.rs - add (line 3)").own_place(), Some(("src/lib.rs".into(), 3)));
    }

    #[test]
    fn the_output_has_a_part_about_each_test() {
        let part = |tool, name: &str, output: &str| test(tool, "", name).details(output.lines());
        let cargo = "test a::b ... ok\ntest a::bc ... FAILED\nfailures:\n\n---- a::bc stdout ----\nthread panicked at src/a.rs:3:5:\n\nfailures:\n    a::bc\n";
        assert_eq!((part(TestTool::Cargo, "a::bc", cargo), part(TestTool::Cargo, "a::b", cargo)), (Some(4..7), Some(0..1)));
        let go = "=== RUN   TestAdd\n=== RUN   TestAdd/negative\n    calc_test.go:5: expected 3\n--- FAIL: TestAdd (0.00s)";
        assert_eq!((part(TestTool::Go, "TestAdd/negative", go), part(TestTool::Go, "TestAdd", go)), (Some(1..3), Some(0..4)));
        let python = "test_bad (t.CalcTest.test_bad) ... FAIL\n======\nFAIL: test_bad (t.CalcTest.test_bad)\n------\n  File \"/w/t.py\", line 7, in test_bad";
        assert_eq!(part(TestTool::Unittest, "CalcTest.test_bad", python), Some(2..usize::MAX));
        let node = "\u{2716} fails (1ms)\n\u{2716} failing tests:\ntest at a.test.js:5:3\n\u{2716} fails (1ms)\n  AssertionError";
        assert_eq!(part(TestTool::Titles, "math > fails", node), Some(3..usize::MAX));
        assert_eq!(part(TestTool::Cargo, "gone", cargo), None);
    }

    /// The line of the output that tells how a test of Go failed.
    fn cause(name: &str, output: &str) -> Option<String> {
        let test = test(TestTool::Go, "", name);
        let all: Vec<&str> = output.lines().collect();
        let lines = &all[test.details(output.lines())?];
        test.failure_line(lines, |at| lines[at].contains("_test.go:")).map(|at| lines[at].trim().to_string())
    }

    #[test]
    fn tests_of_go_that_run_at_the_same_time_take_turns() {
        let output = "=== RUN   TestFirst\n=== PAUSE TestFirst\n=== RUN   TestSecond\n=== PAUSE TestSecond\n=== CONT  TestFirst\n    a_test.go:10: start\n\
                      === CONT  TestSecond\n    a_test.go:18: second\n--- FAIL: TestSecond (0.01s)\n=== NAME  TestFirst\n    a_test.go:12: first\n\
                      --- FAIL: TestFirst (0.03s)\nFAIL\nFAIL\tx.com/par\t0.4s\nFAIL\n";
        assert_eq!(cause("TestFirst", output).as_deref(), Some("a_test.go:12: first"));
        assert_eq!(cause("TestSecond", output).as_deref(), Some("a_test.go:18: second"));
        assert_eq!(cause("Test", output), None, "another name that begins the same");
    }

    #[test]
    fn a_panic_of_go_comes_behind_the_end_of_its_test() {
        let output = "=== RUN   TestFine\n--- PASS: TestFine (0.00s)\n=== RUN   TestPanic\n    p_test.go:12: about to crash\n--- FAIL: TestPanic (0.00s)\n\
                      panic: runtime error: index out of range [3] with length 0 [recovered, repanicked]\n\ngoroutine 7 [running]:\n\
                      x.com/pan.crash(...)\n\t/w/p_test.go:6\nx.com/pan.TestPanic(0xc000003880?)\n\t/w/p_test.go:13 +0x47\nFAIL\tx.com/pan\t0.396s\nFAIL\n";
        assert_eq!(cause("TestPanic", output).as_deref(), Some("/w/p_test.go:6"));
        let fine = test(TestTool::Go, "", "TestFine").details(output.lines());
        assert_eq!(fine, Some(0..2));
    }

    #[test]
    fn without_every_test_named_go_tells_the_reason_behind_the_end() {
        let output = "--- FAIL: TestAdd (0.00s)\n    --- FAIL: TestAdd/negative (0.00s)\n        c_test.go:5: expected 3\n--- FAIL: TestSub (0.00s)\n    c_test.go:9: no\n\
                      FAIL\nFAIL\tx.com/tl/calc\t0.3s\n";
        assert_eq!(cause("TestAdd/negative", output).as_deref(), Some("c_test.go:5: expected 3"));
        assert_eq!(cause("TestAdd", output).as_deref(), Some("c_test.go:5: expected 3"));
        assert_eq!(cause("TestSub", output).as_deref(), Some("c_test.go:9: no"));
    }
}
