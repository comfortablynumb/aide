//! The tests of the last test run and how they ended, listed beside its
//! output in the Run window. The list grows while the run goes on.
//! Running some of them again changes those in place; a build or a
//! program that runs in between puts the list aside.

mod actions;
mod keys;
mod locate;
mod rows;
#[cfg(test)]
mod tests;

pub(crate) use actions::outcome_name;
pub(crate) use locate::{FoundTest, Show};
pub(crate) use rows::{TestCounts, TestRow, TestView};

use crate::util::hash_of;
use aide_runner::{Action, Place, RunConfig, TestEvent, TestOutcome, TestReader, TestResult, TestTool};
use std::collections::HashMap;
use std::sync::Arc;

/// Lines in which scripts say what they start that are remembered.
const MOST_COMMANDS: usize = 8;

/// A test of the list.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    pub test: TestResult,
    /// How it ended last, while it runs again.
    before: Option<TestOutcome>,
    /// The last run told about it.
    fresh: bool,
}

impl Listed {
    /// Takes what the run says of the test: for the first time, or once
    /// more, as tools do with those that failed.
    fn hear(&mut self, told: TestResult) {
        let old = std::mem::replace(&mut self.test, told);

        if self.test.group.is_empty() {
            self.test.group = old.group;
        }

        if self.fresh {
            self.test.millis = self.test.millis.or(old.millis);
            self.test.place = self.test.place.take().or(old.place);

            // One part that failed is enough.
            if old.outcome == TestOutcome::Failed {
                self.test.outcome = TestOutcome::Failed;
            }
        }

        (self.before, self.fresh) = (None, true);
    }

    fn start_again(&mut self) {
        self.before = Some(self.test.outcome);
        self.test.outcome = TestOutcome::Running;
    }

    /// Whether it failed, and is not known to pass now.
    fn is_failure(&self) -> bool {
        self.before.unwrap_or(self.test.outcome) == TestOutcome::Failed
    }
}

/// Results in lines that a program in a terminal may still change, and
/// the reader as it was before them.
struct Held {
    reader: TestReader,
    events: Vec<TestEvent>,
}

#[derive(Default)]
pub struct TestList {
    listed: Vec<Listed>,
    /// Where each test is in the list, by a number made of its name.
    known: HashMap<u64, usize>,
    reader: TestReader,
    held: Option<Held>,
    /// What scripts said they start: it tells how their tests are chosen.
    commands: Vec<String>,
    /// The tool also names the tests that passed.
    names_passed: bool,
    /// Something else has run since: the list is kept, but not shown.
    aside: bool,
    pub(crate) view: TestView,
}

fn key_of(group: &str, name: &str) -> u64 {
    hash_of(group.bytes().chain([0]).chain(name.bytes()))
}

impl TestList {
    /// Whether the run that is shown has told about tests.
    pub(crate) fn is_shown(&self) -> bool {
        !self.aside && !self.listed.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &TestResult> {
        self.listed.iter().map(|listed| &listed.test)
    }

    pub(crate) fn get(&self, at: usize) -> Option<&TestResult> {
        self.listed.get(at).map(|listed| &listed.test)
    }

    /// The results that the last run told.
    pub fn latest(&self) -> impl Iterator<Item = &TestResult> {
        self.listed.iter().filter(|listed| listed.fresh).map(|listed| &listed.test)
    }

    pub(crate) fn latest_counts(&self) -> TestCounts {
        TestCounts::of(self.latest())
    }

    /// The places of the tests that failed.
    pub(crate) fn failed(&self) -> Vec<usize> {
        (0..self.listed.len()).filter(|at| self.listed[*at].test.outcome == TestOutcome::Failed).collect()
    }

    /// The test called `name`: in full, or else by its own name alone.
    pub(crate) fn called(&self, name: &str) -> Option<usize> {
        let full = self.iter().position(|test| test.name == name || test.id() == name);
        full.or_else(|| self.iter().position(|test| test.title().0 == name || test.function() == name))
    }

    /// What the scripts of the run said they start.
    pub(crate) fn commands(&self) -> impl Iterator<Item = &str> {
        self.commands.iter().map(String::as_str)
    }

    /// A run starts: of some of these tests, of all, or of something else.
    pub(crate) fn begin(&mut self, config: &RunConfig) {
        self.leave_unfinished(false);
        self.reader = TestReader::new(config.action == Action::Test);
        self.held = None;
        self.listed.iter_mut().for_each(|listed| listed.fresh = false);

        match &config.again {
            Some(places) => {
                self.view.keep_open(places.iter().filter_map(|at| Some(self.listed.get(*at)?.test.group.clone())));
                places.iter().for_each(|at| self.listed.get_mut(*at).into_iter().for_each(Listed::start_again));
                self.aside = false;
            }
            None if config.action == Action::Test => {
                self.commands.clear();
                self.forget();
            }
            None => self.aside = true,
        }

        self.view.stale = true;
    }

    fn forget(&mut self) {
        *self = Self { reader: std::mem::take(&mut self.reader), commands: std::mem::take(&mut self.commands), view: self.view.emptied(), ..Self::default() };
    }

    /// Reads a line of the output.
    pub(crate) fn feed(&mut self, line: &str) {
        if (line.starts_with("> ") || line.starts_with("$ ")) && self.commands.len() < MOST_COMMANDS {
            self.commands.push(line.to_string());
        }

        match (self.reader.feed(line), &mut self.held) {
            (Some(event), Some(held)) => held.events.push(event),
            (Some(event), None) => self.hear(event),
            (None, _) => {}
        }
    }

    /// The lines that follow may be taken back: what they say waits.
    pub(crate) fn hold(&mut self) {
        self.held = Some(Held { reader: self.reader.clone(), events: Vec::new() });
    }

    /// Those lines are taken back.
    pub(crate) fn drop_held(&mut self) {
        if let Some(held) = self.held.take() {
            self.reader = held.reader;
        }
    }

    fn hear(&mut self, event: TestEvent) {
        if self.aside {
            self.forget();
        }

        self.view.stale = true;

        match event {
            TestEvent::Ended(test) => self.add(test),
            TestEvent::Belong(group) => self.belong(&group),
            TestEvent::Placed(title, place) => self.place(&title, place),
        }
    }

    pub(crate) fn add(&mut self, mut test: TestResult) {
        self.view.stale = true;
        self.names_passed |= test.outcome == TestOutcome::Passed && test.tool != TestTool::File;

        // Tests of the same file share its name in memory.
        if let Some(last) = self.listed.last().filter(|last| last.test.group == test.group) {
            test.group = last.test.group.clone();
        }

        if test.tool == TestTool::File && self.covers_listed(&test) {
            return;
        }

        let key = key_of(&test.group, &test.name);

        match self.place_of(&test, key) {
            Some(at) => self.listed[at].hear(test),
            None => {
                self.known.insert(key, self.listed.len());
                self.listed.push(Listed { test, before: None, fresh: true });
            }
        }
    }

    /// Where a test goes that is in the list already.
    fn place_of(&mut self, test: &TestResult, key: u64) -> Option<usize> {
        if let Some(at) = self.known.get(&key) {
            return Some(*at);
        }

        // A file that was told as a whole makes room for its first test.
        let file = key_of("", &test.group);
        let whole = self.known.get(&file).copied().filter(|at| self.listed[*at].test.tool == TestTool::File && !test.group.is_empty());

        if let Some(at) = whole {
            self.known.remove(&file);
            self.known.insert(key, at);
            self.listed[at].fresh = false;
            return Some(at);
        }

        if !test.group.is_empty() {
            return None;
        }

        // Go names the package behind its tests: one that runs again is
        // known by its name alone, if no other is called so.
        let mut again = (0..self.listed.len()).filter(|at| self.listed[*at].before.is_some() && self.listed[*at].test.name == test.name);
        again.next().filter(|_| again.next().is_none())
    }

    /// A file told as a whole whose tests are in the list adds nothing but
    /// that those which run again have passed.
    fn covers_listed(&mut self, file: &TestResult) -> bool {
        let mut covers = false;

        for listed in self.listed.iter_mut().filter(|listed| *listed.test.group == *file.name) {
            covers = true;

            if listed.before.is_some() && file.outcome == TestOutcome::Passed {
                listed.hear(TestResult { outcome: TestOutcome::Passed, ..listed.test.clone() });
            }
        }

        covers
    }

    /// The tests at the end of the list, which came without a package,
    /// are of this one.
    fn belong(&mut self, group: &Arc<str>) {
        let waits = |listed: &Listed| listed.test.tool == TestTool::Go && listed.test.group.is_empty();
        let first = self.listed.iter().rposition(|listed| !waits(listed)).map_or(0, |at| at + 1);
        let waiting = self.listed.split_off(first);

        for listed in &waiting {
            self.known.remove(&key_of("", &listed.test.name));
        }

        for listed in waiting {
            self.add(TestResult { group: group.clone(), ..listed.test });
        }
    }

    /// Keeps where a test that failed is.
    fn place(&mut self, title: &str, place: Place) {
        let fits = |test: &TestResult| test.outcome == TestOutcome::Failed && test.place.is_none() && (test.title().0 == title || test.name == title);

        if let Some(listed) = self.listed.iter_mut().find(|listed| listed.fresh && fits(&listed.test)) {
            listed.test.place = Some(Box::new(place));
        }
    }

    /// How the only test of a program ended, which it does not say itself.
    pub(crate) fn judge(&mut self, name: &str, outcome: TestOutcome) {
        match self.listed.iter_mut().find(|listed| listed.before.is_some()) {
            Some(listed) => listed.hear(TestResult { outcome, ..listed.test.clone() }),
            None => self.add(TestResult::new(TestTool::Cpp, name, outcome)),
        }

        self.view.stale = true;
    }

    /// The run has ended, well or not.
    pub(crate) fn finish(&mut self, well: bool) {
        for event in self.held.take().map(|held| held.events).unwrap_or_default() {
            self.hear(event);
        }

        self.leave_unfinished(well);
    }

    /// Tests that were to run again and are not told keep what was known
    /// of them, unless the tool only names those that fail.
    fn leave_unfinished(&mut self, well: bool) {
        let passed = well && !self.names_passed;

        for listed in &mut self.listed {
            let Some(before) = listed.before.take() else {
                continue;
            };
            listed.test.outcome = if passed { TestOutcome::Passed } else { before };
            listed.fresh |= passed;
        }

        self.view.stale = true;
    }
}
