//! Form dialogs (Run Configurations, Open): a movable sheet with an
//! optional list on the left, the rows of the form, a help line and
//! the buttons.

use super::icons::Icon;
use super::painter::Painter;
use super::text_field::{self, FieldLook};
use crate::fields::FieldId;
use crate::form::{Control, Field, Form};
use crate::ide::Ide;
use crate::modal::Modal;
use crate::target::Target;
use aide_ui::{Color, DrawTextSpec, Font, Layer, Point, Rect};

const TITLE: f32 = 40.0;
const SIDE: f32 = 230.0;
const SIDE_ROW: f32 = 26.0;
const BODY: f32 = 560.0;
const ROW: f32 = 36.0;
/// Height of the help under a field, and the size of its text.
const HELP: f32 = 16.0;
const HELP_SIZE: f32 = 11.5;
/// Height of the rows of a dialog with a tree: every form of it is as
/// tall as the tallest one.
const TREE_BODY: f32 = 480.0;
const HEADING: f32 = 34.0;
/// Height of a line of text.
const LINE: f32 = 22.0;
const FOOTER: f32 = 100.0;
const LABEL: f32 = 170.0;
const STEP: f32 = 24.0;
/// Width of a choice drawn at the top right of a form.
const CORNER: f32 = 200.0;
const MARGIN: f32 = 18.0;
/// Room above and below a text of several lines in its field.
const TALL: f32 = 6.0;
const OPTION: f32 = 24.0;
const OPTIONS_SHOWN: usize = 8;

/// How much higher a text field of several lines is than others; `line`
/// is the height of a line of code.
fn extra_height(field: &Field, line: f32) -> f32 {
    if field.rows > 1 {
        field.rows as f32 * line + 2.0 * TALL - (ROW - 8.0)
    } else {
        0.0
    }
}

fn row_height(field: &Field, line: f32) -> f32 {
    if field.corner {
        0.0
    } else if field.control == Control::Heading {
        HEADING
    } else if field.control == Control::Line {
        LINE
    } else if has_help(field) {
        ROW + HELP + extra_height(field, line)
    } else {
        ROW + extra_height(field, line)
    }
}

/// Whether the help of the field is written under it; an action row
/// has it beside its label.
fn has_help(field: &Field) -> bool {
    !field.hint.is_empty() && !field.corner && field.control != Control::Action && !field.control.is_text()
}

/// Size of the dialog; in a window of its own it has no title row.
pub(crate) fn size(ide: &Ide, form: &Form) -> Point {
    let rows: f32 = form.fields.iter().map(|field| row_height(field, ide.metrics.line)).sum();
    let body = if form.side.is_empty() { rows + 14.0 } else { (rows + ROW + 14.0).clamp(TREE_BODY, BODY) };
    let width = match form.side.is_empty() {
        true if form.fields.iter().any(|field| field.rows > 1) => 780.0,
        true => 640.0,
        false => 880.0,
    };
    Point::new(width, body + FOOTER + if ide.modals.detached { 0.0 } else { TITLE })
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let Some(form) = &ide.modals.form else {
        return;
    };
    painter.scene.set_layer(Layer::Overlay);
    let (size, window) = (size(ide, form), Rect::new(0.0, 0.0, ide.size.x, ide.size.y));

    if !ide.modals.detached {
        painter.fill(window, Color::rgba(0, 0, 0, 120));
        painter.scene.hit(window, Target::FormBackdrop);
    }

    let centred = Rect::new(((ide.size.x - size.x) / 2.0).round(), ((ide.size.y - size.y) / 2.0).max(8.0).round(), size.x, size.y);
    let mut frame = ide.modal_frame(Modal::Form, centred);
    painter.fill(frame.inset(-1.0), painter.theme.separator);
    painter.fill(frame, painter.theme.popup_bg);
    painter.scene.hit(frame, Target::FormArea);
    painter.scene.node("dialog", &form.title, frame);
    let whole = frame;

    if !ide.modals.detached {
        paint_title(painter, frame.take_top(TITLE), &form.title);
    }

    paint_footer(painter, frame.take_bottom(FOOTER), form);

    if !form.side.is_empty() {
        paint_side(painter, frame.take_left(SIDE), form);
    }

    let field = paint_fields(painter, frame, form);

    if let Some(field) = field {
        // One layer up, so that the text of the rows under the list does
        // not show through it.
        painter.scene.set_layer(Layer::Tooltip);
        paint_options(painter, (field, whole), form);
    }

    painter.scene.set_layer(Layer::Base);
}

fn paint_title(painter: &mut Painter, bar: Rect, title: &str) {
    painter.fill(bar, painter.theme.toolbar_bg);
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), painter.theme.separator);
    painter.ui_text(bar, bar.x + MARGIN, title, painter.theme.text);
    painter.scene.hit(bar, Target::ModalTitle(Modal::Form));
    let close = Rect::new(bar.right() - 34.0, bar.y + 7.0, 26.0, 26.0);
    painter.ui_text_centered(close, "\u{00D7}", painter.theme.text_dim);
    painter.widget(close, Target::FormClose, "button", "Close");
}

/// The tree on the left: groups with an arrow that opens and closes
/// them, their entries indented under them; scrolled so that the
/// chosen entry is in view.
fn paint_side(painter: &mut Painter, side: Rect, form: &Form) {
    painter.fill(Rect::new(side.right() - 1.0, side.y, 1.0, side.h), painter.theme.separator);
    let shown: Vec<usize> = (0..form.side.len()).filter(|index| form.side_shown(*index)).collect();
    let fits = ((side.h - 16.0) / SIDE_ROW).floor().max(1.0) as usize;
    let chosen = shown.iter().position(|index| *index == form.side_selected).unwrap_or(0);
    let first = (chosen + 1).saturating_sub(fits);

    for (position, index) in shown.into_iter().skip(first).take(fits).enumerate() {
        let item = &form.side[index];
        let row = Rect::new(side.x, side.y + 8.0 + position as f32 * SIDE_ROW, side.w - 1.0, SIDE_ROW);

        if index == form.side_selected && !item.heading {
            painter.fill(row, painter.theme.selection);
        }

        let detail_x = row.right() - painter.ui_width(&item.detail) - 10.0;
        let name = Rect::new(row.x, row.y, (detail_x - row.x - 6.0).max(0.0), row.h);
        painter.ui_text(row, detail_x, &item.detail, painter.theme.text_dim);

        if item.heading {
            paint_group(painter, name, item);
        } else {
            painter.ui_text(name, row.x + MARGIN + 22.0, &item.label, painter.theme.text);
        }

        painter.widget(row, Target::FormSide(index), if item.heading { "group" } else { "category" }, &item.label);
    }
}

/// A group of the tree: its arrow and its name in bold.
fn paint_group(painter: &mut Painter, name: Rect, item: &crate::form::SideItem) {
    let icon = if item.open { Icon::ChevronDown } else { Icon::ChevronRight };
    painter.icon(Rect::new(name.x + 8.0, name.y, 18.0, name.h), icon, painter.theme.text_dim);
    let size = painter.metrics.ui_size;
    let origin = Point::new(name.x + MARGIN + 10.0, name.y + painter.metrics.center(name.h, size));
    painter.scene.label(DrawTextSpec { origin, clip: name, font: Font::UiBold, size }, &item.label, painter.theme.text);
}

/// The help of a field, in small dimmed text under its value.
fn paint_help(painter: &mut Painter, line: Rect, help: &str) {
    let origin = Point::new(line.x + 1.0, line.y + painter.metrics.center(line.h, HELP_SIZE) - 2.0);
    painter.scene.label(DrawTextSpec { origin, clip: line, font: Font::Ui, size: HELP_SIZE }, help, painter.theme.text_dim);
}

/// Paints a row without a value: a heading, a line of text or a button.
/// Tells whether it was one.
fn paint_plain(painter: &mut Painter, row: Rect, (index, field, focused): (usize, &Field, bool)) -> bool {
    match &field.control {
        Control::Heading => {
            painter.ui_text(Rect::new(row.x, row.y + 8.0, row.w, row.h - 8.0), row.x + MARGIN, &field.label.to_uppercase(), painter.theme.accent);
        }
        Control::Line => {
            painter.ui_text(row, row.x + MARGIN, &tail(painter, &field.label, row.w - MARGIN * 2.0), painter.theme.text);
        }
        Control::Action => {
            paint_action(painter, Rect::new(row.x + MARGIN, row.y + 3.0, row.w - MARGIN * 2.0, row.h - 6.0), (field, focused));
            painter.widget(row, Target::FormField(index), "button", &field.label);
        }
        _ => return false,
    }

    true
}

/// Paints the rows; returns where the text field that has the keyboard is.
fn paint_fields(painter: &mut Painter, mut area: Rect, form: &Form) -> Option<Rect> {
    area.take_top(6.0);
    let mut typing = None;

    if let Some((index, field)) = form.fields.iter().enumerate().find(|(_, field)| field.corner) {
        paint_corner(painter, area.take_top(ROW), (index, field, form));
    }

    for (index, field) in form.fields.iter().enumerate().filter(|(_, field)| !field.corner) {
        let row = area.take_top(row_height(field, painter.metrics.line));
        let focused = index == form.focus;

        if paint_plain(painter, row, (index, field, focused)) {
            continue;
        }

        if focused {
            painter.fill(Rect::new(row.x, row.y + 4.0, 3.0, row.h - 8.0), painter.theme.accent);
        }

        let top = Rect::new(row.x, row.y, row.w, ROW);
        painter.ui_text(top, row.x + MARGIN, &tail(painter, &field.label, LABEL - 10.0), painter.theme.text);
        // The row first: the arrows of a choice are clicked over it.
        painter.widget(row, Target::FormField(index), "field", &format!("{}: {}", field.label, form.value(&field.key)));
        let height = ROW - 8.0 + extra_height(field, painter.metrics.line);
        let control = Rect::new(row.x + MARGIN + LABEL, row.y + 4.0, row.w - LABEL - MARGIN * 2.0, height);
        paint_control(painter, control, (index, field, focused));

        if form.wrong == Some(index) {
            paint_frame(painter, control, painter.theme.error);
        }

        if has_help(field) {
            paint_help(painter, Rect::new(control.x, control.bottom(), control.w, HELP + 4.0), &field.hint);
        }

        typing = typing.or((focused && matches!(field.control, Control::Text(_))).then_some(control));
    }

    typing
}

/// A choice about the whole form, at the right end of a line of its own
/// above the rows: its label, then the value between its arrows.
fn paint_corner(painter: &mut Painter, line: Rect, (index, field, form): (usize, &Field, &Form)) {
    let control = Rect::new(line.right() - MARGIN - CORNER, line.y + 4.0, CORNER, line.h - 8.0);
    let label_x = control.x - painter.ui_width(&field.label) - 12.0;
    painter.ui_text(line, label_x, &field.label, painter.theme.text_dim);
    let whole = Rect::new(label_x - 8.0, line.y, line.right() - label_x + 8.0, line.h);

    if index == form.focus {
        painter.fill(Rect::new(whole.x, line.y + 4.0, 3.0, line.h - 8.0), painter.theme.accent);
    }

    // The row first: the arrows of the choice are clicked over it.
    painter.widget(whole, Target::FormField(index), "field", &format!("{}: {}", field.label, form.value(&field.key)));
    paint_control(painter, control, (index, field, index == form.focus));
    painter.fill(Rect::new(line.x + MARGIN, line.bottom() - 1.0, line.w - MARGIN * 2.0, 1.0), painter.theme.separator);
}

/// A frame around a field, over the one it has.
fn paint_frame(painter: &mut Painter, field: Rect, color: Color) {
    for edge in [
        Rect::new(field.x, field.y, field.w, 1.0),
        Rect::new(field.x, field.bottom() - 1.0, field.w, 1.0),
        Rect::new(field.x, field.y, 1.0, field.h),
        Rect::new(field.right() - 1.0, field.y, 1.0, field.h),
    ] {
        painter.fill(edge, color);
    }
}

/// The part of a row that holds its value.
fn paint_control(painter: &mut Painter, control: Rect, (index, field, focused): (usize, &Field, bool)) {
    match &field.control {
        Control::Text(_) => {
            paint_text(painter, control, (index, field, focused));

            if !field.options.is_empty() {
                let arrow = Rect::new(control.right() - 24.0, control.y, 24.0, control.h);
                painter.ui_text_centered(arrow, "\u{25BE}", painter.theme.text_dim);
            }
        }
        Control::Choice { options, selected } => paint_choice(painter, control, (index, options.get(*selected).map(String::as_str).unwrap_or_default())),
        Control::Check(on) => paint_switch(painter, control, *on),
        Control::Action | Control::Heading | Control::Line => {}
    }
}

/// The suggestions of the focused field, listed under it (above it
/// when there is more room there), scrolled to the one picked.
fn paint_options(painter: &mut Painter, (field, frame): (Rect, Rect), form: &Form) {
    let offered = form.offered();
    let (below, above) = (frame.bottom() - field.bottom() - 6.0, field.y - frame.y - 6.0);
    let up = below < OPTION * 3.0 && above > below;
    let fits = ((if up { above } else { below } / OPTION).floor() as usize).clamp(1, OPTIONS_SHOWN);
    let shown = offered.len().min(fits);

    if shown == 0 {
        return;
    }

    let height = shown as f32 * OPTION;
    let list = Rect::new(field.x, if up { field.y - height - 1.0 } else { field.bottom() + 1.0 }, field.w, height);
    painter.fill(list.inset(-1.0), painter.theme.accent);
    painter.fill(list, painter.theme.popup_bg);
    painter.scene.hit(list, Target::FormArea);
    let first = (form.picked.unwrap_or(0) + 1).saturating_sub(shown);

    for (position, (index, option)) in offered.iter().enumerate().skip(first).take(shown).enumerate() {
        let row = Rect::new(list.x, list.y + position as f32 * OPTION, list.w, OPTION);

        if form.picked == Some(index) {
            painter.fill(row, painter.theme.selection);
        }

        painter.ui_text(row, row.x + 8.0, &option.value, painter.theme.text);
        let after = row.x + 8.0 + painter.ui_width(&option.value) + 14.0;
        painter.ui_text(row, after, &tail(painter, &option.detail, row.right() - after - 8.0), painter.theme.text_dim);
        painter.widget(row, Target::FormOption(index), "option", &option.value);
    }
}

/// A row that is a button: its label, and what it does beside it.
fn paint_action(painter: &mut Painter, button: Rect, (field, focused): (&Field, bool)) {
    painter.fill(button, if focused { painter.theme.selection } else { painter.theme.hover });
    painter.ui_text(button, button.x + 12.0, &field.label, painter.theme.text);
    let after = button.x + 12.0 + painter.ui_width(&field.label) + 16.0;
    let room = button.right() - after - 8.0;
    painter.ui_text(button, after, &tail(painter, &field.hint, room), painter.theme.text_dim);
}

/// The end of `text` that fits in `width`, after an ellipsis when its
/// start had to go.
pub(super) fn tail(painter: &Painter, text: &str, width: f32) -> String {
    if painter.ui_width(text) <= width {
        return text.to_string();
    }

    let starts = text.char_indices().map(|(at, _)| at).skip(1);
    let cut = starts.map(|at| format!("\u{2026}{}", &text[at..])).find(|cut| painter.ui_width(cut) <= width);
    cut.unwrap_or_default()
}

/// A text field: a frame in the accent colour and a caret when it has
/// the keyboard. Text too long for it shows its end.
fn paint_text(painter: &mut Painter, field: Rect, (index, value, focused): (usize, &Field, bool)) {
    let Control::Text(text) = &value.control else {
        return;
    };
    let arrow = if value.options.is_empty() { 0.0 } else { 20.0 };

    painter.fill(field, if focused { painter.theme.accent } else { painter.theme.separator });
    painter.fill(field.inset(1.0), painter.theme.editor_bg);
    let area = Rect::new(field.x + 8.0, field.y, field.w - 16.0 - arrow, field.h);
    let look = FieldLook { id: FieldId::Form(index), focused, hint: &value.placeholder };

    match value.rows > 1 {
        true => text_field::paint_message(painter, Rect::new(area.x, area.y + TALL, area.w, area.h - 2.0 * TALL), text, look),
        false => text_field::paint(painter, area, text, look),
    }
}

/// `‹ value ›`: the arrows step back and forth through the values.
fn paint_choice(painter: &mut Painter, control: Rect, (index, value): (usize, &str)) {
    let mut control = Rect::new(control.x, control.y, 200.0, control.h);
    let back = control.take_left(STEP);
    let forth = control.take_right(STEP);
    painter.fill(control, painter.theme.editor_bg);
    painter.ui_text_centered(control, value, painter.theme.text);

    for (button, glyph, forward) in [(back, "\u{2039}", false), (forth, "\u{203A}", true)] {
        painter.fill(button, painter.theme.hover);
        painter.ui_text_centered(button, glyph, painter.theme.text);
        let label = if forward { "Next value" } else { "Previous value" };
        painter.widget(button, Target::FormStep { field: index, forward }, "button", label);
    }
}

fn paint_switch(painter: &mut Painter, control: Rect, on: bool) {
    let pill = Rect::new(control.x, control.y, 52.0, control.h);
    painter.fill(pill, if on { painter.theme.accent } else { painter.theme.hover });
    let color = if on { Color::rgb(255, 255, 255) } else { painter.theme.text_dim };
    painter.ui_text_centered(pill, if on { "On" } else { "Off" }, color);
}

/// What is wrong (or the help of the row), what the form will do, and
/// the buttons.
fn paint_footer(painter: &mut Painter, footer: Rect, form: &Form) {
    painter.fill(Rect::new(footer.x, footer.y, footer.w, 1.0), painter.theme.separator);
    let line = |index: f32| Rect::new(footer.x, footer.y + 8.0 + index * 22.0, footer.w, 22.0);
    let room = footer.w - MARGIN * 2.0;

    match form.error.is_empty() {
        true => painter.ui_text(line(0.0), footer.x + MARGIN, form.tip(), painter.theme.text_dim),
        false => painter.ui_text(line(0.0), footer.x + MARGIN, &form.error, painter.theme.error),
    }

    painter.ui_text(line(1.0), footer.x + MARGIN, &tail(painter, &form.note, room), painter.theme.text_dim);
    let mut right = footer.right() - MARGIN;

    for (index, button) in form.buttons.iter().enumerate().rev() {
        let width = painter.ui_width(button.label) + 30.0;
        let rect = Rect::new(right - width, footer.bottom() - 40.0, width, 28.0);
        painter.fill(rect, if button.primary { painter.theme.accent } else { painter.theme.hover });
        let color = if button.primary { Color::rgb(255, 255, 255) } else { painter.theme.text };
        painter.ui_text_centered(rect, button.label, color);
        painter.widget(rect, Target::FormButton(index), "button", button.label);
        right -= width + 8.0;
    }
}
