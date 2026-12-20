//! The shortcut list of Preferences ▸ Keymap: a filter and every command
//! with its shortcut.

use super::painter::Painter;
use crate::ide::Ide;
use crate::shortcuts::{ShortcutList, ShortcutRow, VISIBLE};
use crate::target::Target;
use aide_ui::Rect;

const HEADER: f32 = 32.0;
const FILTER: f32 = 28.0;
const ROW: f32 = 25.0;

/// What the dialog's footer says while the keyboard is in the list.
pub(crate) fn help(list: &ShortcutList) -> Option<&'static str> {
    match (list.selected, list.capturing) {
        (Some(_), true) => Some("Press the new shortcut. Escape cancels, Backspace removes the shortcut, Delete restores the preset's"),
        (Some(_), false) => Some("Type to filter, Up/Down to choose, Enter (or a click) to change the shortcut"),
        (None, _) => None,
    }
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter, mut area: Rect, (list, focused): (&ShortcutList, bool)) {
    let rows = ide.shortcut_rows(&list.filter);
    let header = area.take_top(HEADER);
    let shown = format!("{} commands", rows.len());
    painter.ui_text(Rect::new(header.x, header.y + 8.0, header.w, header.h - 8.0), header.x + 18.0, "SHORTCUTS", painter.theme.accent);
    painter.ui_text(
        Rect::new(header.x, header.y + 8.0, header.w, header.h - 8.0),
        header.right() - painter.ui_width(&shown) - 18.0,
        &shown,
        painter.theme.text_dim,
    );
    paint_filter(painter, area.take_top(FILTER), (list, focused));
    area.take_top(4.0);

    for (index, row) in rows.iter().enumerate().skip(list.scroll).take(VISIBLE) {
        let selected = focused && list.selected == Some(index);
        paint_row(painter, area.take_top(ROW), (row, index, selected, selected && list.capturing));
    }
}

fn paint_filter(painter: &mut Painter, row: Rect, (list, focused): (&ShortcutList, bool)) {
    let field = Rect::new(row.x + 18.0, row.y + 2.0, row.w - 36.0, row.h - 4.0);
    painter.fill(field, painter.theme.editor_bg);
    let typing = focused && list.selected.is_some() && !list.capturing;

    match (list.filter.is_empty(), typing) {
        (true, false) => painter.ui_text(field, field.x + 8.0, "Filter by name or shortcut", painter.theme.text_dim),
        (_, caret) => painter.ui_text(field, field.x + 8.0, &format!("{}{}", list.filter, if caret { "\u{2502}" } else { "" }), painter.theme.text),
    }

    painter.widget(field, Target::ShortcutFilter, "field", "Filter shortcuts");
}

fn paint_row(painter: &mut Painter, row: Rect, (shortcut, index, selected, capturing): (&ShortcutRow, usize, bool, bool)) {
    if selected {
        painter.fill(row, painter.theme.line_highlight);
    }

    let (keys, color) = match (capturing, shortcut.keys.is_empty(), shortcut.custom) {
        (true, ..) => ("Press a shortcut\u{2026}", painter.theme.warning),
        (false, true, _) => ("\u{2014}", painter.theme.text_dim),
        (false, false, true) => (shortcut.keys.as_str(), painter.theme.accent),
        (false, false, false) => (shortcut.keys.as_str(), painter.theme.text_dim),
    };
    painter.ui_text(row, row.x + 30.0, &shortcut.title, painter.theme.text);
    painter.ui_text(row, row.right() - painter.ui_width(keys) - 18.0, keys, color);
    painter.widget(row, Target::ShortcutRow(index), "shortcut", &format!("{}: {}", shortcut.title, shortcut.keys));
}
