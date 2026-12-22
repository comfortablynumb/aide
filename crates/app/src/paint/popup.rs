use super::painter::Painter;
use super::search;
use super::text_field::{self, FieldLook};
use crate::fields::FieldId;
use crate::ide::Ide;
use crate::modal::Modal;
use crate::popup::{Popup, PopupMode, POPUP_ROWS};
use crate::target::Target;
use aide_ui::{Layer, Point, Rect};

const WIDTH: f32 = 680.0;
const FIELD: f32 = 40.0;
const TABS: f32 = 32.0;
const OPTIONS: f32 = 34.0;

fn options_height(popup: &Popup) -> f32 {
    if popup.mode.has_search_options() {
        OPTIONS
    } else {
        0.0
    }
}

fn replace_height(popup: &Popup) -> f32 {
    if popup.mode == PopupMode::Replace {
        FIELD
    } else {
        0.0
    }
}

/// How large the popup is with the rows it has now.
pub(crate) fn size(ide: &Ide, popup: &Popup) -> Point {
    let shown = popup.items.len().clamp(1, POPUP_ROWS);
    let width = if ide.modals.detached { WIDTH } else { WIDTH.min(ide.size.x - 40.0) };
    Point::new(width, TABS + FIELD + replace_height(popup) + options_height(popup) + shown as f32 * (ide.metrics.row + 4.0) + 8.0)
}

/// Paints Search Everywhere on the popup layer, centred near the top.
pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let Some(popup) = &ide.popup else {
        return;
    };
    painter.scene.set_layer(Layer::Popup);
    let row = painter.metrics.row + 4.0;
    let (size, options) = (size(ide, popup), options_height(popup));
    let centred = Rect::new(((ide.size.x - size.x) / 2.0).round(), 90.0, size.x, size.y);
    let mut frame = ide.modal_frame(Modal::Popup, centred);
    painter.fill(frame.inset(-1.0), painter.theme.border);
    painter.fill(frame, painter.theme.popup_bg);
    painter.scene.hit(frame, Target::PopupArea);
    painter.scene.node("popup", popup.title(), frame);
    paint_modes(popup, painter, frame.take_top(TABS));
    paint_field(popup, painter, frame.take_top(FIELD), !ide.search.editing_mask && !ide.search.editing_replacement);

    if popup.mode == PopupMode::Replace {
        paint_replacement(ide, painter, frame.take_top(FIELD));
    }

    if options > 0.0 {
        search::paint(ide, painter, frame.take_top(options));
    }

    paint_rows(popup, painter, frame, row);
    painter.scene.set_layer(Layer::Base);
}

/// The top row names the popup; dragging it moves the popup.
fn paint_modes(popup: &Popup, painter: &mut Painter, bar: Rect) {
    painter.scene.hit(bar, Target::ModalTitle(Modal::Popup));
    let mut x = bar.x + 14.0;

    if !matches!(popup.mode, PopupMode::All | PopupMode::Files | PopupMode::Actions) {
        painter.ui_text(bar, x, popup.title(), painter.theme.text);
        return;
    }

    for (mode, label) in [(PopupMode::All, "All"), (PopupMode::Files, "Files"), (PopupMode::Actions, "Actions")] {
        let width = painter.ui_width(label);
        let color = if popup.mode == mode { painter.theme.text } else { painter.theme.text_dim };
        painter.ui_text(bar, x, label, color);

        if popup.mode == mode {
            painter.fill(Rect::new(x, bar.bottom() - 3.0, width, 2.0), painter.theme.accent);
        }

        x += width + 22.0;
    }

    let hint = "Tab switches scope";
    painter.ui_text(bar, bar.right() - painter.ui_width(hint) - 14.0, hint, painter.theme.text_dim);
}

fn paint_field(popup: &Popup, painter: &mut Painter, field: Rect, has_caret: bool) {
    painter.fill(Rect::new(field.x, field.y, field.w, 1.0), painter.theme.border);
    painter.fill(Rect::new(field.x, field.bottom() - 1.0, field.w, 1.0), painter.theme.border);

    painter.scene.node("search-field", &popup.query, field);

    if popup.mode.has_search_options() {
        painter.scene.hit(field, Target::SearchField { mask: false });
    }

    text_field::paint(painter, text_area(field), &popup.query, FieldLook { id: FieldId::Query, focused: has_caret, hint: popup.mode.hints().0 });
}

/// Where the text goes in a field as wide as the popup.
fn text_area(field: Rect) -> Rect {
    Rect::new(field.x + 14.0, field.y + 6.0, field.w - 28.0, field.h - 12.0)
}

/// The second field of the Replace prompt.
fn paint_replacement(ide: &Ide, painter: &mut Painter, field: Rect) {
    painter.fill(Rect::new(field.x, field.bottom() - 1.0, field.w, 1.0), painter.theme.border);
    painter.scene.hit(field, Target::SearchReplacement);
    painter.scene.node("replace-field", &ide.search.replacement, field);
    let hint = if ide.search.regex { "Replace with ($1 is the first group)" } else { "Replace with" };
    let look = FieldLook { id: FieldId::Replacement, focused: ide.search.editing_replacement, hint };
    text_field::paint(painter, text_area(field), &ide.search.replacement, look);
}

fn paint_rows(popup: &Popup, painter: &mut Painter, list: Rect, row_height: f32) {
    if popup.items.is_empty() {
        let row = Rect::new(list.x, list.y + 4.0, list.w, row_height);
        let hint = popup.mode.hints().1;
        painter.ui_text(row, row.x + 14.0, hint, painter.theme.text_dim);
        return;
    }

    let first = popup.first_visible();

    for (slot, (index, item)) in popup.items.iter().enumerate().skip(first).take(POPUP_ROWS).enumerate() {
        let row = Rect::new(list.x, list.y + 4.0 + slot as f32 * row_height, list.w, row_height);

        if index == popup.selected {
            painter.fill(row, painter.theme.selection);
        }

        painter.ui_text(row, row.x + 14.0, &item.label, painter.theme.text);
        let detail_x = (row.right() - painter.ui_width(&item.detail) - 14.0).max(row.x + 14.0 + painter.ui_width(&item.label) + 16.0);
        painter.ui_text(row, detail_x, &item.detail, painter.theme.text_dim);
        painter.widget(row, Target::PopupRow(index), "popup-row", &item.label);
    }
}
