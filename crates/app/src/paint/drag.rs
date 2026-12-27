//! What the mouse is dragging: where it would go, and its name beside
//! the mouse.

use super::painter::Painter;
use crate::drag::{Drop, Load};
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Layer, Point, Rect};
use aide_workspace::file_name_of;

const PADDING: f32 = 8.0;

/// A frame around the folder a file would go to.
fn paint_folder(painter: &mut Painter, folder: &str) {
    let target = Target::TreeRow(folder.to_string());
    let Some(row) = painter.scene.hits.iter().find(|hit| hit.target == target).map(|hit| hit.rect) else {
        return;
    };
    let color = painter.theme.accent;

    for edge in [
        Rect::new(row.x, row.y, row.w, 1.0),
        Rect::new(row.x, row.bottom() - 1.0, row.w, 1.0),
        Rect::new(row.x, row.y, 1.0, row.h),
        Rect::new(row.right() - 1.0, row.y, 1.0, row.h),
    ] {
        painter.fill(edge, color);
    }
}

fn paint_label(painter: &mut Painter, at: Point, text: &str) {
    let frame = Rect::new((at.x + 14.0).round(), (at.y + 10.0).round(), painter.ui_width(text) + 2.0 * PADDING, 24.0);
    painter.fill(frame.inset(-1.0), painter.theme.border);
    painter.fill(frame, painter.theme.popup_bg);
    painter.ui_text(frame, frame.x + PADDING, text, painter.theme.text);
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let Some((carry, at)) = ide.input.carry.as_ref().filter(|carry| carry.moved).zip(ide.input.pointer) else {
        return;
    };
    painter.scene.set_layer(Layer::Popup);

    match &carry.drop {
        Some(Drop::Folder(folder)) => paint_folder(painter, folder),
        Some(Drop::Offset(offset)) => {
            if let Some(origin) = super::assist::cell_origin(ide, painter, *offset) {
                painter.fill(Rect::new(origin.x, origin.y, 2.0, painter.metrics.line), painter.theme.accent);
            }
        }
        None => {}
    }

    if let Load::File(path) = &carry.load {
        let text = match &carry.drop {
            Some(Drop::Folder(folder)) => format!("{} \u{2192} {}", file_name_of(path), file_name_of(folder)),
            _ => file_name_of(path).to_string(),
        };
        paint_label(painter, at, &text);
    }

    painter.scene.set_layer(Layer::Base);
}
