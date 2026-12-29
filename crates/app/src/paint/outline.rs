//! Paints the breadcrumb bar over the text, and the first lines of the
//! blocks in view that are kept at its top.

use super::editor::{cut_pieces, line_pieces, selected_part, selected_ranges, EditorFrame};
use super::painter::Painter;
use crate::ide::Ide;
use crate::outline::PaneScopes;
use crate::target::Target;
use aide_editor::{display_line_prefix, visual_column};
use aide_text::RopeExt;
use aide_ui::{Color, Layer, Point, Rect, TextSpan};

const PADDING: f32 = 12.0;
const SEPARATOR: &str = "\u{203A}";

struct Crumb {
    label: String,
    color: Color,
    /// What a click on it lists; folders only say where the file is.
    target: Option<Target>,
}

fn crumbs(ide: &Ide, painter: &Painter) -> Vec<Crumb> {
    let (folders, name) = ide.breadcrumb_path();
    let (text, dim) = (painter.theme.text, painter.theme.text_dim);
    let folders = folders.into_iter().map(|label| Crumb { label, color: dim, target: None });
    let file = Crumb { label: name, color: text, target: Some(Target::Crumb(None)) };
    let scope = |(index, scope): (usize, &aide_editor::Scope)| Crumb { label: scope.label.clone(), color: text, target: Some(Target::Crumb(Some(index))) };
    folders.chain([file]).chain(ide.editors.outlines.active.around.iter().enumerate().map(scope)).collect()
}

/// The bar with the path of the file and the blocks around the caret.
pub(super) fn paint_bar(ide: &Ide, painter: &mut Painter) {
    let Some(bar) = ide.geometry.crumbs else {
        return;
    };
    painter.fill(bar, painter.theme.editor_bg);
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), painter.theme.border);
    let mut crumbs = crumbs(ide, painter);
    let gap = painter.ui_width(SEPARATOR) + PADDING;
    let mut widths: Vec<f32> = crumbs.iter().map(|crumb| painter.ui_width(&crumb.label)).collect();
    let room = bar.w - 2.0 * PADDING;

    // What is nearest to the caret matters most.
    while crumbs.len() > 1 && widths.iter().map(|width| width + gap).sum::<f32>() > room {
        crumbs.remove(0);
        widths.remove(0);
    }

    let mut x = bar.x + PADDING;

    for (index, (crumb, width)) in crumbs.into_iter().zip(widths).enumerate() {
        if index > 0 {
            painter.ui_text(bar, x - gap + PADDING / 2.0, SEPARATOR, painter.theme.text_dim);
        }

        let area = Rect::new(x - 4.0, bar.y + 2.0, width + 8.0, bar.h - 5.0).intersect(&bar);

        if let Some(target) = crumb.target {
            painter.widget(area, target, "breadcrumb", &crumb.label);
        }

        painter.ui_text(bar, x, &crumb.label, crumb.color);
        x += width + gap;
    }
}

/// The first lines of the blocks in view, over the text.
pub(super) fn paint_pinned(scopes: &PaneScopes, frame: &EditorFrame, painter: &mut Painter) {
    if scopes.pinned.is_empty() {
        return;
    }

    painter.scene.set_layer(Layer::Pinned);
    let line_height = painter.metrics.line;
    let left = frame.area.x;
    let row = |index: usize| Rect::new(left, frame.text.y + index as f32 * line_height, frame.text.right() - left, line_height);

    for (index, scope) in scopes.pinned.iter().enumerate() {
        let row = row(index);
        painter.fill(row, painter.theme.editor_bg);
        painter.scene.node("sticky-line", &scope.label, row);

        if frame.primary {
            painter.scene.hit(row, Target::Pinned(index));
            painter.highlight(row, &Target::Pinned(index));
        }

        paint_selection(frame, painter, (scope.line, row));
        paint_line(frame, painter, (scope.line, row));
    }

    let last = row(scopes.pinned.len() - 1);
    painter.fill(Rect::new(last.x, last.bottom() - 1.0, last.w, 1.0), painter.theme.border);
    painter.scene.set_layer(Layer::Base);
}

/// What is selected of a pinned line, as on the lines below it.
fn paint_selection(frame: &EditorFrame, painter: &mut Painter, (line, row): (usize, Rect)) {
    let rope = frame.document.rope();
    let text = Rect::new(frame.text.x, row.y, frame.text.w, row.h);

    for part in selected_ranges(frame).filter_map(|range| selected_part(rope, range, line)) {
        let cell = |column: usize| visual_column(&rope.line_prefix(line, column), column, frame.tab_width());
        let (from, to) = (cell(part.columns.start), cell(part.columns.end) + usize::from(part.goes_on));
        let x = text.x + (from as f32 - frame.view.scroll_column as f32) * painter.metrics.cell;
        painter.fill(Rect::new(x, row.y, (to - from) as f32 * painter.metrics.cell, row.h).intersect(&text), painter.theme.selection);
    }
}

fn paint_line(frame: &EditorFrame, painter: &mut Painter, (line, row): (usize, Rect)) {
    let from = frame.view.scroll_column;
    let cells = from..from + frame.view.visible_columns + 2;
    let shown = display_line_prefix(frame.document, line, cells.end);
    let pieces = cut_pieces(&line_pieces(&shown.runs, painter), cells);
    let clip = Rect::new(frame.text.x, row.y, frame.text.w, row.h);
    painter.code_line(Point::new(frame.text.x, row.y), clip, pieces);

    if frame.document.settings.line_numbers {
        let number = (line + 1).to_string();
        let x = super::editor::number_x(frame.text.x, &number, &painter.metrics);
        painter.code_line(Point::new(x, row.y), row, vec![TextSpan { text: number, color: painter.theme.gutter_text }]);
    }
}
