//! How the tools name tests, and what these belong to.

use super::TestResult;
use aide_workspace::{file_name_of, normalize_path};

/// What ran a test: it decides how the name is put together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TestTool {
    /// `module::name`.
    #[default]
    Cargo,
    /// `TestName/part`.
    Go,
    /// `Suite.name` of GoogleTest, any text of CTest, Catch2 and doctest.
    Cpp,
    /// `Class::test_name[values]`; the group is the file.
    Pytest,
    /// `Class.test_name`; the group is the module.
    Unittest,
    /// `suite > title`: JavaScript, TAP and others that print titles.
    Titles,
    /// `namespace.Class.Method(values)`.
    Dotnet,
    /// `method()`; the group is the class.
    Jvm,
    /// `Class#test_name`, or the title of RSpec.
    Ruby,
    /// `Class::testName`.
    Php,
    /// `test title`; the group is the module.
    Elixir,
    /// `Class.testName`.
    Swift,
    /// `module.test.name`.
    Zig,
    /// A whole file or class of tests, told at once.
    File,
}

impl TestTool {
    /// What stands between the parts of a name.
    fn separator(self) -> &'static str {
        match self {
            TestTool::Cargo | TestTool::Pytest | TestTool::Php => "::",
            TestTool::Titles => " > ",
            TestTool::Ruby => "#",
            TestTool::Cpp | TestTool::Unittest | TestTool::Dotnet | TestTool::Swift | TestTool::Zig => ".",
            TestTool::Go | TestTool::Jvm | TestTool::Elixir | TestTool::File => "\0",
        }
    }

    /// Whether what was said before the test tells what it belongs to.
    pub(super) fn has_groups(self) -> bool {
        matches!(self, TestTool::Cargo | TestTool::Titles | TestTool::Dotnet)
    }
}

impl TestResult {
    /// Its own name, and the modules, classes or suites it is in.
    pub fn title(&self) -> (&str, &str) {
        // The values in brackets may hold anything.
        let end = match self.tool {
            TestTool::Dotnet | TestTool::Pytest => self.name.find(['(', '[']).unwrap_or(self.name.len()),
            _ => self.name.len(),
        };
        let separator = self.tool.separator();
        let split = self.name[..end].rfind(separator).filter(|at| *at > 0 && at + separator.len() < end);
        split.map_or((self.name.as_str(), ""), |at| (&self.name[at + separator.len()..], &self.name[..at]))
    }

    /// Its own name as the code has it: without values and brackets.
    pub fn function(&self) -> &str {
        let (own, _) = self.title();

        match self.tool {
            TestTool::Titles | TestTool::Cpp | TestTool::Elixir => own,
            TestTool::Go => own.split('/').next().unwrap_or(own),
            _ => own.split(['(', '[']).next().unwrap_or(own),
        }
    }

    /// The name by which the tool runs it alone, with what it belongs to.
    pub fn id(&self) -> String {
        match (self.tool, self.group.is_empty()) {
            (TestTool::Pytest, false) => format!("{}::{}", self.group, self.name),
            (TestTool::Unittest | TestTool::Jvm, false) => format!("{}.{}", self.group, self.name),
            _ => self.name.clone(),
        }
    }
}

/// The name of a program without the number Cargo puts behind it.
fn without_hash(program: &str) -> &str {
    let name = program.strip_suffix(".exe").unwrap_or(program);
    let is_hash = |end: &str| end.len() == 16 && end.chars().all(|c| c.is_ascii_hexdigit());
    name.rsplit_once('-').filter(|(_, end)| is_hash(end)).map_or(name, |(name, _)| name)
}

/// `app (src/lib.rs)` of a line in which Cargo says what it starts:
/// `Running unittests src/lib.rs (target/debug/deps/app-0f1e….exe)`.
pub(super) fn cargo_program(line: &str) -> Option<String> {
    let line = line.trim_start();

    if let Some(name) = line.strip_prefix("Doc-tests ") {
        return Some(format!("{name} (documentation)"));
    }

    let (source, program) = line.strip_prefix("Running ")?.strip_suffix(')')?.rsplit_once(" (")?;
    let program = normalize_path(program);
    let source = normalize_path(source.strip_prefix("unittests ").unwrap_or(source));
    Some(format!("{} ({source})", without_hash(file_name_of(&program))))
}

/// The file, or program, that some tools name before its tests.
pub(super) fn group_heading(line: &str) -> Option<&str> {
    // Deno: `running 2 tests from ./a_test.ts`.
    let deno = line.strip_prefix("running ").and_then(|rest| rest.split_once(" from ")).filter(|(count, _)| count.contains("test"));
    // Bun: `src/a.test.ts:`.
    let bun = line.strip_suffix(':').filter(|file| !file.contains(' ') && is_script(file));
    // .NET: `Test run for D:\w\bin\Calc.Tests.dll (.NETCoreApp,Version=v9.0)`.
    let net = line.strip_prefix("Test run for ").and_then(|rest| rest.split_once(" (")).map(|(file, _)| file.rsplit(['/', '\\']).next().unwrap_or(file));
    deno.map(|(_, file)| file.trim_start_matches("./")).or(bun).or(net)
}

/// Whether `path` is a file of JavaScript or TypeScript.
pub(super) fn is_script(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, end)| matches!(end, "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte"))
}
