//! What the editor shows besides the text itself: the arrows that fold
//! blocks, the mark of a folded one, bookmarks, indent guides and white
//! space.

use super::editor::{EditorFrame, GUTTER_PADDING};
use super::icons::Icon;
use super::painter::Painter;
use crate::ide::Ide;
use crate::target::Target;
use aide_editor::{can_fold, guides_of};
use aide_text::RopeExt;
use aide_ui::{Point, Rect, TextSpan};

/// Room for the folding arrows, right of the line numbers.
pub(super) const FOLD_WIDTH: f32 = 14.0;
/// Cells the mark of a folded block takes after its line.
pub(super) const FOLDED_CELLS: usize = 5;

/// The arrow of a line that begins a block.
pub(super) fn paint_fold_arrow(frame: &EditorFrame, painter: &mut Painter, (line, row): (usize, Rect)) {
    let folded = frame.view.folds.at(line).is_some();
    let whole = row.h >= painter.metrics.line;

    if !frame.primary || !whole || !(folded || can_fold(frame.document.rope(), line, frame.tab_width())) {
        return;
    }

    let arrow = Rect::new(row.right() - GUTTER_PADDING / 2.0 - FOLD_WIDTH + 1.0, row.y, FOLD_WIDTH, row.h);
    let (icon, label) = if folded { (Icon::ChevronRight, "Unfold") } else { (Icon::ChevronDown, "Fold") };
    let color = if folded { painter.theme.text } else { painter.theme.gutter_text };
    painter.icon(arrow, icon, color);
    painter.widget(arrow, Target::Fold(line), "fold", &format!("{label} line {}", line + 1));
}

/// A mark after every line whose block is folded; a click opens it.
pub(super) fn paint_folded(frame: &EditorFrame, painter: &mut Painter) {
    let metrics = painter.metrics;
    let rope = frame.document.rope();

    for line in frame.lines() {
        let Some(fold) = frame.view.folds.at(line) else {
            continue;
        };
        let end = rope.line_text(line).trim_end().chars().count();
        let x = frame.column_x(line, end, &metrics) + metrics.cell;
        let mark = Rect::new(x, frame.line_y(line, &metrics) + 2.0, 3.0 * metrics.cell, metrics.line - 4.0).intersect(&frame.text);

        if mark.w > 0.0 {
            painter.fill(mark, painter.theme.hover);
            painter.ui_text_centered(mark, "...", painter.theme.text_dim);
            painter.widget(mark, Target::Fold(line), "folded", &format!("{} lines folded", fold.last - fold.first));
        }
    }
}

pub(super) fn is_bookmarked(ide: &Ide, frame: &EditorFrame, line: usize) -> bool {
    frame.document.path.as_deref().is_some_and(|path| ide.history.bookmarks.is_marked(path, line + 1))
}

/// Tints the number of a bookmarked line.
pub(super) fn paint_bookmark(ide: &Ide, frame: &EditorFrame, painter: &mut Painter, (line, row): (usize, Rect)) {
    if is_bookmarked(ide, frame, line) {
        let width = row.w - GUTTER_PADDING / 2.0 - FOLD_WIDTH;
        let mark = Rect::new(row.x, row.y, width, row.h);
        painter.fill(mark, painter.theme.accent.with_alpha(110));
        painter.scene.node("bookmark", &format!("Bookmark at line {}", line + 1), mark);
    }
}

/// Lines at every level of indentation, through blank lines too.
pub(super) fn paint_guides(frame: &EditorFrame, painter: &mut Painter) {
    if !frame.document.settings.indent_guides {
        return;
    }

    let metrics = painter.metrics;

    for line in frame.lines() {
        let y = frame.line_y(line, &metrics);

        for cell in guides_of(frame.document.rope(), line, frame.tab_width()).filter(|cell| *cell >= frame.view.scroll_column) {
            let x = frame.text.x + (cell - frame.view.scroll_column) as f32 * metrics.cell;
            painter.fill(Rect::new(x, y, 1.0, metrics.line).intersect(&frame.text), painter.theme.ruler);
        }
    }
}

/// The white space of a line made visible, cell by cell: a dot for a
/// space, an arrow for a tab, blank where the text is.
fn whitespace_of(text: &str, tab_width: usize) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut cell = 0;

    for c in text.chars() {
        let width = if c == '\t' { tab_width - cell % tab_width } else { 1 };
        shown.push(match c {
            ' ' => '\u{B7}',
            '\t' => '\u{2192}',
            _ => ' ',
        });
        shown.extend(std::iter::repeat_n(' ', width - 1));
        cell += width;
    }

    shown.trim_end().to_string()
}

/// Draws the white space of a line over it. `hints` are the places where
/// other text was put into the line, which is stepped over.
pub(super) fn paint_whitespace(frame: &EditorFrame, painter: &mut Painter, (line, text): (usize, &str), hints: &[(usize, &str)]) {
    if !frame.document.settings.show_whitespace {
        return;
    }

    let color = painter.theme.gutter_text;
    let gaps: Vec<(usize, String)> = hints.iter().map(|(cell, label)| (*cell, " ".repeat(label.chars().count()))).collect();
    let gaps: Vec<(usize, &str)> = gaps.iter().map(|(cell, gap)| (*cell, gap.as_str())).collect();
    let marks = vec![TextSpan { text: whitespace_of(text, frame.tab_width()), color }];
    let spans = super::editor::clip_pieces(super::editor::with_hints(marks, &gaps, color), frame);

    if spans.iter().any(|span| !span.text.trim().is_empty()) {
        painter.code_line(Point::new(frame.text.x, frame.line_y(line, &painter.metrics)), frame.text, spans);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    #[test]
    fn white_space_keeps_its_cells() {
        assert_eq!(whitespace_of("\ta b ", 4), "\u{2192}    \u{B7} \u{B7}");
        assert_eq!(whitespace_of("a\tb", 4), " \u{2192}");
        assert_eq!(whitespace_of("abc", 4), "");
    }

    #[test]
    fn blocks_fold_with_a_click_and_lines_below_move_up() {
        let code = "fn a() {\n    one();\n    two();\n}\nfn b() {}\n";
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", code)));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide.paint();
        let at = |ide: &Ide, wanted: &Target| ide.scene.hits.iter().find(|hit| hit.target == *wanted).map(|hit| hit.rect);
        let (arrow, fourth) = (at(&ide, &Target::Fold(0)).expect("an arrow"), at(&ide, &Target::Gutter(1)).unwrap());
        assert!(at(&ide, &Target::Fold(1)).is_none());
        let click = |ide: &mut Ide, rect: Rect| {
            let position = Point::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
            ide.dispatch_input(aide_ui::InputEvent::MouseDown { position, button: aide_ui::MouseButton::Left, clicks: 1, modifiers: aide_ui::Modifiers::NONE });
            ide.dispatch_input(aide_ui::InputEvent::MouseUp { position, button: aide_ui::MouseButton::Left });
            ide.paint();
        };
        click(&mut ide, arrow);
        assert!(at(&ide, &Target::Gutter(1)).is_none() && at(&ide, &Target::Gutter(2)).is_none());
        assert_eq!(at(&ide, &Target::Gutter(3)), Some(fourth), "the closing brace takes the second row");
        let text = ide.geometry.editor_text;
        let offset = ide.editor_offset_at(Point::new(text.x, text.y + ide.metrics.line * 2.5)).unwrap();
        assert_eq!(ide.editors.active_document().unwrap().rope().offset_to_point(offset).line, 4, "a click goes to the line that is seen");
        click(&mut ide, arrow);
        assert!(at(&ide, &Target::Gutter(1)).is_some());
    }
}
