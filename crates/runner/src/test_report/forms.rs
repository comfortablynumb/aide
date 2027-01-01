//! Results that are told in one line, each tool in its own form.

use super::{TestEvent, TestOutcome, TestResult, TestTool};
use regex::{Captures, Regex};
use std::sync::LazyLock;

struct Form {
    tool: TestTool,
    pattern: Regex,
}

/// The groups of a pattern: `name`, and as far as the line tells them
/// `verdict` (without one the test failed), `time`, `group` and the place
/// as `path` and `line`.
fn compiled(forms: &[(TestTool, &str)]) -> Vec<Form> {
    forms.iter().map(|(tool, pattern)| Form { tool: *tool, pattern: Regex::new(pattern).expect("a valid pattern") }).collect()
}

/// Those that no other program prints: taken from every output.
static STRICT: LazyLock<Vec<Form>> = LazyLock::new(|| {
    compiled(&[
        // `test module::name ... ok`
        (TestTool::Cargo, r"^test (?<name>.+?)(?: - (?:should panic|compile|compile fail))? \.\.\. (?<verdict>ok|FAILED|ignored)\b"),
        // `    --- PASS: TestName/part (0.00s)`
        (TestTool::Go, r"^\s*--- (?<verdict>PASS|FAIL|SKIP): (?<name>\S+)(?: \((?<time>[^)]+)\))?"),
        // `[       OK ] Suite.name (0 ms)`; the list at the end has no times.
        (TestTool::Cpp, r"^\s*\[\s*(?<verdict>OK|FAILED|SKIPPED)\s*\] (?<name>[^ ,]+).* ?\((?<time>\d+ ms)\)$"),
        // `1/2 Test #1: name ........   Passed    0.01 sec`
        (
            TestTool::Cpp,
            r"^\s*\d+/\d+ Test\s+#\d+: (?<name>\S.*?) \.{2,}[\s*]*(?<verdict>Passed|Not Run|Skipped|Failed|Exception|Timeout)(?:.*?(?<time>[\d.]+ sec))?",
        ),
        // `        PASS [   0.004s] app::bin/app module::name`
        (
            TestTool::Cargo,
            r"^\s+(?<verdict>PASS|FAIL|SKIP|TIMEOUT|ABORT|SIG[A-Z]+) \[\s*(?<time>[\d.]+s)\] (?:\(\s*\d+/\d+\) )?(?<group>[\w-]+(?:::\S+)?) (?<name>\S+)$",
        ),
    ])
});

/// Those that are only looked for in the output of tests.
static LOOSE: LazyLock<Vec<Form>> = LazyLock::new(|| {
    compiled(&[
        // pytest: `tests/test_a.py::TestX::test_y[1-2] PASSED   [ 50%]`
        (TestTool::Pytest, r"^(?<group>\S.*?\.py)::(?<name>.+?) (?<verdict>PASSED|FAILED|SKIPPED|XFAIL|XPASS|ERROR)\b"),
        // ... and `FAILED tests/test_a.py::test_y - assert 1 == 2`
        (TestTool::Pytest, r"^(?:\[gw\d+\] \[\s*\d+%\] )?(?<verdict>PASSED|FAILED|SKIPPED|XFAIL|XPASS|ERROR) (?<group>\S.*?\.py)::(?<name>.+?)(?: - .*)?$"),
        // Deno: `adds ... ok (1ms)`
        (TestTool::Titles, r"^(?<name>\S.*) \.\.\. (?<verdict>ok|FAILED|ignored) \((?<time>[^)]+)\)$"),
        // Bun: `(pass) math > adds [0.12ms]`
        (TestTool::Titles, r"^\((?<verdict>pass|fail|skip|todo)\) (?<name>.+?)(?: \[(?<time>[^\]]+)\])?$"),
        // .NET: `  Passed Calc.Tests.Adds(x: 1) [12 ms]`
        (TestTool::Dotnet, r"^\s+(?<verdict>Passed|Failed|Skipped) (?<name>\S.*?) \[(?<time>[^\]]+)\]$"),
        // Gradle: `CalcTest > adds() PASSED`
        (TestTool::Jvm, r"^(?<group>[\w.$\[\]]+) > (?<name>.+) (?<verdict>PASSED|FAILED|SKIPPED)$"),
        // Maven: `[ERROR] com.app.CalcTest.adds -- Time elapsed: 0.01 s <<< FAILURE!`
        (TestTool::Jvm, r"^\[ERROR\] (?<group>[\w.$]+)\.(?<name>[\w$]+\S*) -- Time elapsed: (?<time>[\d.]+ s) <<< (?<verdict>FAILURE|ERROR)!$"),
        // ... and in older ones `adds(com.app.CalcTest)  Time elapsed: 0.01 s  <<< FAILURE!`
        (TestTool::Jvm, r"^\[ERROR\] (?<name>\S+?)\((?<group>[\w.$]+)\)\s+Time elapsed: (?<time>[\d.]+ s)\s+<<< (?<verdict>FAILURE|ERROR)!$"),
        // Minitest: `CalcTest#test_adds = 0.00 s = .`
        (TestTool::Ruby, r"^(?<name>\S+#\S.*?) = (?<time>[\d.]+ s) = (?<verdict>[.FES])$"),
        // ... and `CalcTest#test_adds [test/calc_test.rb:5]:`
        (TestTool::Ruby, r"^(?<name>[\w:]+#\S.*?) \[(?<path>\S.*?):(?<line>\d+)\]:$"),
        // RSpec: `rspec ./spec/calc_spec.rb:5 # Calc adds`
        (TestTool::Ruby, r"^rspec (?<path>\S+?):(?<line>\d+) # (?<name>.+)$"),
        // ExUnit: `  1) test adds (CalcTest)`
        (TestTool::Elixir, r"^\s+\d+\) (?<name>(?:test|property|doctest) .+) \((?<group>\S+)\)$"),
        // PHPUnit: `1) Tests\CalcTest::testAdds`
        (TestTool::Php, r"^\d+\) (?<name>[\w\\]+::\w+)"),
        // XCTest: `Test Case '-[CalcTests.CalcTests testAdd]' passed (0.001 seconds)`
        (TestTool::Swift, r"^Test Case '(?:-\[)?(?<name>[^'\]]+)\]?' (?<verdict>passed|failed|skipped) \((?<time>[\d.]+ seconds)\)"),
        // Zig: `1/3 calc.test.adds...OK`
        (TestTool::Zig, r"^\d+/\d+ (?<name>\S.*?)\.\.\.(?<verdict>OK|FAIL|SKIP)"),
    ])
});

/// Maven tells how the tests of a class ended:
/// `[INFO] Tests run: 3, Failures: 0, ..., Time elapsed: 0.05 s -- in com.app.CalcTest`.
static CLASS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\[\w+\]\s+Tests run: .*Time elapsed: (?<time>[\d.]+ s)(?<failed> <<< \w+!)? --? in (?<name>[\w.$]+)$").expect("a valid pattern")
});

pub(super) fn strict(line: &str) -> Option<TestEvent> {
    first(&STRICT, line)
}

pub(super) fn loose(line: &str) -> Option<TestEvent> {
    first(&LOOSE, line).or_else(|| java_class(line))
}

fn first(forms: &[Form], line: &str) -> Option<TestEvent> {
    forms.iter().find_map(|form| Some(TestEvent::Ended(result_of(form.tool, &form.pattern.captures(line)?))))
}

fn result_of(tool: TestTool, found: &Captures) -> TestResult {
    let text = |name: &str| found.name(name).map(|part| part.as_str());
    let place = text("path").zip(text("line").and_then(|line| line.parse().ok()));
    // XCTest puts a space between the class and the test.
    let name = text("name").unwrap_or_default();
    let name = if tool == TestTool::Swift { name.replace(' ', ".") } else { name.trim().to_string() };
    TestResult {
        name,
        outcome: text("verdict").map_or(TestOutcome::Failed, outcome_of),
        group: text("group").unwrap_or_default().into(),
        tool,
        millis: text("time").and_then(millis_of),
        place: place.map(|(path, line)| Box::new((path.trim_start_matches("./").to_string(), line))),
    }
}

fn java_class(line: &str) -> Option<TestEvent> {
    let found = CLASS.captures(line)?;
    let outcome = if found.name("failed").is_some() { TestOutcome::Failed } else { TestOutcome::Passed };
    let result = TestResult::new(TestTool::File, &found["name"], outcome);
    Some(TestEvent::Ended(TestResult { millis: millis_of(&found["time"]), ..result }))
}

/// What a word says about a test; `expected failure` is as good as passed.
pub(super) fn outcome_of(verdict: &str) -> TestOutcome {
    match verdict.to_ascii_lowercase().as_str() {
        "ok" | "pass" | "passed" | "xpass" | "xfail" | "." => TestOutcome::Passed,
        "skip" | "skipped" | "ignored" | "todo" | "not run" | "s" => TestOutcome::Skipped,
        _ => TestOutcome::Failed,
    }
}

/// `12 ms`, `0.01 sec`, `< 1 ms` or `1 m 2 s` in milliseconds.
pub(super) fn millis_of(text: &str) -> Option<f32> {
    let mut rest = text.trim_start_matches(['<', ' ', '~']);
    let mut total = None;

    while let Some(end) = rest.find(|c: char| !c.is_ascii_digit() && c != '.') {
        let number: f32 = rest[..end].parse().ok()?;
        let unit = rest[end..].trim_start();
        let length = unit.find(|c: char| !c.is_alphabetic()).unwrap_or(unit.len());
        let scale = match &unit[..length] {
            "ms" => 1.0,
            "s" | "sec" | "seconds" => 1000.0,
            "m" | "min" => 60_000.0,
            "us" | "\u{b5}s" | "\u{3bc}s" => 0.001,
            _ => return None,
        };
        total = Some(total.unwrap_or(0.0) + number * scale);
        rest = unit[length..].trim_start();
    }

    total.filter(|_| rest.is_empty())
}

/// The package whose tests are done, in a line of `go test`.
pub fn go_package(line: &str) -> Option<&str> {
    let (verdict, rest) = line.split_once('\t')?;
    let (package, _) = rest.split_once(['\t', ' ']).unwrap_or((rest, ""));
    matches!(verdict.trim_end(), "ok" | "FAIL").then_some(package)
}

/// What such a line says. A package that could not be built counts as a
/// test that failed.
pub(super) fn package_end(line: &str) -> Option<TestEvent> {
    let package = go_package(line)?;

    if line.ends_with("[build failed]") || line.ends_with("[setup failed]") {
        return Some(TestEvent::Ended(TestResult::new(TestTool::File, package, TestOutcome::Failed)));
    }

    Some(TestEvent::Belong(package.into()))
}
