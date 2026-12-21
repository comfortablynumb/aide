//! Paints the diff of the Git tool window: a read-only view of the file
//! with its line numbers before and after, added lines green, removed red.

use super::git::{paint_text_button, TextButton};
use super::painter::Painter;
use crate::git::GitPane;
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Color, Point, Rect, TextSpan};
use aide_vcs::{DiffRow, LineKind};

const PADDING: f32 = 10.0;
/// Characters of a line that are drawn.
const MAX_LINE: usize = 400;

/// Where the columns of a row are.
#[derive(Clone, Copy)]
struct Columns {
    /// Characters of the widest line number.
    digits: usize,
    /// Width of one number column.
    number: f32,
    /// Where the `+` or `-` stands; the text follows it.
    mark: f32,
}

fn columns(painter: &Painter, area: Rect, rows: &[DiffRow]) -> Columns {
    let last = rows.iter().filter_map(|row| row.old_line.max(row.new_line)).max().unwrap_or(1);
    let digits = last.to_string().len().max(3);
    let number = (digits as f32 + 1.5) * painter.metrics.cell;
    Columns { digits, number, mark: area.x + number * 2.0 + 6.0 }
}

pub(super) fn paint(ide: &Ide, painter: &mut Painter) {
    let ui = &ide.vcs.ui;
    let area = ui.rects.content;
    paint_header(ide, painter, ui.rects.header);
    painter.fill(area, painter.theme.editor_bg);
    painter.scene.hit(area, Target::GitPane(GitPane::Content));
    painter.scene.node("git-diff", ui.diff.path.as_deref().unwrap_or(""), area);

    if let Some(note) = note_of(ide) {
        let place = Rect::new(area.x, area.y + 6.0, area.w, painter.metrics.row).intersect(&area);
        return painter.ui_text(place, place.x + PADDING, &note, painter.theme.text_dim);
    }

    let line = painter.metrics.line;
    let columns = columns(painter, area, &ui.diff.rows);
    painter.fill(Rect::new(area.x, area.y, columns.number * 2.0, area.h), painter.theme.panel_bg);
    let visible = crate::util::rows_in(area, line) + 1;

    for (slot, row) in ui.diff.rows.iter().skip(ui.content_scroll).take(visible).enumerate() {
        let place = Rect::new(area.x, area.y + slot as f32 * line, area.w, line).intersect(&area);
        paint_row(painter, place, (row, columns));
    }
}

/// What stands in place of the rows.
fn note_of(ide: &Ide) -> Option<String> {
    let diff = &ide.vcs.ui.diff;

    match (&diff.path, &diff.note) {
        (_, Some(note)) => Some(note.clone()),
        (None, None) => Some("Select a file on the left to see what changed in it".to_string()),
        (Some(_), None) => None,
    }
}

fn paint_header(ide: &Ide, painter: &mut Painter, header: Rect) {
    let ui = &ide.vcs.ui;
    let mut x = header.x + PADDING;

    if let Some(path) = &ui.diff.path {
        painter.ui_text(header, x, path, painter.theme.text);
        x += painter.ui_width(path) + 14.0;
        let (added, removed) = (format!("+{}", ui.diff.added), format!("-{}", ui.diff.removed));
        painter.ui_text(header, x, &added, painter.theme.success);
        x += painter.ui_width(&added) + 8.0;
        painter.ui_text(header, x, &removed, painter.theme.error);
        x += painter.ui_width(&removed) + 14.0;
    }

    let shown = ui.diff.path.is_some();
    let buttons = [
        TextButton { label: "Previous", command: "vcs.previous_change", enabled: shown, active: false },
        TextButton { label: "Next", command: "vcs.next_change", enabled: shown, active: false },
        TextButton { label: "Whole File", command: "vcs.toggle_whole_file", enabled: true, active: ui.whole_file },
        TextButton { label: "Open", command: "vcs.open_change", enabled: shown, active: false },
    ];
    let width: f32 = buttons.iter().map(|button| painter.ui_width(button.label) + 18.0).sum();
    let mut at = (header.right() - width - 4.0).max(x);

    for button in &buttons {
        at = paint_text_button(painter, header, at, button);
    }

    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
}

fn tint(painter: &Painter, kind: LineKind) -> Option<Color> {
    match kind {
        LineKind::Added => Some(painter.theme.success.with_alpha(46)),
        LineKind::Removed => Some(painter.theme.error.with_alpha(46)),
        LineKind::Hunk => Some(painter.theme.hover),
        LineKind::Same => None,
    }
}

fn paint_row(painter: &mut Painter, place: Rect, (row, columns): (&DiffRow, Columns)) {
    if let Some(color) = tint(painter, row.kind) {
        painter.fill(place, color);
    }

    if row.kind == LineKind::Hunk {
        let text = TextSpan { text: row.text.clone(), color: painter.theme.text_dim };
        return painter.code_line(Point::new(columns.mark, place.y), place, vec![text]);
    }

    let number = |line: Option<usize>| line.map_or(String::new(), |line| format!("{line:>width$}", width = columns.digits));
    let dim = if row.kind == LineKind::Same { painter.theme.gutter_text } else { painter.theme.text_dim };

    for (slot, line) in [row.old_line, row.new_line].into_iter().enumerate() {
        let origin = Point::new(place.x + slot as f32 * columns.number + painter.metrics.cell / 2.0, place.y);
        painter.code_line(origin, place, vec![TextSpan { text: number(line), color: dim }]);
    }

    let (mark, color) = match row.kind {
        LineKind::Added => ("+", painter.theme.success),
        LineKind::Removed => ("-", painter.theme.error),
        _ => (" ", painter.theme.text),
    };
    let text = crate::util::truncate(&row.text, MAX_LINE).replace('\t', "    ");
    let spans = vec![TextSpan { text: format!("{mark} "), color }, TextSpan { text, color: painter.theme.text }];
    painter.code_line(Point::new(columns.mark, place.y), place, spans);
}
