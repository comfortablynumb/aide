//! What can be done with the list of tests: selecting, which shows what
//! the run said about a test, and running some of them again.

use super::rows::TestRects;
use super::{Show, TestRow};
use crate::ide::{Focus, Ide};
use crate::target::Target;
use crate::util::{count_of, reveal, rows_in, truncate};
use aide_runner::{some_tests, RunConfig, TestOutcome, TestResult};
use aide_ui::Rect;
use std::ops::Range;

/// Letters of the name of a test that the status bar shows.
const LONGEST_NAME: usize = 60;

impl Ide {
    /// Whether the list is beside the output of the run.
    pub(crate) fn shows_tests(&self) -> bool {
        self.run.tests.is_shown() && self.run.console.full_screen().is_none()
    }

    /// Whether the keys are for the list.
    pub(crate) fn in_tests(&self) -> bool {
        self.run.tests.view.has_keys && self.shows_tests() && self.focus == Focus::Panel("run".into())
    }

    /// Lays out the Run window in `body`; returns what the output gets.
    pub(crate) fn layout_tests(&mut self, body: Rect) -> Rect {
        if !self.shows_tests() {
            return body;
        }

        let row = self.metrics.row;
        let tests = &mut self.run.tests;
        tests.refresh_rows();
        let view = &mut tests.view;
        view.rects = TestRects::new(body, view.share);
        view.scroll = view.scroll.min(view.rows.len().saturating_sub(rows_in(view.rects.list, row)));
        view.rects.output
    }

    /// Gives the list the keyboard.
    pub(crate) fn focus_tests(&mut self) {
        self.focus = Focus::Panel("run".into());
        self.run.tests.view.has_keys = true;
        self.request_redraw();
    }

    /// The lines of the output that are about a test.
    pub(crate) fn test_output(&self, at: usize) -> Option<Range<usize>> {
        let lines = self.run.output.iter().map(|line| line.text.as_str());
        let found = self.run.tests.get(at)?.details(lines)?;
        Some(found.start..found.end.min(self.run.output.len()))
    }

    /// Selects a row, and shows what the run said about its test.
    pub(crate) fn select_test_row(&mut self, index: usize) {
        let row_height = self.metrics.row;
        let view = &mut self.run.tests.view;
        let Some(row) = view.rows.get(index).copied() else {
            return;
        };
        view.selected = Some(row);
        view.scroll = reveal(view.scroll, index, rows_in(view.rects.list, row_height));
        self.request_redraw();

        let TestRow::Test(at) = row else {
            return;
        };
        let Some(lines) = self.test_output(at) else {
            return self.drop_panel_selection("run");
        };
        let state = self.panels.entry("run".into()).or_default();
        (state.selected, state.anchor) = (Some(lines.start), None);
        (state.scroll, state.detached) = (lines.start, true);
    }

    /// Selects a test wherever it is: its group is opened.
    pub(crate) fn reveal_test(&mut self, at: usize) {
        let tests = &mut self.run.tests;
        tests.refresh_rows();

        if tests.view.position(TestRow::Test(at)).is_none() {
            let group = tests.view.group_of(at);
            group.map(|group| tests.view.set_open(group, true));
            tests.view.failed_only &= tests.get(at).is_some_and(|test| test.outcome == TestOutcome::Failed);
            tests.view.stale = true;
            tests.refresh_rows();
        }

        if let Some(index) = self.run.tests.view.position(TestRow::Test(at)) {
            self.select_test_row(index);
        }
    }

    /// The test selected in the list.
    pub(crate) fn selected_test(&self) -> Option<usize> {
        match self.run.tests.view.selected? {
            TestRow::Test(at) => Some(at),
            TestRow::Group(_) => None,
        }
    }

    /// A press on a part of the list; false when `target` is not one.
    pub(crate) fn click_tests(&mut self, target: &Option<Target>, clicks: u8) -> bool {
        let Some(target) = target.as_ref().filter(|target| target.is_tests()) else {
            self.run.tests.view.has_keys = false;
            return false;
        };
        self.focus_tests();

        match *target {
            Target::TestRow(index) => self.click_test_row(index, clicks),
            Target::TestAgain(index) => {
                self.select_test_row(index);
                let done = self.run_selected_tests();
                self.status_of(done);
            }
            Target::TestSplitter => self.input.dragging = Some(target.clone()),
            _ => {}
        }

        true
    }

    /// A click opens or closes a group. Of a test it shows where it is;
    /// with two, the editor gets the keyboard.
    fn click_test_row(&mut self, index: usize, clicks: u8) {
        self.select_test_row(index);

        match self.run.tests.view.selected {
            Some(TestRow::Group(number)) => self.open_test_group(number, None),
            Some(TestRow::Test(_)) => self.open_selected_test(if clicks >= 2 { Show::Open } else { Show::Look }),
            None => {}
        }
    }

    /// Opens or closes a group; the other of both without `open`.
    pub(super) fn open_test_group(&mut self, number: usize, open: Option<bool>) {
        let tests = &mut self.run.tests;
        let open = open.unwrap_or_else(|| tests.view.groups.get(number).is_some_and(|group| !group.open));

        if tests.view.set_open(number, open) {
            tests.refresh_rows();
            self.request_redraw();
        }
    }

    pub(crate) fn scroll_tests(&mut self, delta: isize) {
        let view = &mut self.run.tests.view;
        view.scroll = view.scroll.saturating_add_signed(delta);
        self.request_redraw();
    }

    pub(crate) fn drag_test_splitter(&mut self, x: f32) {
        let view = &mut self.run.tests.view;
        let body = view.rects.body;

        if body.w > 0.0 {
            view.share = ((x - body.x) / body.w).clamp(0.1, 0.8);
        }
    }

    pub(crate) fn toggle_failed_only(&mut self) -> bool {
        let view = &mut self.run.tests.view;
        view.failed_only = !view.failed_only;
        view.stale = true;
        self.request_redraw();
        self.run.tests.view.failed_only
    }

    /// The configuration that runs some tests of the list again.
    pub(crate) fn tests_config(&self, chosen: Vec<usize>) -> Result<RunConfig, String> {
        let tested = self.run.tested.as_ref().ok_or("no tests have run yet")?;
        let tests: Vec<&TestResult> = chosen.iter().filter_map(|at| self.run.tests.get(*at)).collect();
        let name = match &tests[..] {
            [] => return Err("no test is selected".to_string()),
            [one] => truncate(one.title().0, LONGEST_NAME),
            _ => count_of(tests.len(), "test", "s"),
        };
        let config = some_tests(tested, &tests, self.run.tests.commands())?;
        Ok(RunConfig { name, again: Some(chosen), ..config })
    }

    /// Runs the selected test again, or those of the selected group.
    pub(crate) fn run_selected_tests(&mut self) -> Result<(), String> {
        let chosen = self.run.tests.view.selected.map(|row| self.run.tests.tests_of(row)).unwrap_or_default();
        let config = self.tests_config(chosen)?;
        self.start_config(config);
        Ok(())
    }

    /// The run has ended: the first test that failed is shown, unless the
    /// user is looking at another.
    pub(crate) fn show_first_failure(&mut self) {
        let chosen = self.run.tests.view.selected;

        if !self.shows_tests() || chosen.is_some_and(|row| matches!(row, TestRow::Group(_))) {
            return;
        }

        if let Some(at) = self.selected_test().or_else(|| self.run.tests.failed().first().copied()) {
            self.reveal_test(at);
        }
    }

    /// Goes to the next test that failed, or to the one before; after the
    /// last comes the first.
    pub(crate) fn go_to_failed(&mut self, forward: bool) -> Result<(), String> {
        self.run.tests.refresh_rows();
        let order: Vec<usize> = self.run.tests.view.groups.iter().flat_map(|group| group.tests.iter().copied()).collect();
        let failed = |at: &&usize| self.run.tests.get(**at).is_some_and(|test| test.outcome == TestOutcome::Failed);
        let here = self.selected_test().and_then(|at| order.iter().position(|other| *other == at));
        let next = match (forward, here) {
            (true, here) => order.iter().skip(here.map_or(0, |here| here + 1)).chain(&order).find(failed),
            (false, here) => order[..here.unwrap_or(0)].iter().rev().chain(order.iter().rev()).find(failed),
        };
        let at = *next.ok_or("no test failed in the last run")?;
        self.dock.show("run");
        self.reveal_test(at);
        self.open_test(at, Show::Look);
        Ok(())
    }

    /// The full name of the selected test, or of the selected group.
    pub(crate) fn selected_test_name(&self) -> Option<String> {
        let tests = &self.run.tests;

        match tests.view.selected? {
            TestRow::Test(at) => tests.get(at).map(|test| test.name.clone()),
            TestRow::Group(number) => tests.view.groups.get(number).map(|group| group.name.to_string()),
        }
    }

    pub(crate) fn copy_test_name(&mut self) -> Result<(), String> {
        let name = self.selected_test_name().ok_or("no test is selected")?;
        self.services.clipboard.set(&name);
        self.set_status(format!("Copied {}", truncate(&name, LONGEST_NAME)));
        Ok(())
    }

    /// What the tooltip of a row says.
    pub(crate) fn test_tip(&self, target: &Target) -> Option<String> {
        let view = &self.run.tests.view;

        match *target {
            Target::TestAgain(_) => self.command_tip("test.run_selected"),
            Target::TestRow(index) => match *view.rows.get(index)? {
                TestRow::Group(number) => view.groups.get(number).map(|group| format!("{}\n{}", group.name, group.counts.text())),
                TestRow::Test(at) => self.run.tests.get(at).map(|test| {
                    let time = test.millis.map(|millis| format!(" in {}", crate::util::duration(millis))).unwrap_or_default();
                    let group = if test.group.is_empty() { String::new() } else { format!("\n{}", test.group) };
                    format!("{}{group}\n{}{time}", test.name, crate::util::capitalized(outcome_name(test.outcome)))
                }),
            },
            _ => None,
        }
    }
}

pub(crate) fn outcome_name(outcome: TestOutcome) -> &'static str {
    match outcome {
        TestOutcome::Passed => "passed",
        TestOutcome::Failed => "failed",
        TestOutcome::Skipped => "skipped",
        TestOutcome::Running => "running",
    }
}
