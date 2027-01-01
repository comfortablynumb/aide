//! Paints merge conflicts: the two versions tinted in the text, buttons
//! beside the first line of each, and the bar over the editor.

use super::agent::header_button;
use super::editor::EditorFrame;
use super::painter::Painter;
use crate::conflicts::ConflictState;
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Color, Point, Rect};
use aide_vcs::{Conflict, Keep};

const PADDING: f32 = 12.0;
const CHOICES: [(&str, Keep); 3] = [("Accept Current", Keep::Current), ("Accept Incoming", Keep::Incoming), ("Accept Both", Keep::Both)];

/// The bar over the text of a file with conflicts.
pub(crate) fn paint_bar(ide: &Ide, painter: &mut Painter) {
    let (Some(bar), Some(state)) = (ide.geometry.conflict_bar, ide.conflict_state()) else {
        return;
    };
    let theme = painter.theme;
    let (color, notice) = match state {
        ConflictState::Open(left) => (theme.error, format!("{} in this file", crate::util::count_of(left, "merge conflict", "s"))),
        ConflictState::Resolved => (theme.success, "All conflicts of this file are resolved".to_string()),
    };
    let buttons: &[(&str, &str, Color)] = match state {
        ConflictState::Open(_) => &[
            ("Previous", "merge.previous", theme.text),
            ("Next", "merge.next", theme.text),
            ("Three Columns", "merge.open", theme.accent),
            ("Accept Current", "merge.accept_current", theme.success),
            ("Accept Incoming", "merge.accept_incoming", theme.accent),
            ("Accept Both", "merge.accept_both", theme.text),
            ("Compare", "merge.compare", theme.text),
            ("Ask Agent", "agent.resolve_conflict", theme.text),
        ],
        ConflictState::Resolved => &[("Mark as Resolved", "merge.mark_resolved", theme.accent)],
    };
    painter.fill(bar, theme.panel_bg);
    painter.fill(Rect::new(bar.x, bar.y, 3.0, bar.h), color);
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), theme.border);
    painter.scene.hit(bar, Target::DiskBar);
    painter.ui_text(bar, bar.x + PADDING, &notice, color);
    painter.scene.node("conflict-notice", &notice, bar);
    let mut x = bar.x + PADDING + painter.ui_width(&notice) + PADDING;

    for button in buttons {
        x += header_button(painter, Point::new(x, bar.y), bar.h, *button);
    }
}

/// The colour behind a line of a conflict.
fn tint(conflict: &Conflict, line: usize, painter: &Painter) -> Color {
    let (current, incoming) = (painter.theme.success, painter.theme.accent);

    if line == conflict.start {
        current.with_alpha(70)
    } else if line == conflict.end {
        incoming.with_alpha(70)
    } else if conflict.current_lines().contains(&line) {
        current.with_alpha(30)
    } else if conflict.incoming_lines().contains(&line) {
        incoming.with_alpha(30)
    } else {
        painter.theme.hover
    }
}

/// Tints the lines of the conflicts in view, behind the text.
pub(super) fn paint_tints(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    let conflicts = ide.editors.conflicts.of(frame.doc);

    if conflicts.is_empty() {
        return;
    }

    for line in frame.lines() {
        let next = conflicts.partition_point(|conflict| conflict.end < line);

        if let Some(conflict) = conflicts.get(next).filter(|conflict| conflict.contains(line)) {
            let area = Rect::new(frame.text.x, frame.line_y(line, &painter.metrics), frame.text.w, frame.line_height(line, &painter.metrics));
            painter.fill(area.intersect(&frame.text), tint(conflict, line, painter));
        }
    }
}

/// The buttons after the first line of each conflict in view.
pub(super) fn paint_buttons(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    for (index, conflict) in ide.editors.conflicts.of(frame.doc).iter().enumerate() {
        if !frame.is_visible(conflict.start) {
            continue;
        }

        let at = frame.after_text(conflict.start, &painter.metrics);
        let choices = CHOICES.map(|(label, keep)| (label, Target::Conflict { index, keep }));
        let mut x = at.x;

        for (label, target) in choices.into_iter().chain([("Ask Agent", Target::ConflictQuestion(index))]) {
            let area = Rect::new(x, at.y, painter.ui_width(label) + PADDING, painter.metrics.line).intersect(&frame.text);
            painter.ui_text_centered(area, label, painter.theme.text);
            painter.widget(area, target, "button", label);
            x += area.w + 4.0;
        }
    }
}
