//! Paints the Log tab of the Git tool window: the commits with the
//! actions on the selected one, or the plan of an interactive rebase.

use super::git::{paint_text_button, TextButton};
use super::painter::Painter;
use crate::git::{GitPane, GitTab, Planning};
use crate::ide::{Focus, Ide};
use crate::target::Target;
use aide_ui::{Color, Rect};
use aide_vcs::{PlannedCommit, Step};

const PADDING: f32 = 10.0;
/// Room for what becomes of a commit.
const STEP_WIDTH: f32 = 74.0;
/// Tags of a commit that are shown.
const MOST_TAGS: usize = 3;

pub(super) fn paint(ide: &Ide, painter: &mut Painter) {
    let rects = ide.vcs.ui.rects;
    painter.scene.hit(rects.list, Target::GitPane(GitPane::List));

    match &ide.vcs.ui.planning {
        Some(planning) => paint_plan(ide, painter, (rects.list, planning)),
        None => paint_commits(ide, painter, rects.list),
    }

    paint_header(ide, painter, rects.header);
}

fn is_focused(ide: &Ide) -> bool {
    ide.focus == Focus::Panel("git".into()) && ide.vcs.ui.pane == GitPane::List
}

/// The rows in view of a list of `count`: index and place.
fn rows(ide: &Ide, painter: &Painter, (area, count): (Rect, usize)) -> Vec<(usize, Rect)> {
    let row = painter.metrics.row;
    let first = ide.vcs.ui.list_scroll;
    let place = |slot: usize| Rect::new(area.x, area.y + slot as f32 * row, area.w - 1.0, row).intersect(&area);
    (first..count).take(crate::util::rows_in(area, row)).enumerate().map(|(slot, index)| (index, place(slot))).collect()
}

fn select(painter: &mut Painter, place: Rect, focused: bool) {
    painter.fill(place, if focused { painter.theme.selection } else { painter.theme.hover });
}

fn paint_commits(ide: &Ide, painter: &mut Painter, area: Rect) {
    let log = &ide.vcs.ui.log;

    if log.commits.is_empty() {
        let place = Rect::new(area.x, area.y + 6.0, area.w, painter.metrics.row).intersect(&area);
        let note = if log.read { "No commits yet" } else { "Reading the commits\u{2026}" };
        return painter.ui_text(place, place.x + PADDING, note, painter.theme.text_dim);
    }

    for (index, place) in rows(ide, painter, (area, log.commits.len())) {
        let commit = &log.commits[index];

        if log.selected == index {
            select(painter, place, is_focused(ide));
        }

        let indent = PADDING + paint_tags(painter, place, &commit.tags);
        paint_text(painter, (place, indent), (&commit.subject, painter.theme.text), &format!("{}  {}", commit.author, commit.date));
        painter.widget(place, Target::GitCommitRow(index), "commit", &commit.hash);
    }
}

/// The names of a commit before its subject; returns the room they take.
fn paint_tags(painter: &mut Painter, place: Rect, tags: &[String]) -> f32 {
    let mut taken = 0.0;

    for tag in tags.iter().take(MOST_TAGS) {
        let width = painter.ui_width(tag) + 10.0;
        let badge = Rect::new(place.x + PADDING + taken, place.y + 3.0, width, place.h - 6.0).intersect(&place);
        painter.fill(badge, painter.theme.popup_bg);
        painter.ui_text_centered(badge, tag, painter.theme.warning);
        painter.scene.node("tag", tag, badge);
        taken += width + 6.0;
    }

    taken
}

/// The subject from `indent` on and the detail at the right end.
fn paint_text(painter: &mut Painter, (place, indent): (Rect, f32), (subject, color): (&str, Color), detail: &str) {
    let detail_x = (place.right() - painter.ui_width(detail) - PADDING).max(place.x + indent + 110.0);
    let area = Rect::new(place.x, place.y, (detail_x - place.x - 8.0).max(0.0), place.h);
    painter.ui_text(area, place.x + indent, subject, color);
    painter.ui_text(place, detail_x, detail, painter.theme.text_dim);
}

fn step_color(painter: &Painter, step: Step) -> Color {
    match step {
        Step::Pick => painter.theme.text,
        Step::Reword => painter.theme.accent,
        Step::Squash | Step::Fixup => painter.theme.warning,
        Step::Drop => painter.theme.error,
    }
}

fn paint_plan(ide: &Ide, painter: &mut Painter, (area, planning): (Rect, &Planning)) {
    let commits = &planning.plan.commits;

    for (index, place) in rows(ide, painter, (area, commits.len())) {
        if planning.selected == index {
            select(painter, place, is_focused(ide));
        }

        paint_planned(painter, place, (index, &commits[index]));
    }
}

fn paint_planned(painter: &mut Painter, place: Rect, (index, planned): (usize, &PlannedCommit)) {
    painter.widget(place, Target::GitCommitRow(index), "commit", &planned.commit.hash);
    let button = Rect::new(place.x + 4.0, place.y + 2.0, STEP_WIDTH, place.h - 4.0).intersect(&place);
    painter.fill(button, painter.theme.popup_bg);
    let label = format!("{} \u{25BE}", planned.step.title());
    painter.ui_text_centered(button, &label, step_color(painter, planned.step));
    painter.widget(button, Target::GitPlanStep(index), "button", &format!("{} {}", planned.step.title(), planned.commit.hash));
    // What goes into the commit above stands to the right of it.
    let joins = matches!(planned.step, Step::Squash | Step::Fixup);
    let indent = STEP_WIDTH + 14.0 + if joins { 16.0 } else { 0.0 };
    let subject = planned.message.as_ref().and_then(|message| message.lines().next()).unwrap_or(&planned.commit.subject);
    let color = if planned.step == Step::Drop { painter.theme.gutter_text } else { painter.theme.text };
    paint_text(painter, (place, indent), (subject, color), &planned.commit.hash);
}

/// What the header offers: label, command, whether it stands out.
fn buttons(ide: &Ide) -> Vec<(String, &'static str, bool)> {
    let button = |label: &str, command, active| (label.to_string(), command, active);

    match ide.vcs.ui.planning {
        Some(_) => vec![button("Start Rebase", "vcs.rebase_start", true), button("Cancel", "vcs.rebase_cancel", false)],
        None => vec![
            button("Cherry-Pick", "vcs.cherry_pick", false),
            button("Revert", "vcs.revert", false),
            button("New Branch...", "vcs.branch_from_commit", false),
            button("Rebase from Here...", "vcs.rebase_plan", false),
            button(&format!("{} \u{25BE}", ide.vcs.ui.log.of.title()), "vcs.log_prompt", false),
        ],
    }
}

fn paint_header(ide: &Ide, painter: &mut Painter, header: Rect) {
    let title = match &ide.vcs.ui.planning {
        Some(planning) if planning.pushed > 0 => (format!("{} of these commits were pushed already", planning.pushed), painter.theme.warning),
        Some(_) => ("Top to bottom, the oldest first".to_string(), painter.theme.text_dim),
        None => (ide.selected_commit().map(|commit| format!("{}  {}", commit.hash, commit.subject)).unwrap_or_default(), painter.theme.text),
    };
    let buttons = buttons(ide);
    let enabled = !ide.vcs.ui.log.commits.is_empty() && ide.vcs.ui.tab == GitTab::Log;
    let width: f32 = buttons.iter().map(|(label, ..)| painter.ui_width(label) + 18.0).sum();
    let mut at = (header.right() - width - 4.0).max(header.x);
    painter.ui_text(Rect::new(header.x, header.y, (at - header.x - 8.0).max(0.0), header.h), header.x + PADDING, &title.0, title.1);

    for (label, command, active) in &buttons {
        at = paint_text_button(painter, header, at, &TextButton { label, command, enabled, active: *active });
    }

    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
}
