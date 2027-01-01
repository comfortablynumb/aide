//! What the output of a test run says, test by test. Every tool has its
//! own way to write a result; most are a line that [`forms`] knows, the
//! titles of JavaScript and of TAP need what came before ([`titles`]).

mod forms;
mod names;
mod titles;
mod unittest;

pub use forms::go_package;
pub use names::TestTool;

use serde::{Serialize, Serializer};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TestOutcome {
    Passed,
    Failed,
    Skipped,
    /// It was started again and has not ended yet.
    Running,
}

/// A file as the tool names it, and a line in it from 1.
pub type Place = (String, usize);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TestResult {
    pub name: String,
    pub outcome: TestOutcome,
    /// What it belongs to: a test program of Cargo, a package of Go, a
    /// file, a class. Empty when the tool does not say.
    #[serde(serialize_with = "as_text", skip_serializing_if = "is_empty")]
    pub group: Arc<str>,
    #[serde(skip)]
    pub tool: TestTool,
    /// How long it took, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub millis: Option<f32>,
    /// Where it is, if the tool tells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Box<Place>>,
}

fn as_text<S: Serializer>(text: &Arc<str>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(text)
}

fn is_empty(text: &Arc<str>) -> bool {
    text.is_empty()
}

impl TestResult {
    pub fn new(tool: TestTool, name: impl Into<String>, outcome: TestOutcome) -> Self {
        Self { name: name.into(), outcome, group: Arc::default(), tool, millis: None, place: None }
    }

    /// Whether `other` is about the same test.
    pub fn is_same(&self, other: &TestResult) -> bool {
        self.name == other.name && self.group == other.group
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TestEvent {
    Ended(TestResult),
    /// The tests since the last of these, which have no group yet,
    /// belong to this one: Go names a package behind its tests.
    Belong(Arc<str>),
    /// Where the test with this title is, which failed.
    Placed(String, Place),
}

/// Reads the results of tests in the output of a run.
#[derive(Debug, Clone, Default)]
pub struct TestReader {
    /// Also takes lines that only the output of tests may have, such as
    /// `✓ saved`.
    tests_only: bool,
    /// What the next tests belong to.
    group: Arc<str>,
    /// The program Cargo starts next: its tests follow when it says how
    /// many there are.
    announced: Arc<str>,
    titles: titles::Titles,
    /// A test of unittest whose verdict is on a later line.
    open: Option<TestResult>,
}

impl TestReader {
    /// `tests_only`: the run does nothing but tests.
    pub fn new(tests_only: bool) -> Self {
        Self { tests_only, ..Self::default() }
    }

    pub fn feed(&mut self, line: &str) -> Option<TestEvent> {
        let line = line.trim_end();

        if line.is_empty() || self.changes_group(line) {
            return None;
        }

        if let Some(package) = forms::package_end(line) {
            return Some(package);
        }

        let known = forms::strict(line);
        let result = known.or_else(|| if self.tests_only { self.only_in_tests(line) } else { None })?;
        Some(match result {
            TestEvent::Ended(result) if result.group.is_empty() && result.tool.has_groups() => {
                TestEvent::Ended(TestResult { group: self.group.clone(), ..result })
            }
            event => event,
        })
    }

    fn only_in_tests(&mut self, line: &str) -> Option<TestEvent> {
        let verdict = unittest::result(line, &mut self.open).map(TestEvent::Ended);
        let result = verdict.or_else(|| forms::loose(line)).or_else(|| self.titles.feed(line))?;

        // A file of tests that is told as a whole is what the next ones
        // belong to.
        if let TestEvent::Ended(TestResult { tool: TestTool::File, name, .. }) = &result {
            self.group = name.as_str().into();
        }

        Some(result)
    }

    /// Lines that say what the next tests belong to.
    fn changes_group(&mut self, line: &str) -> bool {
        if let Some(program) = names::cargo_program(line) {
            self.announced = program.into();
            return true;
        }

        if line.starts_with("running ") && (line.ends_with(" tests") || line.ends_with(" test")) {
            self.group = self.announced.clone();
            return true;
        }

        let group = if self.tests_only { names::group_heading(line) } else { None };
        group.inspect(|group| self.group = (*group).into()).is_some()
    }
}

#[cfg(test)]
mod tests;
