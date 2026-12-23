//! What the editor area shows while no file is open: where to start,
//! and the recent projects to open with a click.

use super::painter::Painter;
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Color, Rect};

const ROW: f32 = 28.0;
const WIDTH: f32 = 520.0;
const BUTTON_WIDTH: f32 = 150.0;
/// Recent projects listed at most.
pub(crate) const RECENT_SHOWN: usize = 8;

pub(crate) fn paint(ide: &Ide, painter: &mut Painter, area: Rect) {
    // A maximized tool window leaves nothing of the area.
    if area.h < 4.0 * ROW {
        return;
    }

    let recent = ide.other_recent_projects(RECENT_SHOWN);
    let rows = 4.0 + if recent.is_empty() { 0.0 } else { recent.len() as f32 + 1.5 };
    let column = Rect::new(
        area.x + ((area.w - WIDTH) / 2.0).max(0.0).round(),
        (area.y + (area.h - rows * ROW) / 2.0).max(area.y).round(),
        WIDTH.min(area.w),
        rows * ROW,
    );
    let top = column.intersect(&area);

    if ide.workspace.is_some() {
        paint_hints(painter, Rect::new(top.x, top.y, top.w, 4.0 * ROW));
    } else {
        paint_start(painter, Rect::new(top.x, top.y, top.w, 4.0 * ROW));
    }

    paint_recent(painter, Rect::new(top.x, top.y + 4.5 * ROW, top.w, (recent.len() as f32 + 1.0) * ROW).intersect(&area), &recent);
    painter.scene.node("editor-placeholder", "No file is open", area);
}

/// The shortcuts worth knowing, while a project is open.
fn paint_hints(painter: &mut Painter, area: Rect) {
    let hints = [("Search Everywhere", "Double Shift"), ("Go to File", "Ctrl+Shift+N"), ("Find Action", "Ctrl+Shift+A"), ("Project View", "Alt+1")];

    for (index, (label, keys)) in hints.iter().enumerate() {
        let row = Rect::new(area.x, area.y + index as f32 * ROW, area.w, ROW);
        let x = row.x + row.w / 2.0 - painter.ui_width(label) - 8.0;
        painter.ui_text(row, x, label, painter.theme.text_dim);
        painter.ui_text(row, row.x + row.w / 2.0 + 8.0, keys, painter.theme.accent);
    }
}

/// Without a project: the two ways to open something.
fn paint_start(painter: &mut Painter, area: Rect) {
    let title = Rect::new(area.x, area.y, area.w, ROW);
    painter.ui_text_centered(title, "Open a project to start", painter.theme.text);
    let buttons = [("Open Project\u{2026}", "project.open_dialog", true), ("Open File\u{2026}", "file.open_dialog", false)];
    let left = area.x + (area.w - BUTTON_WIDTH * 2.0 - 12.0) / 2.0;

    for (index, (label, command, primary)) in buttons.into_iter().enumerate() {
        let button = Rect::new(left + index as f32 * (BUTTON_WIDTH + 12.0), area.y + 1.75 * ROW, BUTTON_WIDTH, ROW);
        painter.fill(button, if primary { painter.theme.accent } else { painter.theme.hover });
        painter.ui_text_centered(button, label, if primary { Color::rgb(255, 255, 255) } else { painter.theme.text });
        painter.widget(button, Target::Command(command.into()), "button", label);
    }
}

/// The recent projects: the folder's name, then where it is.
fn paint_recent(painter: &mut Painter, area: Rect, recent: &[String]) {
    if recent.is_empty() {
        return;
    }

    painter.ui_text(Rect::new(area.x, area.y, area.w, ROW), area.x + 10.0, "RECENT PROJECTS", painter.theme.accent);

    for (index, path) in recent.iter().enumerate() {
        let row = Rect::new(area.x, area.y + (index as f32 + 1.0) * ROW, area.w, ROW).intersect(&area);
        let name = aide_workspace::file_name_of(path);
        painter.ui_text(row, row.x + 10.0, name, painter.theme.text);
        painter.ui_text(row, row.x + 10.0 + painter.ui_width(name) + 12.0, path, painter.theme.text_dim);
        painter.widget(row, Target::OpenProject(path.clone()), "button", path);
    }
}
