//! Popups anchored to the caret: the completion list and quick documentation.

use super::painter::Painter;
use crate::hints::HintedLine;
use crate::ide::Ide;
use crate::lsp::Completion;
use aide_text::RopeExt;
use aide_ui::{Layer, Point, Rect, TextSpan};

const WIDTH: f32 = 460.0;
const MAX_HOVER_LINES: usize = 16;
const MAX_HOVER_COLUMNS: usize = 90;

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    painter.scene.set_layer(Layer::Popup);

    if let Some(completion) = &ide.lsp.completion {
        paint_completion(ide, painter, completion);
    }

    if let Some(hover) = &ide.lsp.hover {
        paint_hover(ide, painter, &hover.text, hover.offset);
    }

    if let Some(tip) = ide.lsp.signature.as_ref().filter(|_| ide.lsp.hover.is_none()) {
        paint_signature(ide, painter, tip);
    }

    painter.scene.set_layer(Layer::Base);
}

/// Top-left corner of the text cell at `offset`, if it is on screen.
fn cell_origin(ide: &Ide, painter: &Painter, offset: usize) -> Option<Point> {
    let (document, view) = ide.editors.active_document().zip(ide.editors.active_view())?;
    let rope = document.rope();
    let point = rope.offset_to_point(offset.min(rope.len_chars()));
    let shown = point.line >= view.scroll_line && !view.folds.is_hidden(point.line);
    let row = shown.then(|| view.folds.rows_between(view.scroll_line, point.line)).filter(|row| *row < view.visible_lines)?;
    let (start, line) = (rope.line_start(point.line), rope.line_text(point.line));
    let hints = ide.line_hints(document, point.line);
    let column = HintedLine { text: &line, start, hints, tab_width: document.settings.indent_width.max(1) }.cell(point.column);
    let text = ide.geometry.editor_text;
    let x = text.x + (column as f32 - view.scroll_column as f32) * painter.metrics.cell;
    Some(Point::new(x, text.y + row as f32 * painter.metrics.line))
}

/// Places a box of `size` below the cell at `origin`, or above it when the
/// window ends first, and keeps it inside the window horizontally.
fn place(ide: &Ide, painter: &Painter, origin: Point, size: Point) -> Rect {
    let below = origin.y + painter.metrics.line + 2.0;
    let y = if below + size.y > ide.size.y - 28.0 { (origin.y - size.y - 2.0).max(0.0) } else { below };
    let x = origin.x.min(ide.size.x - size.x - 8.0).max(0.0);
    Rect::new(x.round(), y.round(), size.x, size.y)
}

fn paint_completion(ide: &Ide, painter: &mut Painter, completion: &Completion) {
    let Some(origin) = cell_origin(ide, painter, completion.anchor) else {
        return;
    };
    let rows = completion.shown.len().min(Completion::visible_rows());
    let row_height = painter.metrics.line + 2.0;
    let frame = place(ide, painter, origin, Point::new(WIDTH, rows as f32 * row_height + 2.0));
    painter.fill(frame.inset(-1.0), painter.theme.border);
    painter.fill(frame, painter.theme.popup_bg);
    painter.scene.node("completion", "Code completion", frame);
    let first = completion.first_visible();

    for (slot, index) in completion.shown.iter().enumerate().skip(first).take(rows) {
        let item = &completion.items[*index];
        let row = Rect::new(frame.x, frame.y + 1.0 + (slot - first) as f32 * row_height, frame.w, row_height);

        if slot == completion.selected {
            painter.fill(row, painter.theme.selection);
        }

        let label = TextSpan { text: crate::util::truncate(&item.label, 44), color: painter.theme.text };
        painter.code_line(Point::new(row.x + 8.0, row.y + 1.0), row, vec![label]);
        let detail = crate::util::truncate(if item.detail.is_empty() { item.kind } else { &item.detail }, 24);
        let x = row.right() - painter.ui_width(&detail) - 10.0;
        painter.ui_text(row, x, &detail, painter.theme.text_dim);
        painter.scene.node("completion-item", &item.label, row);
    }
}

/// Wraps documentation text to the tooltip width.
fn wrap(text: &str) -> Vec<String> {
    let mut lines = Vec::new();

    for line in text.lines() {
        let chars: Vec<char> = line.chars().collect();

        if chars.is_empty() {
            lines.push(String::new());
        }

        for chunk in chars.chunks(MAX_HOVER_COLUMNS) {
            lines.push(chunk.iter().collect());
        }
    }

    if lines.len() > MAX_HOVER_LINES {
        lines.truncate(MAX_HOVER_LINES);
        lines.push("…".to_string());
    }

    lines
}

fn paint_hover(ide: &Ide, painter: &mut Painter, text: &str, offset: usize) {
    let Some(origin) = cell_origin(ide, painter, offset) else {
        return;
    };
    let lines = wrap(text);
    let widest = lines.iter().map(|line| line.chars().count()).max().unwrap_or(0) as f32;
    let size = Point::new(widest * painter.metrics.cell + 20.0, lines.len() as f32 * painter.metrics.line + 12.0);
    let frame = place(ide, painter, origin, size);
    painter.fill(frame.inset(-1.0), painter.theme.border);
    painter.fill(frame, painter.theme.popup_bg);
    painter.scene.node("documentation", text, frame);

    for (index, line) in lines.into_iter().enumerate() {
        let origin = Point::new(frame.x + 10.0, frame.y + 6.0 + index as f32 * painter.metrics.line);
        painter.code_line(origin, frame, vec![TextSpan { text: line, color: painter.theme.text }]);
    }
}

/// Draws the signature of the call being typed above the caret line, with
/// the active parameter highlighted.
fn paint_signature(ide: &Ide, painter: &mut Painter, tip: &crate::quickfix::SignatureTip) {
    let Some(origin) = cell_origin(ide, painter, tip.offset) else {
        return;
    };
    let label: Vec<char> = tip.info.label.chars().take(MAX_HOVER_COLUMNS).collect();
    let (start, end) = tip.info.active.map_or((0, 0), |(start, end)| (start.min(label.len()), end.min(label.len())));
    let size = Point::new(label.len() as f32 * painter.metrics.cell + 20.0, painter.metrics.line + 10.0);
    let above = origin.y - size.y - 2.0;
    let y = if above < ide.geometry.editor_text.y { origin.y + painter.metrics.line + 2.0 } else { above };
    let frame = Rect::new(origin.x.min(ide.size.x - size.x - 8.0).max(0.0).round(), y.round(), size.x, size.y);
    painter.fill(frame.inset(-1.0), painter.theme.border);
    painter.fill(frame, painter.theme.popup_bg);
    painter.scene.node("parameter-info", &tip.info.label, frame);
    let part = |range: std::ops::Range<usize>, color| TextSpan { text: label[range].iter().collect(), color };
    let spans = vec![part(0..start, painter.theme.text_dim), part(start..end, painter.theme.accent), part(end..label.len(), painter.theme.text_dim)];
    painter.code_line(Point::new(frame.x + 10.0, frame.y + 5.0), frame, spans);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_and_limits_documentation() {
        let long = "x".repeat(MAX_HOVER_COLUMNS + 5);
        assert_eq!(wrap(&format!("a\n\n{long}")).iter().map(String::len).collect::<Vec<_>>(), [1, 0, MAX_HOVER_COLUMNS, 5]);
        let many = "l\n".repeat(40);
        assert_eq!(wrap(&many).len(), MAX_HOVER_LINES + 1);
    }
}
