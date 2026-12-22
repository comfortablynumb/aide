//! Paints the text of a field, its selection and its caret, and makes
//! the text a place to click for the caret.

use super::painter::Painter;
use crate::fields::FieldId;
use crate::target::Target;
use crate::text_field::{wrapped_rows, TextField};
use aide_ui::{Point, Rect, TextSpan};

/// How far the text of a focused field is moved to the left so that
/// the caret, at `caret_x` in it, is inside a field `width` wide.
pub(crate) fn scroll_of(caret_x: f32, width: f32) -> f32 {
    (caret_x + 4.0 - width).max(0.0)
}

/// Which field is painted, whether it has the keyboard, and what it
/// says while it is empty.
pub(crate) struct FieldLook<'a> {
    pub id: FieldId,
    pub focused: bool,
    pub hint: &'a str,
}

/// One line of text in the UI font; `area` is where the text goes.
pub(crate) fn paint(painter: &mut Painter, area: Rect, field: &TextField, look: FieldLook) {
    painter.scene.hit(area, Target::TextField(look.id));

    if field.is_empty() {
        painter.ui_text(area, area.x + if look.focused { 5.0 } else { 0.0 }, look.hint, painter.theme.text_dim);
    }

    let x_of = |painter: &Painter, offset: usize| painter.ui_width(&field[..offset]);
    let caret = x_of(painter, field.caret());
    let left = area.x - if look.focused { scroll_of(caret, area.w) } else { 0.0 };
    let (tall, chosen) = (Rect::new(area.x, area.y + 5.0, area.w, area.h - 10.0), field.selection());

    if look.focused && !chosen.is_empty() {
        let (from, to) = (left + x_of(painter, chosen.start), left + x_of(painter, chosen.end));
        painter.fill(Rect::new(from, tall.y, to - from, tall.h).intersect(&tall), painter.theme.selection);
    }

    painter.ui_text(area, left, field, painter.theme.text);

    if look.focused {
        let place = Rect::new(left + caret, tall.y, 1.5, tall.h);
        painter.fill(place, painter.theme.caret);
        painter.scene.caret = Some(place);
    }
}

/// The rows a message in the code font takes in `area`, and the first
/// one shown: the caret's row stays in view.
pub(crate) fn message_rows(field: &TextField, columns: usize, fits: usize) -> (Vec<std::ops::Range<usize>>, usize) {
    let rows = wrapped_rows(field, columns);
    let at = rows.iter().rposition(|row| row.start <= field.caret()).unwrap_or(0);
    let first = (at + 1).saturating_sub(fits.max(1));
    (rows, first)
}

/// Text in the code font over the rows of `area`, wrapped at its edge.
pub(crate) fn paint_message(painter: &mut Painter, area: Rect, field: &TextField, look: FieldLook) {
    painter.scene.hit(area, Target::TextField(look.id));
    let (line, cell) = (painter.metrics.line, painter.metrics.cell);
    let (rows, first) = message_rows(field, (area.w / cell) as usize, (area.h / line) as usize);
    let caret_row = rows.iter().rposition(|row| row.start <= field.caret()).unwrap_or(0);
    let chosen = field.selection();
    let cells = |from: usize, to: usize| field[from..to].chars().count() as f32 * cell;

    for (index, row) in rows.iter().enumerate().skip(first).take(((area.h / line) as usize).max(1)) {
        let place = Rect::new(area.x, area.y + (index - first) as f32 * line, area.w, line);
        let (from, to) = (chosen.start.max(row.start), chosen.end.min(row.end));

        if look.focused && from < to {
            painter.fill(Rect::new(place.x + cells(row.start, from), place.y, cells(from, to), line).intersect(&place), painter.theme.selection);
        }

        painter.code_line(Point::new(place.x, place.y), place, vec![TextSpan { text: field[row.clone()].to_string(), color: painter.theme.text }]);

        if look.focused && index == caret_row {
            let caret = Rect::new(place.x + cells(row.start, field.caret()), place.y + 1.0, 2.0, line - 2.0);
            painter.fill(caret, painter.theme.caret);
            painter.scene.caret = Some(caret);
        }
    }
}
