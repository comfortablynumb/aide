//! Paints the diff of the Git tool window: a read-only view of the file
//! with its line numbers before and after, added lines green, removed red.

use super::compare::Sides;
use super::git::{paint_check, paint_text_button, TextButton, CHECK};
use super::painter::Painter;
use crate::git::{GitPane, GitTab};
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Color, Point, Rect, TextSpan};
use aide_vcs::{Check, DiffRow, LineKind};

const PADDING: f32 = 10.0;
/// What is free between the buttons of a change and the edge.
const BESIDE: f32 = 6.0;
/// Characters of a line that are drawn.
const MAX_LINE: usize = 400;

/// Where the columns of a row are.
#[derive(Clone, Copy)]
struct Columns {
    /// Characters of the widest line number.
    digits: usize,
    /// Width of one number column.
    number: f32,
    /// Where the `+` or `-` stands; the text follows it.
    mark: f32,
    /// Where the text ends.
    end: f32,
}

fn columns(painter: &Painter, area: Rect, rows: &[DiffRow]) -> Columns {
    let last = rows.iter().filter_map(|row| row.old_line.max(row.new_line)).max().unwrap_or(1);
    let digits = last.to_string().len().max(3);
    let number = (digits as f32 + 1.5) * painter.metrics.cell;
    Columns { digits, number, mark: area.x + number * 2.0 + 6.0, end: area.right() }
}

pub(super) fn paint(ide: &Ide, painter: &mut Painter) {
    let ui = &ide.vcs.ui;
    let area = ui.rects.content;
    paint_header(ide, painter, ui.rects.header);
    painter.fill(area, painter.theme.editor_bg);
    painter.scene.hit(area, Target::GitPane(GitPane::Content));
    painter.scene.node("git-diff", ui.diff.path.as_deref().unwrap_or(""), area);

    if let Some(note) = note_of(ide) {
        let place = Rect::new(area.x, area.y + 6.0, area.w, painter.metrics.row).intersect(&area);
        return painter.ui_text(place, place.x + PADDING, &note, painter.theme.text_dim);
    }

    if !ui.diff.sides.is_empty() {
        return paint_sides(ide, painter, area);
    }

    let line = painter.metrics.line;
    let columns = columns(painter, area, &ui.diff.rows);
    painter.fill(Rect::new(area.x, area.y, columns.number * 2.0, area.h), painter.theme.panel_bg);
    let visible = crate::util::rows_in(area, line) + 1;

    for (slot, row) in ui.diff.rows.iter().skip(ui.content_scroll).take(visible).enumerate() {
        let place = Rect::new(area.x, area.y + slot as f32 * line, area.w, line).intersect(&area);
        let change = ui.diff.starts.binary_search(&(ui.content_scroll + slot)).ok();
        let buttons = change.map_or(0.0, |_| buttons_width(ide, painter));
        paint_row(painter, place, (row, Columns { end: area.right() - buttons, ..columns }));

        if let Some(change) = change {
            paint_buttons(ide, painter, place, change);
        }
    }
}

/// How much of the first line of a change its buttons take, which are
/// the same for every change.
fn buttons_width(ide: &Ide, painter: &Painter) -> f32 {
    let (first, second) = match ide.vcs.ui.tab {
        GitTab::Agent => agent_change_widths(painter),
        _ if ide.vcs.ui.diff.staged.is_empty() => return 0.0,
        _ => change_widths(painter),
    };
    first + second + BESIDE
}

/// What can be done with a change, at the end of its first line.
fn paint_buttons(ide: &Ide, painter: &mut Painter, row: Rect, change: usize) {
    match ide.vcs.ui.tab {
        GitTab::Agent => paint_agent_change_buttons(painter, row, change),
        _ => paint_change_buttons(painter, row, (change, ide.vcs.ui.diff.staged.get(change).copied())),
    }
}

fn agent_change_widths(painter: &Painter) -> (f32, f32) {
    (painter.ui_width("Keep") + 16.0, painter.ui_width("Undo") + 16.0)
}

/// Keep and Undo for a change of the agent.
fn paint_agent_change_buttons(painter: &mut Painter, row: Rect, change: usize) {
    if row.h < CHECK {
        return;
    }

    let (keep, undo) = agent_change_widths(painter);
    let area = Rect::new(row.right() - keep - undo - BESIDE, row.y, keep + undo, row.h).intersect(&row);
    painter.fill(area, painter.theme.popup_bg);
    let (left, right) = (Rect::new(area.x, area.y, keep, area.h).intersect(&row), Rect::new(area.x + keep, area.y, undo, area.h).intersect(&row));
    painter.ui_text_centered(left, "Keep", painter.theme.success);
    painter.widget(left, Target::AgentKeepChange(change), "button", &format!("Keep change {}", change + 1));
    painter.ui_text_centered(right, "Undo", painter.theme.error);
    painter.widget(right, Target::AgentUndoChange(change), "button", &format!("Undo change {}", change + 1));
}

/// The last commit on the left, the file on the right.
fn paint_sides(ide: &Ide, painter: &mut Painter, area: Rect) {
    let ui = &ide.vcs.ui;
    let (diff, line) = (&ui.diff, painter.metrics.line);
    let (rows, sides, scroll, column) = (&diff.rows, &diff.sides, ui.content_scroll, ui.content_column);
    let buttons = (&diff.starts[..], buttons_width(ide, painter));
    super::compare::paint_rows(painter, area, &Sides { rows, sides, scroll, column, buttons });

    for (change, start) in diff.starts.iter().enumerate().filter(|(_, start)| **start >= ui.content_scroll) {
        let y = area.y + (start - ui.content_scroll) as f32 * line;

        if y >= area.bottom() {
            break;
        }

        paint_buttons(ide, painter, Rect::new(area.x, y, area.w, line).intersect(&area), change);
    }
}

fn change_widths(painter: &Painter) -> (f32, f32) {
    (painter.ui_width("Stage") + CHECK + 18.0, painter.ui_width("Roll Back") + 14.0)
}

/// At the end of the first line of a change: whether it goes into the
/// next commit, and a way to undo it. Nothing for files that only go in
/// as a whole.
fn paint_change_buttons(painter: &mut Painter, row: Rect, (change, staged): (usize, Option<bool>)) {
    let Some(staged) = staged.filter(|_| row.h >= CHECK) else {
        return;
    };
    let (stage, undo) = change_widths(painter);
    let area = Rect::new(row.right() - stage - undo - BESIDE, row.y, stage + undo, row.h).intersect(&row);
    painter.fill(area, painter.theme.popup_bg);
    let (left, right) = (Rect::new(area.x, area.y, stage, area.h).intersect(&row), Rect::new(area.x + stage, area.y, undo, area.h).intersect(&row));
    let check = Rect::new(left.x + 6.0, left.y + ((left.h - CHECK) / 2.0).round(), CHECK, CHECK).intersect(&row);
    paint_check(painter, check, if staged { Check::On } else { Check::Off });
    painter.ui_text(left, check.right() + 6.0, "Stage", painter.theme.text);
    painter.widget(left, Target::GitStageChange(change), "checkbox", &format!("Stage change {}", change + 1));
    painter.ui_text_centered(right, "Roll Back", painter.theme.text);
    painter.widget(right, Target::GitRollbackChange(change), "button", &format!("Roll back change {}", change + 1));
}

/// What stands in place of the rows.
fn note_of(ide: &Ide) -> Option<String> {
    let diff = &ide.vcs.ui.diff;

    match (&diff.path, &diff.note) {
        (_, Some(note)) => Some(note.clone()),
        (None, None) => Some("Select a file on the left to see what changed in it".to_string()),
        (Some(_), None) => None,
    }
}

fn paint_header(ide: &Ide, painter: &mut Painter, header: Rect) {
    let ui = &ide.vcs.ui;
    let mut x = header.x + PADDING;

    if let Some(path) = &ui.diff.path {
        painter.ui_text(header, x, path, painter.theme.text);
        x += painter.ui_width(path) + 14.0;
        let (added, removed) = (format!("+{}", ui.diff.added), format!("-{}", ui.diff.removed));
        painter.ui_text(header, x, &added, painter.theme.success);
        x += painter.ui_width(&added) + 8.0;
        painter.ui_text(header, x, &removed, painter.theme.error);
        x += painter.ui_width(&removed) + 14.0;
    }

    let shown = ui.diff.path.is_some();
    let buttons = [
        TextButton { label: "Previous", command: "vcs.previous_change", enabled: shown, active: false },
        TextButton { label: "Next", command: "vcs.next_change", enabled: shown, active: false },
        TextButton { label: "Side by Side", command: "vcs.toggle_side_by_side", enabled: true, active: ide.git_side_by_side() },
        TextButton { label: "Whole File", command: "vcs.toggle_whole_file", enabled: true, active: ui.whole_file },
        TextButton { label: "Open", command: "vcs.open_change", enabled: shown, active: false },
    ];
    let width: f32 = buttons.iter().map(|button| painter.ui_width(button.label) + 18.0).sum();
    let mut at = (header.right() - width - 4.0).max(x);

    for button in &buttons {
        at = paint_text_button(painter, header, at, button);
    }

    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
}

fn tint(painter: &Painter, kind: LineKind) -> Option<Color> {
    match kind {
        LineKind::Added => Some(painter.theme.success.with_alpha(46)),
        LineKind::Removed => Some(painter.theme.error.with_alpha(46)),
        LineKind::Hunk => Some(painter.theme.hover),
        LineKind::Same => None,
    }
}

fn paint_row(painter: &mut Painter, place: Rect, (row, columns): (&DiffRow, Columns)) {
    if let Some(color) = tint(painter, row.kind) {
        painter.fill(place, color);
    }

    if row.kind == LineKind::Hunk {
        let text = TextSpan { text: row.text.clone(), color: painter.theme.text_dim };
        return painter.code_line(Point::new(columns.mark, place.y), place, vec![text]);
    }

    let number = |line: Option<usize>| line.map_or(String::new(), |line| format!("{line:>width$}", width = columns.digits));
    let dim = if row.kind == LineKind::Same { painter.theme.gutter_text } else { painter.theme.text_dim };

    for (slot, line) in [row.old_line, row.new_line].into_iter().enumerate() {
        let origin = Point::new(place.x + slot as f32 * columns.number + painter.metrics.cell / 2.0, place.y);
        painter.code_line(origin, place, vec![TextSpan { text: number(line), color: dim }]);
    }

    let (mark, color) = match row.kind {
        LineKind::Added => ("+", painter.theme.success),
        LineKind::Removed => ("-", painter.theme.error),
        _ => (" ", painter.theme.text),
    };
    let text = crate::util::truncate(&row.text, MAX_LINE).replace('\t', "    ");
    let spans = vec![TextSpan { text: format!("{mark} "), color }, TextSpan { text, color: painter.theme.text }];
    let clip = Rect::new(place.x, place.y, columns.end - place.x, place.h);
    painter.code_line(Point::new(columns.mark, place.y), clip, spans);
}
