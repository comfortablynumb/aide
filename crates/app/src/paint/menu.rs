//! The context menu, drawn above everything at the place it was opened.

use super::painter::Painter;
use crate::ide::Ide;
use crate::menu::ContextMenu;
use crate::target::Target;
use aide_ui::{Layer, Rect};

const WIDTH: f32 = 270.0;
const SEPARATOR: f32 = 9.0;
const PADDING: f32 = 5.0;

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let Some(menu) = &ide.menu else {
        return;
    };
    painter.scene.set_layer(Layer::Overlay);
    let row = painter.metrics.row + 2.0;
    let frame = frame_of(ide, menu, row);
    painter.fill(frame.inset(-1.0), painter.theme.separator);
    painter.fill(frame, painter.theme.popup_bg);
    painter.scene.hit(frame, Target::MenuArea);
    painter.scene.node("menu", "context menu", frame);
    let mut y = frame.y + PADDING;

    for (index, item) in menu.items.iter().enumerate() {
        if item.separated {
            painter.fill(Rect::new(frame.x + 8.0, y + 4.0, frame.w - 16.0, 1.0), painter.theme.separator);
            y += SEPARATOR;
        }

        let rect = Rect::new(frame.x, y, frame.w, row);

        if item.action == crate::menu::MenuAction::Heading {
            painter.ui_text(rect, rect.x + 10.0, &item.label, painter.theme.text_dim);
            y += row;
            continue;
        }

        if menu.selected == Some(index) {
            painter.fill(rect, painter.theme.selection);
        }

        if item.checked {
            painter.icon(Rect::new(rect.x + 2.0, rect.y, 22.0, rect.h), super::icons::Icon::Check, painter.theme.accent);
        }

        painter.ui_text(Rect::new(rect.x, rect.y, rect.w - 14.0, rect.h), rect.x + 26.0, &item.label, painter.theme.text);
        let keys = item.command().map(|command| ide.menu_shortcut(command)).unwrap_or_default();
        painter.ui_text(rect, rect.right() - painter.ui_width(&keys) - 14.0, &keys, painter.theme.text_dim);
        painter.widget(rect, Target::MenuRow(index), "menu-item", &item.label);
        y += row;
    }

    painter.scene.set_layer(Layer::Base);
}

/// The menu's rectangle, moved up or left when it would leave the window.
fn frame_of(ide: &Ide, menu: &ContextMenu, row: f32) -> Rect {
    let separators = menu.items.iter().filter(|item| item.separated).count() as f32;
    let height = menu.items.len() as f32 * row + separators * SEPARATOR + PADDING * 2.0;
    let x = menu.origin.x.min(ide.size.x - WIDTH - 4.0).max(4.0);
    let y = menu.origin.y.min(ide.size.y - height - 4.0).max(4.0);
    Rect::new(x.round(), y.round(), WIDTH, height)
}
