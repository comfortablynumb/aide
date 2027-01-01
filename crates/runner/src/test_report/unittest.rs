//! Results of Python's unittest, which Django prints as well. The verdict
//! of a test with a description, or with parts, is on a later line.

use super::{TestOutcome, TestResult, TestTool};
use regex::Regex;
use std::sync::LazyLock;

/// `test_add (tests.test_calc.CalcTest.test_add) ... ok`, and the same
/// with `FAIL: ` in front among the details at the end.
static TEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(?<early>FAIL|ERROR): )?(?<name>\w+) \((?<place>[\w.]+)\)(?: \(.*\)| \[.*\])?(?<rest> \.\.\.(?: (?<verdict>.*))?)?$")
        .expect("a valid pattern")
});

fn outcome_of(verdict: &str) -> Option<TestOutcome> {
    Some(match verdict {
        "ok" | "expected failure" => TestOutcome::Passed,
        "FAIL" | "ERROR" | "unexpected success" => TestOutcome::Failed,
        verdict if verdict.starts_with("skipped") => TestOutcome::Skipped,
        _ => return None,
    })
}

/// The test called `name` in `place`, which ends with its class or, since
/// Python 3.11, with its own name.
fn test(name: &str, place: &str) -> TestResult {
    let class = place.strip_suffix(name).and_then(|place| place.strip_suffix('.')).unwrap_or(place);
    let (module, class) = class.rsplit_once('.').unwrap_or(("", class));
    let result = TestResult::new(TestTool::Unittest, format!("{class}.{name}"), TestOutcome::Failed);
    TestResult { group: module.into(), ..result }
}

/// The result that `line` tells. `open` is the test that waits for its
/// verdict.
pub(super) fn result(line: &str, open: &mut Option<TestResult>) -> Option<TestResult> {
    let Some(found) = TEST.captures(line) else {
        // `What the test says about itself ... ok`.
        let outcome = outcome_of(line.rsplit_once(" ... ")?.1)?;
        return open.take().map(|test| TestResult { outcome, ..test });
    };
    let test = test(&found["name"], &found["place"]);

    if found.name("early").is_some() {
        return Some(test);
    }

    let outcome = found.name("verdict").and_then(|verdict| outcome_of(verdict.as_str()));

    match outcome {
        Some(outcome) => {
            *open = None;
            Some(TestResult { outcome, ..test })
        }
        None => {
            *open = Some(test);
            None
        }
    }
}
