//! Paints the GitHub tab of the Git tool window: the pull request and the
//! checks on the left, and a line about the selected one over its log.

use super::git::{paint_text_button, TextButton};
use super::icons::Icon;
use super::painter::Painter;
use super::test_list::{mark_of, paint_texts, Row};
use crate::git::GitPane;
use crate::github::GitHubRow;
use crate::ide::{Focus, Ide};
use crate::target::Target;
use crate::util::{duration, rows_in};
use aide_runner::TestOutcome;
use aide_ui::{Color, Rect};
use aide_vcs::{CiCheck, CiState, GitHubReport};

const PADDING: f32 = 10.0;
const INDENT: f32 = 12.0;

/// A check is marked as a test is that ended the same way.
fn outcome_of(state: CiState) -> TestOutcome {
    match state {
        CiState::Failed => TestOutcome::Failed,
        CiState::Running => TestOutcome::Running,
        CiState::Passed => TestOutcome::Passed,
        CiState::Skipped => TestOutcome::Skipped,
    }
}

/// How long it took; GitHub tells whole seconds.
fn took(check: &CiCheck) -> Option<String> {
    let seconds = check.seconds.filter(|_| check.state != CiState::Running)?;
    Some(if seconds < 60 { format!("{seconds} s") } else { duration(seconds as f32 * 1000.0) })
}

/// What its service or GitHub says of it beyond that it passed or failed.
fn own_word(check: &CiCheck) -> Option<&str> {
    Some(check.note.as_str()).filter(|note| !note.is_empty() && check.job.is_some())
}

/// How the check ended or what it waits for, and how long it took.
fn about(check: &CiCheck) -> String {
    let state = match check.state {
        CiState::Failed => "failed",
        CiState::Running => "running",
        CiState::Passed => "passed",
        CiState::Skipped => "skipped",
    };
    let after = took(check).map(|took| format!(" after {took}")).unwrap_or_default();
    format!("{}{after}", own_word(check).unwrap_or(state))
}

pub(super) fn paint(ide: &Ide, painter: &mut Painter) {
    let rects = ide.vcs.ui.rects;
    let Some(report) = ide.github_here().and_then(|entry| entry.report.as_ref()) else {
        return;
    };
    painter.scene.hit(rects.list, Target::GitPane(GitPane::List));
    let focused = ide.focus == Focus::Panel("git".into()) && ide.vcs.ui.pane == GitPane::List;
    let (row, selected) = (painter.metrics.row, ide.github_selected());

    for (slot, (index, shown)) in ide.github_rows().into_iter().enumerate().skip(ide.vcs.ui.list_scroll).take(rows_in(rects.list, row)).enumerate() {
        let place = Rect::new(rects.list.x, rects.list.y + slot as f32 * row, rects.list.w - 1.0, row).intersect(&rects.list);

        if selected == Some(index) {
            painter.fill(place, if focused { painter.theme.selection } else { painter.theme.hover });
        }

        paint_row(painter, place, (index, shown, report));
    }

    if report.checks.is_empty() {
        let after = ide.github_rows().len() as f32 * row;
        let place = Rect::new(rects.list.x, rects.list.y + after + 4.0, rects.list.w, row).intersect(&rects.list);
        painter.ui_text(place, place.x + PADDING, "No checks", painter.theme.text_dim);
    }

    paint_header(ide, painter, rects.header);
}

fn paint_row(painter: &mut Painter, place: Rect, (index, shown, report): (usize, GitHubRow, &GitHubReport)) {
    let target = Target::GitHubRow(index);

    match shown {
        GitHubRow::Pull => paint_pull(painter, place, (target, report)),
        GitHubRow::Group(at) => {
            let group = report.checks[at].group.as_str();
            let of_group: Vec<&CiCheck> = report.checks.iter().filter(|check| check.group == group).collect();
            let failed = of_group.iter().filter(|check| check.state == CiState::Failed).count();
            let right = if failed > 0 { format!("{failed} of {} failed", of_group.len()) } else { of_group.len().to_string() };
            painter.widget(place, target, "ci-group", &format!("{group} ({right})"));
            painter.ui_text(place, place.x + PADDING, group, painter.theme.text_dim);
            painter.ui_text(place, place.right() - painter.ui_width(&right) - PADDING, &right, painter.theme.text_dim);
        }
        GitHubRow::Check(at) => {
            let check = &report.checks[at];
            painter.widget(place, target, "ci-check", &format!("{} ({})", check.name, about(check)));
            let right = own_word(check).map(str::to_string).or_else(|| took(check)).unwrap_or_default();
            paint_texts(painter, (place, place.x + INDENT), &Row { outcome: outcome_of(check.state), name: &check.name, within: "", right });
        }
    }
}

fn paint_pull(painter: &mut Painter, place: Rect, (target, report): (Target, &GitHubReport)) {
    let text = place.x + PADDING + 22.0;
    painter.icon(Rect::new(place.x + PADDING, place.y, 16.0, place.h), Icon::Branch, painter.theme.text_dim);
    let Some(pull) = &report.pull else {
        painter.widget(place, target, "pull-request", "No pull request");
        return painter.ui_text(place, text, "No pull request", painter.theme.text_dim);
    };
    let title = format!("#{} {}", pull.number, pull.title);
    painter.widget(place, target, "pull-request", &title);
    let note = pull.note();
    let right = place.right() - painter.ui_width(&note) - PADDING;
    painter.ui_text(place, right, &note, if pull.conflicts { painter.theme.error } else { painter.theme.text_dim });
    painter.ui_text(Rect::new(place.x, place.y, (right - place.x - 8.0).max(0.0), place.h), text, &title, painter.theme.text);
}

fn state_color(painter: &Painter, state: CiState) -> Color {
    mark_of(painter, outcome_of(state)).1
}

/// The selected check and how it went, and at the right why GitHub could
/// not be asked again.
fn paint_header(ide: &Ide, painter: &mut Painter, header: Rect) {
    let trouble = ide.github_here().and_then(|entry| entry.trouble.as_ref()).map(|trouble| trouble.text()).unwrap_or_default();
    let right = header.right() - painter.ui_width(&trouble) - PADDING;
    painter.ui_text(header, right, &trouble, painter.theme.warning);
    let clip = Rect::new(header.x, header.y, (right - header.x - 8.0).max(0.0), header.h);

    if let Some(check) = ide.selected_check() {
        painter.ui_text(clip, clip.x + PADDING, &check.name, painter.theme.text);
        painter.ui_text(clip, clip.x + PADDING + painter.ui_width(&check.name) + 12.0, &about(check), state_color(painter, check.state));
    }

    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
}

/// The buttons of the tab; returns where the next thing may start.
pub(super) fn paint_buttons(ide: &Ide, painter: &mut Painter, toolbar: Rect, start: f32) -> f32 {
    let asking = ide.github_here().is_some_and(|entry| entry.is_asking());
    let button = |(label, command, enabled): (&'static str, &'static str, bool)| TextButton { label, command, enabled, active: asking && label == "Refresh" };
    ide.github_buttons().into_iter().map(button).fold(start, |x, button| paint_text_button(painter, toolbar, x, &button))
}
