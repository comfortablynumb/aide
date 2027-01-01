//! The rows of the list of tests: what the tests belong to, when that is
//! more than one thing, and the tests below it.

use super::{Listed, TestList};
use aide_runner::{TestOutcome, TestResult, TestTool};
use aide_ui::Rect;
use std::collections::HashMap;
use std::sync::Arc;

/// Height of the line with the counts.
const HEAD: f32 = 28.0;
const MIN_LIST: f32 = 220.0;
const MIN_OUTPUT: f32 = 260.0;
const SHARE: f32 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TestRow {
    /// What tests belong to: a program, a package, a file.
    Group(usize),
    /// A test, by its place in the list.
    Test(usize),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct TestCounts {
    pub failed: usize,
    pub passed: usize,
    pub skipped: usize,
    pub running: usize,
}

impl TestCounts {
    pub(super) fn of<'a>(tests: impl Iterator<Item = &'a TestResult>) -> Self {
        let mut counts = Self::default();
        tests.for_each(|test| counts.add(test.outcome));
        counts
    }

    fn add(&mut self, outcome: TestOutcome) {
        let count = match outcome {
            TestOutcome::Failed => &mut self.failed,
            TestOutcome::Passed => &mut self.passed,
            TestOutcome::Skipped => &mut self.skipped,
            TestOutcome::Running => &mut self.running,
        };
        *count += 1;
    }

    pub(crate) fn all(&self) -> usize {
        self.failed + self.passed + self.skipped + self.running
    }

    /// How a group of them stands as a whole.
    pub(crate) fn outcome(&self) -> TestOutcome {
        match () {
            _ if self.running > 0 => TestOutcome::Running,
            _ if self.failed > 0 => TestOutcome::Failed,
            _ if self.passed > 0 => TestOutcome::Passed,
            _ => TestOutcome::Skipped,
        }
    }

    /// `2 failed, 31 passed`.
    pub(crate) fn text(&self) -> String {
        let all = [(self.failed, "failed"), (self.passed, "passed"), (self.skipped, "skipped"), (self.running, "running")];
        all.iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{count} {what}")).collect::<Vec<_>>().join(", ")
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Group {
    pub name: Arc<str>,
    pub tests: Vec<usize>,
    pub counts: TestCounts,
    pub open: bool,
    /// It is a file that was told as a whole, and a row by itself.
    whole: bool,
}

/// Where the parts of the window are in the last frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct TestRects {
    pub head: Rect,
    pub list: Rect,
    pub splitter: Rect,
    pub output: Rect,
    /// All of it.
    pub body: Rect,
}

impl TestRects {
    pub(super) fn new(body: Rect, share: f32) -> Self {
        let mut output = body;
        let widest = (body.w - MIN_OUTPUT).max(MIN_LIST);
        let mut list = output.take_left((body.w * share).clamp(MIN_LIST, widest).round());
        let splitter = Rect::new(list.right() - 3.0, list.y, 6.0, list.h);
        Self { head: list.take_top(HEAD), list, splitter, output, body }
    }
}

/// How the list is shown.
#[derive(Debug, Clone)]
pub(crate) struct TestView {
    pub rows: Vec<TestRow>,
    pub groups: Vec<Group>,
    pub counts: TestCounts,
    pub selected: Option<TestRow>,
    pub scroll: usize,
    /// Only the tests that failed are listed.
    pub failed_only: bool,
    /// The groups the user opened or closed.
    chosen: HashMap<Arc<str>, bool>,
    /// The keys are for the list, not for the output beside it.
    pub has_keys: bool,
    /// The part of the width it takes.
    pub share: f32,
    pub rects: TestRects,
    /// The rows are not those of the tests any more.
    pub(super) stale: bool,
}

impl Default for TestView {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            groups: Vec::new(),
            counts: TestCounts::default(),
            selected: None,
            scroll: 0,
            failed_only: false,
            chosen: HashMap::new(),
            has_keys: false,
            share: SHARE,
            rects: TestRects::default(),
            stale: true,
        }
    }
}

impl TestView {
    /// That of an empty list, shown in the same way.
    pub(super) fn emptied(&self) -> Self {
        Self { failed_only: self.failed_only, share: self.share, rects: self.rects, has_keys: self.has_keys, ..Self::default() }
    }

    /// Groups whose tests run again stay open, however these end.
    pub(super) fn keep_open(&mut self, groups: impl Iterator<Item = Arc<str>>) {
        self.chosen.extend(groups.map(|group| (group, true)));
    }

    /// Opens or closes a group; false when it was so already.
    pub(super) fn set_open(&mut self, number: usize, open: bool) -> bool {
        let Some(group) = self.groups.get(number).filter(|group| group.open != open) else {
            return false;
        };
        self.chosen.insert(group.name.clone(), open);
        self.stale = true;
        true
    }

    pub(super) fn position(&self, row: TestRow) -> Option<usize> {
        self.rows.iter().position(|other| *other == row)
    }

    /// The group a test is in.
    pub(super) fn group_of(&self, test: usize) -> Option<usize> {
        self.groups.iter().position(|group| group.tests.contains(&test))
    }
}

/// What the tests belong to, in the order in which each was told first.
fn grouped(listed: &[Listed]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut numbers: HashMap<&str, usize> = HashMap::new();

    for (at, Listed { test, .. }) in listed.iter().enumerate() {
        let whole = test.tool == TestTool::File;
        let name = if whole { &test.name } else { &*test.group };
        let number = *numbers.entry(name).or_insert_with(|| {
            groups.push(Group { name: if whole { name.into() } else { test.group.clone() }, whole, ..Group::default() });
            groups.len() - 1
        });
        groups[number].tests.push(at);
        groups[number].counts.add(test.outcome);
    }

    groups
}

impl TestList {
    /// Makes the rows again when the tests have changed.
    pub(crate) fn refresh_rows(&mut self) {
        if !std::mem::take(&mut self.view.stale) {
            return;
        }

        let mut groups = grouped(&self.listed);
        let (headed, mut rows) = (groups.len() > 1, Vec::new());
        let counts = TestCounts::of(self.iter());

        for (number, group) in groups.iter_mut().enumerate() {
            // What went well is a line; what did not is shown.
            group.open = self.view.chosen.get(&group.name).copied().unwrap_or(group.counts.failed > 0);
            let mut shown = group.tests.iter().copied().filter(|at| !self.view.failed_only || self.listed[*at].is_failure()).peekable();

            if headed && !group.whole {
                let Some(_) = shown.peek() else {
                    continue;
                };
                rows.push(TestRow::Group(number));
            }

            if group.open || group.whole || !headed {
                rows.extend(shown.map(TestRow::Test));
            }
        }

        let view = &mut self.view;
        (view.groups, view.rows, view.counts) = (groups, rows, counts);
    }

    /// Whether the tests are listed below what they belong to.
    pub(crate) fn is_headed(&self) -> bool {
        self.view.groups.len() > 1
    }

    /// Whether a test is a row below its group, and not one by itself.
    pub(crate) fn is_nested(&self, at: usize) -> bool {
        self.is_headed() && self.get(at).is_some_and(|test| test.tool != TestTool::File)
    }

    /// The tests a row stands for.
    pub(super) fn tests_of(&self, row: TestRow) -> Vec<usize> {
        match row {
            TestRow::Test(at) => vec![at],
            TestRow::Group(number) => self.view.groups.get(number).map(|group| group.tests.clone()).unwrap_or_default(),
        }
    }
}
