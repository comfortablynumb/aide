//! Tests that go by titles, in suites that are told by the indentation:
//! Node.js, Mocha, Jest, Vitest, PHPUnit and Swift mark them (`✔ adds`),
//! TAP numbers them (`ok 1 - adds`).

use super::forms::millis_of;
use super::names::is_script;
use super::{Place, TestEvent, TestOutcome, TestResult, TestTool};
use regex::Regex;
use std::sync::LazyLock;

/// Something the next tests may be in.
#[derive(Debug, Clone)]
struct Suite {
    indent: usize,
    title: String,
    /// Whether a test was found in it.
    used: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Titles {
    suites: Vec<Suite>,
    /// What failed is told once more from here on.
    repeats: bool,
    /// Where the next test that is told once more is.
    place: Option<Place>,
    /// The last one that failed, whose details follow in TAP.
    failed: Option<String>,
}

/// `not ok 2 - name # SKIP reason`.
static TAP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?<not>not )?ok \d+(?: -)? ?(?<title>.*?)(?: # (?<why>SKIP|TODO|skip|todo)\b.*)?$").expect("a valid pattern"));
/// Mocha: `1) fails`, in place of a mark.
static NUMBERED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\) (?<title>\S.*)$").expect("a valid pattern"));
/// Vitest: `src/a.test.ts (3 tests | 1 failed)`.
static FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?<name>\S.*?) \(\d+ tests?\b.*\)").expect("a valid pattern"));
/// Mocha: `3 passing (5ms)`.
static SUMMARY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+ (?:passing|pending)\b").expect("a valid pattern"));
/// Swift: `Test adds() passed after 0.001 seconds.`
static SWIFT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Test (?<title>.+?) (?<verdict>passed|failed) after (?<time>[\d.]+ seconds)").expect("a valid pattern"));

/// What the mark in front of a title says.
fn mark(line: &str) -> Option<(Option<TestOutcome>, &str)> {
    let mut chars = line.chars();
    let outcome = match chars.next()? {
        '\u{2713}' | '\u{2714}' | '\u{221a}' | '\u{2705}' => Some(TestOutcome::Passed),
        '\u{2715}' | '\u{2716}' | '\u{d7}' | '\u{2717}' | '\u{2718}' | '\u{274c}' => Some(TestOutcome::Failed),
        '\u{25cb}' | '\u{fe63}' | '\u{2193}' | '\u{274e}' => Some(TestOutcome::Skipped),
        // What follows is in this one.
        '\u{25b6}' | '\u{276f}' => None,
        _ => return None,
    };
    let title = chars.as_str().trim_start_matches('\u{fe0f}');
    title.starts_with(' ').then(|| (outcome, title.trim()))
}

/// A title without the time and the remark behind it.
fn parts(title: &str) -> (&str, Option<f32>) {
    let title = title.split(" # ").next().unwrap_or(title).trim_end();
    let split = match title.chars().last() {
        Some(')') => title[..title.len() - 1].rsplit_once(" ("),
        Some(']') => title[..title.len() - 1].rsplit_once(" ["),
        _ => title.rsplit_once(' '),
    };
    let timed = split.and_then(|(rest, time)| Some((rest.trim_end(), millis_of(time)?)));
    timed.map_or((title, None), |(rest, millis)| (rest, Some(millis)))
}

/// `path:5:3` as a place.
fn place_of(text: &str) -> Option<Place> {
    let (rest, _) = text.rsplit_once(':')?;
    let (path, line) = rest.rsplit_once(':')?;
    Some((path.replace("\\\\", "\\"), line.parse().ok()?))
}

impl Titles {
    pub fn feed(&mut self, line: &str) -> Option<TestEvent> {
        let (indent, text) = (line.len() - line.trim_start().len(), line.trim());

        if self.repeats {
            return self.repeated(text);
        }

        if text.ends_with("failing tests:") || SUMMARY.is_match(text) {
            self.repeats = true;
            return None;
        }

        if let Some(found) = TAP.captures(text) {
            return self.numbered(indent, &found);
        }

        if let Some(title) = text.strip_prefix("# Subtest: ") {
            self.enter(indent, title);
            return None;
        }

        if let Some(place) = text.strip_prefix("location: '").and_then(|rest| place_of(rest.trim_end_matches('\''))) {
            return self.failed.take().map(|title| TestEvent::Placed(title, place));
        }

        if let Some(event) = whole_file(text) {
            self.suites.clear();
            return Some(event);
        }

        match mark(text) {
            Some((outcome, title)) => self.marked((indent, outcome), title),
            None => self.plain(indent, text),
        }
    }

    /// The failed tests at the end of the output of Node.js, each behind
    /// `test at a.test.js:5:3`. Everything else there was told before.
    fn repeated(&mut self, text: &str) -> Option<TestEvent> {
        if let Some(place) = text.strip_prefix("test at ").and_then(place_of) {
            self.place = Some(place);
            return None;
        }

        let (_, title) = mark(text)?;
        let place = self.place.take()?;
        Some(TestEvent::Placed(parts(title).0.to_string(), place))
    }

    /// Leaves the suites that lines at `indent` cannot be in.
    fn leave(&mut self, indent: usize) {
        while self.suites.last().is_some_and(|suite| suite.indent >= indent) {
            self.suites.pop();
        }
    }

    fn enter(&mut self, indent: usize, title: &str) {
        self.leave(indent);
        self.suites.push(Suite { indent, title: title.to_string(), used: false });
    }

    /// Whether `title` at `indent` only says how a suite ended.
    fn ends_suite(&mut self, indent: usize, title: &str) -> bool {
        let suite = self.suites.iter().rposition(|suite| suite.indent == indent && suite.title == title);
        let used = suite.is_some_and(|index| self.suites[index].used);
        self.leave(indent);
        used
    }

    fn ended(&mut self, (title, outcome, millis): (&str, TestOutcome, Option<f32>)) -> Option<TestEvent> {
        self.suites.iter_mut().for_each(|suite| suite.used = true);
        // Vitest puts the file in front: `src/a.test.ts > math > adds`.
        let (group, title) = title.split_once(" > ").filter(|(file, _)| is_script(file)).unwrap_or(("", title));
        let suites = self.suites.iter().map(|suite| suite.title.as_str());
        let name = suites.chain([title]).collect::<Vec<_>>().join(" > ");
        self.failed = (outcome == TestOutcome::Failed).then(|| title.to_string());
        let result = TestResult::new(TestTool::Titles, name, outcome);
        Some(TestEvent::Ended(TestResult { group: group.into(), millis, ..result }))
    }

    fn numbered(&mut self, indent: usize, found: &regex::Captures) -> Option<TestEvent> {
        let title = found["title"].trim();

        if self.ends_suite(indent, title) || title.is_empty() {
            return None;
        }

        let outcome = match (found.name("why"), found.name("not")) {
            (Some(_), _) => TestOutcome::Skipped,
            (None, Some(_)) => TestOutcome::Failed,
            (None, None) => TestOutcome::Passed,
        };
        self.ended((title, outcome, None))
    }

    fn marked(&mut self, (indent, outcome): (usize, Option<TestOutcome>), title: &str) -> Option<TestEvent> {
        if let Some(found) = SWIFT.captures(title) {
            let outcome = if &found["verdict"] == "passed" { TestOutcome::Passed } else { TestOutcome::Failed };
            let result = TestResult::new(TestTool::Titles, found["title"].trim_matches('"'), outcome);
            return (!title.starts_with("Test run ")).then(|| TestEvent::Ended(TestResult { millis: millis_of(&found["time"]), ..result }));
        }

        if let Some(found) = FILE.captures(title).filter(|found| is_script(&found["name"])) {
            let failed = outcome.is_none() || outcome == Some(TestOutcome::Failed);
            self.suites.clear();
            let outcome = if failed { TestOutcome::Failed } else { TestOutcome::Passed };
            return Some(TestEvent::Ended(TestResult::new(TestTool::File, &found["name"], outcome)));
        }

        let (title, millis) = parts(title);

        match outcome {
            None => {
                self.enter(indent, title);
                None
            }
            Some(_) if title.starts_with("Suite ") || title.contains(" recorded an issue at ") || self.ends_suite(indent, title) => None,
            Some(outcome) => self.ended((title, outcome, millis)),
        }
    }

    /// A line without a mark: the title of a suite, or anything else that
    /// was printed. Only those that stand further left than a mark count.
    fn plain(&mut self, indent: usize, text: &str) -> Option<TestEvent> {
        if let Some(found) = NUMBERED.captures(text).filter(|_| indent > 0) {
            self.leave(indent);
            // Minitest: `1) Failure:`.
            return if text.ends_with(':') { None } else { self.ended((&found["title"], TestOutcome::Failed, None)) };
        }

        // PHPUnit: `Calc (Tests\Calc)`.
        let heading = indent == 0 && text.ends_with(')') && text.contains('\\') && text.contains(" (");

        if (indent > 0 || heading) && text.len() < 200 {
            self.enter(indent, if heading { text.split(" (").next().unwrap_or(text) } else { text });
        }

        None
    }
}

/// Jest and Vitest: `PASS src/a.test.js`, `FAIL src/a.test.ts > math > adds`
/// and `● math › adds`.
fn whole_file(text: &str) -> Option<TestEvent> {
    if let Some(title) = text.strip_prefix("\u{25cf} ") {
        let is_test = title != "Console" && !title.ends_with(':');
        return is_test.then(|| TestEvent::Ended(TestResult::new(TestTool::Titles, title.replace(" \u{203a} ", " > "), TestOutcome::Failed)));
    }

    let passed = text.strip_prefix("PASS ").map(|rest| (rest, TestOutcome::Passed));
    let (rest, outcome) = passed.or_else(|| text.strip_prefix("FAIL ").map(|rest| (rest, TestOutcome::Failed)))?;
    let (title, millis) = parts(rest.trim());
    let (file, test) = title.split_once(" > ").map_or((title, None), |(file, test)| (file, Some(test)));

    if !is_script(file) {
        return None;
    }

    Some(TestEvent::Ended(match test {
        Some(test) => TestResult { group: file.into(), ..TestResult::new(TestTool::Titles, test, outcome) },
        None => TestResult { millis, ..TestResult::new(TestTool::File, file, outcome) },
    }))
}
