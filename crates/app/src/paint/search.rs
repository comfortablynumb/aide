//! The options row of the find prompts: three toggles, and for Find in
//! Files the file mask and the folder searched.

use super::painter::Painter;
use super::text_field::{self, FieldLook};
use crate::fields::FieldId;
use crate::ide::Ide;
use crate::popup::PopupMode;
use crate::search_form::SearchOption;
use crate::target::Target;
use aide_ui::{Color, Rect};

const TOGGLE: f32 = 32.0;
const MASK_WIDTH: f32 = 230.0;
const MASK_HINT: &str = "*.rs, toml, !docs/*";

pub(crate) fn paint(ide: &Ide, painter: &mut Painter, bar: Rect) {
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), painter.theme.border);
    let mut x = bar.x + 12.0;

    for option in SearchOption::ALL {
        let button = Rect::new(x, bar.y + 5.0, TOGGLE, bar.h - 11.0);
        paint_toggle(ide, painter, button, option);
        x += TOGGLE + 6.0;
    }

    if ide.popup.as_ref().is_some_and(|popup| popup.mode == PopupMode::Replace) {
        paint_replace_buttons(painter, bar);
    }

    if let Some(matches) = ide.find_count().filter(|_| ide.popup.as_ref().is_some_and(|popup| popup.mode != PopupMode::FindInFiles)) {
        painter.ui_text(bar, x + 10.0, &matches, painter.theme.text_dim);
        painter.scene.node("match-count", &matches, bar);
    }

    if ide.popup.as_ref().is_some_and(|popup| popup.mode == PopupMode::FindInFiles) {
        paint_mask(ide, painter, bar, x + 10.0);
        let scope = ide.search_scope_label();
        painter.ui_text(bar, bar.right() - painter.ui_width(&scope) - 14.0, &scope, painter.theme.text_dim);
        painter.scene.node("search-scope", &scope, bar);
    }
}

/// Replace and Replace All, at the right end of the row.
fn paint_replace_buttons(painter: &mut Painter, bar: Rect) {
    let mut right = bar.right() - 12.0;

    for (label, all) in [("Replace All", true), ("Replace", false)] {
        let width = painter.ui_width(label) + 24.0;
        let button = Rect::new(right - width, bar.y + 5.0, width, bar.h - 11.0);
        painter.fill(button, painter.theme.hover);
        painter.ui_text_centered(button, label, painter.theme.text);
        painter.widget(button, Target::ReplaceButton { all }, "button", label);
        right -= width + 8.0;
    }
}

fn paint_toggle(ide: &Ide, painter: &mut Painter, button: Rect, option: SearchOption) {
    let (caption, name, _) = option.describe();
    let on = ide.search.is_on(option);
    painter.fill(button, if on { painter.theme.accent } else { painter.theme.hover });
    let color = if on { Color::rgb(255, 255, 255) } else { painter.theme.text_dim };
    painter.ui_text_centered(button, caption, color);
    let state = if on { "on" } else { "off" };
    painter.widget(button, Target::SearchOption(option), "toggle", &format!("{name}: {state}"));
}

fn paint_mask(ide: &Ide, painter: &mut Painter, bar: Rect, x: f32) {
    let label = "File mask";
    painter.ui_text(bar, x, label, painter.theme.text_dim);
    let field = Rect::new(x + painter.ui_width(label) + 8.0, bar.y + 5.0, MASK_WIDTH, bar.h - 11.0);
    let editing = ide.search.editing_mask;
    painter.fill(field.inset(-1.0), if editing { painter.theme.accent } else { painter.theme.border });
    painter.fill(field, painter.theme.editor_bg);
    let mask = &ide.search.mask;
    painter.scene.hit(field, Target::SearchField { mask: true });
    let area = Rect::new(field.x + 6.0, field.y, field.w - 12.0, field.h);
    text_field::paint(painter, area, mask, FieldLook { id: FieldId::Mask, focused: editing, hint: MASK_HINT });
    painter.scene.node("file-mask", mask, field);
}
