//! The tests of the last run beside its output: how many ended in which
//! way, then a row for each.

use super::git::{paint_text_button, TextButton};
use super::icons::Icon;
use super::painter::Painter;
use crate::ide::Ide;
use crate::target::Target;
use crate::test_list::{outcome_name, TestRow};
use crate::util::{duration, rows_in};
use aide_runner::TestOutcome;
use aide_ui::{Color, Rect};

const PADDING: f32 = 8.0;
const INDENT: f32 = 14.0;
/// Width of a mark, and of the button that runs a test again.
const MARK: f32 = 18.0;
const AGAIN: f32 = 22.0;

pub(super) fn paint(ide: &Ide, painter: &mut Painter) {
    let view = &ide.run.tests.view;
    let rects = view.rects;
    painter.scene.hit(Rect::new(rects.head.x, rects.head.y, rects.head.w, rects.body.h), Target::TestPane);
    paint_head(ide, painter, rects.head);

    let row = painter.metrics.row;

    for (slot, (index, shown)) in view.rows.iter().enumerate().skip(view.scroll).take(rows_in(rects.list, row)).enumerate() {
        let place = Rect::new(rects.list.x, rects.list.y + slot as f32 * row, rects.list.w - 1.0, row).intersect(&rects.list);

        if view.selected == Some(*shown) {
            painter.fill(place, if ide.in_tests() { painter.theme.selection } else { painter.theme.hover });
        }

        paint_row(ide, painter, place, (index, *shown));
    }

    if view.rows.is_empty() {
        let place = Rect::new(rects.list.x, rects.list.y + 4.0, rects.list.w, row).intersect(&rects.list);
        painter.ui_text(place, place.x + PADDING, "No test failed", painter.theme.text_dim);
    }

    painter.fill(Rect::new(rects.splitter.x + 2.0, rects.body.y, 1.0, rects.body.h), painter.theme.border);
    painter.scene.hit(rects.splitter, Target::TestSplitter);
}

/// The mark of something that was tested, and its colour.
pub(super) fn mark_of(painter: &Painter, outcome: TestOutcome) -> (Icon, Color) {
    match outcome {
        TestOutcome::Passed => (Icon::Check, painter.theme.success),
        TestOutcome::Failed => (Icon::Cross, painter.theme.error),
        TestOutcome::Skipped => (Icon::Skipped, painter.theme.text_dim),
        TestOutcome::Running => (Icon::Dots, painter.theme.accent),
    }
}

/// How many tests ended in which way, and the filter.
fn paint_head(ide: &Ide, painter: &mut Painter, head: Rect) {
    let view = &ide.run.tests.view;
    let counts = view.counts;
    let label = "Failed Only";
    let button = Rect::new(head.right() - painter.ui_width(label) - 24.0, head.y, 0.0, head.h);
    let clip = Rect::new(head.x, head.y, (button.x - head.x - 4.0).max(0.0), head.h);
    let mut x = head.x + PADDING;
    painter.scene.node("test-counts", &counts.text(), clip);

    for (count, outcome) in [
        (counts.failed, TestOutcome::Failed),
        (counts.passed, TestOutcome::Passed),
        (counts.skipped, TestOutcome::Skipped),
        (counts.running, TestOutcome::Running),
    ] {
        let text = count.to_string();
        let width = MARK + painter.ui_width(&text) + 10.0;

        if count == 0 || x + width > clip.right() {
            continue;
        }

        let (icon, color) = mark_of(painter, outcome);
        painter.icon(Rect::new(x, head.y, 16.0, head.h), icon, color);
        painter.ui_text(clip, x + MARK, &text, painter.theme.text);
        x += width;
    }

    paint_text_button(painter, head, button.x, &TextButton { label, command: "test.toggle_failed_only", enabled: true, active: view.failed_only });
    painter.fill(Rect::new(head.x, head.bottom() - 1.0, head.w, 1.0), painter.theme.border);
}

/// What a row says: its mark, its name with what it is in, and at the
/// right its time or its counts.
pub(super) struct Row<'a> {
    pub outcome: TestOutcome,
    pub name: &'a str,
    /// Dimmed, behind the name.
    pub within: &'a str,
    pub right: String,
}

fn paint_row(ide: &Ide, painter: &mut Painter, place: Rect, (index, shown): (usize, TestRow)) {
    let tests = &ide.run.tests;
    let target = Target::TestRow(index);

    match shown {
        TestRow::Group(number) => {
            let Some(group) = tests.view.groups.get(number) else {
                return;
            };
            painter.widget(place, target.clone(), "test-group", &format!("{} ({})", group_title(&group.name), group.counts.text()));
            let chevron = if group.open { Icon::ChevronDown } else { Icon::ChevronRight };
            painter.icon(Rect::new(place.x + 2.0, place.y, 16.0, place.h).intersect(&place), chevron, painter.theme.text_dim);
            let (failed, all) = (group.counts.failed, group.counts.all());
            let right = if failed > 0 { format!("{failed} of {all} failed") } else { all.to_string() };
            let row = Row { outcome: group.counts.outcome(), name: group_title(&group.name), within: "", right };
            paint_texts(painter, (place, place.x + 2.0 + MARK), &row);
        }
        TestRow::Test(at) => {
            let Some(test) = tests.get(at) else {
                return;
            };
            painter.widget(place, target.clone(), "test", &format!("{} ({})", test.name, outcome_name(test.outcome)));
            let (name, within) = test.title();
            let row = Row { outcome: test.outcome, name, within, right: test.millis.map(duration).unwrap_or_default() };
            let depth = if tests.is_nested(at) { INDENT + 6.0 } else { 0.0 };
            paint_texts(painter, (place, place.x + 4.0 + depth), &row);
        }
    }

    let again = Target::TestAgain(index);

    if painter.hot == Some(&target) || painter.hot == Some(&again) || tests.view.selected == Some(shown) {
        let button = Rect::new(place.right() - AGAIN, place.y, AGAIN, place.h).intersect(&place);
        painter.icon(button, Icon::Run, painter.theme.success);
        painter.widget(button, again, "button", "Run again");
    }
}

fn group_title(name: &str) -> &str {
    if name.is_empty() {
        "Other tests"
    } else {
        name
    }
}

pub(super) fn paint_texts(painter: &mut Painter, (place, x): (Rect, f32), row: &Row) {
    let (icon, color) = mark_of(painter, row.outcome);
    painter.icon(Rect::new(x, place.y, 16.0, place.h).intersect(&place), icon, color);
    let width = painter.ui_width(&row.right);
    let right = place.right() - AGAIN - 2.0 - width;
    painter.ui_text(place, right, &row.right, painter.theme.text_dim);
    let clip = Rect::new(place.x, place.y, (right - 8.0 - place.x).max(0.0), place.h);
    let name = x + MARK;
    let failed = row.outcome == TestOutcome::Failed;
    painter.ui_text(clip, name, row.name, if failed { painter.theme.error } else { painter.theme.text });

    if !row.within.is_empty() {
        painter.ui_text(clip, name + painter.ui_width(row.name) + 8.0, row.within, painter.theme.text_dim);
    }
}
