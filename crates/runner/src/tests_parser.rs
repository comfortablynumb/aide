use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TestOutcome {
    Passed,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestResult {
    pub name: String,
    pub outcome: TestOutcome,
}

/// Recognises per-test result lines of `cargo test`, `go test -v`,
/// `ctest` and GoogleTest in run output.
#[derive(Debug, Default, Clone, Copy)]
pub struct TestParser;

impl TestParser {
    pub fn feed(&self, line: &str) -> Option<TestResult> {
        cargo_result(line).or_else(|| go_result(line)).or_else(|| ctest_result(line)).or_else(|| google_result(line))
    }
}

/// `test module::name ... ok`.
fn cargo_result(line: &str) -> Option<TestResult> {
    let (name, verdict) = line.strip_prefix("test ")?.rsplit_once(" ... ")?;
    let outcome = match verdict.trim() {
        "ok" => TestOutcome::Passed,
        "FAILED" => TestOutcome::Failed,
        verdict if verdict.starts_with("ignored") => TestOutcome::Skipped,
        _ => return None,
    };
    Some(TestResult { name: name.trim().to_string(), outcome })
}

/// `--- PASS: TestName (0.00s)`, possibly indented for subtests.
fn go_result(line: &str) -> Option<TestResult> {
    let rest = line.trim_start().strip_prefix("--- ")?;
    let (verdict, rest) = rest.split_once(": ")?;
    let outcome = match verdict {
        "PASS" => TestOutcome::Passed,
        "FAIL" => TestOutcome::Failed,
        "SKIP" => TestOutcome::Skipped,
        _ => return None,
    };
    Some(TestResult { name: rest.split_whitespace().next()?.to_string(), outcome })
}

/// `[       OK ] Suite.name (0 ms)`; the list of failed tests at the end
/// has no times.
fn google_result(line: &str) -> Option<TestResult> {
    let (verdict, rest) = line.trim_start().strip_prefix('[')?.split_once("] ")?;
    let outcome = match verdict.trim() {
        "OK" => TestOutcome::Passed,
        "FAILED" => TestOutcome::Failed,
        "SKIPPED" => TestOutcome::Skipped,
        _ => return None,
    };
    let name = rest.trim_end().strip_suffix(" ms)")?.split([' ', ',']).next()?;
    Some(TestResult { name: name.to_string(), outcome })
}

/// `1/2 Test #1: name ........   Passed    0.01 sec`.
fn ctest_result(line: &str) -> Option<TestResult> {
    let (_, rest) = line.split_once(" Test ")?;
    let rest = rest.trim_start().strip_prefix('#')?.split_once(": ")?.1;
    let name = rest.split_whitespace().next()?.to_string();
    let outcome = match () {
        _ if rest.contains("Passed") => TestOutcome::Passed,
        _ if rest.contains("Not Run") || rest.contains("Skipped") => TestOutcome::Skipped,
        _ if rest.contains("Failed") || rest.contains("Exception") || rest.contains("Timeout") => TestOutcome::Failed,
        _ => return None,
    };
    Some(TestResult { name, outcome })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(line: &str) -> Option<(String, TestOutcome)> {
        TestParser.feed(line).map(|result| (result.name, result.outcome))
    }

    #[test]
    fn recognises_each_runner() {
        assert_eq!(outcome("test buffer::tests::undo ... ok"), Some(("buffer::tests::undo".into(), TestOutcome::Passed)));
        assert_eq!(outcome("test a::b ... FAILED"), Some(("a::b".into(), TestOutcome::Failed)));
        assert_eq!(outcome("test slow ... ignored, needs network"), Some(("slow".into(), TestOutcome::Skipped)));
        assert_eq!(outcome("    --- FAIL: TestAdd/negative (0.00s)"), Some(("TestAdd/negative".into(), TestOutcome::Failed)));
        assert_eq!(outcome("--- PASS: TestAdd (0.00s)"), Some(("TestAdd".into(), TestOutcome::Passed)));
        assert_eq!(outcome("1/2 Test #1: math_ok .........   Passed    0.01 sec"), Some(("math_ok".into(), TestOutcome::Passed)));
        assert_eq!(outcome("2/2 Test #2: math_bad ........***Failed    0.01 sec"), Some(("math_bad".into(), TestOutcome::Failed)));
        assert_eq!(outcome("[       OK ] Sum.adds (0 ms)"), Some(("Sum.adds".into(), TestOutcome::Passed)));
        assert_eq!(outcome("[  FAILED  ] All/Sum.adds/2, where GetParam() = 3 (1 ms)"), Some(("All/Sum.adds/2".into(), TestOutcome::Failed)));
        assert_eq!(outcome("[  FAILED  ] Sum.adds"), None, "the list at the end");
        assert_eq!(outcome("[----------] 2 tests from Sum (0 ms total)"), None);
        assert_eq!(outcome("test result: ok. 3 passed; 0 failed"), None);
        assert_eq!(outcome("running 3 tests"), None);
    }
}
