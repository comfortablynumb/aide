//! Paints the merge view: the current version, the result and the
//! incoming one side by side, with the buttons that take a version.

use super::git::{paint_text_button, TextButton};
use super::painter::Painter;
use crate::merge::MergeView;
use crate::target::Target;
use crate::util::count_of;
use aide_ui::{Color, Point, Rect, TextSpan};
use aide_vcs::{Chunk, ChunkKind, MergeRow, MergeSide, Taken};

const PADDING: f32 = 10.0;
/// Room between the columns for the buttons.
const BUTTON: f32 = 22.0;
const MAX_LINE: usize = 2000;

/// The three columns of a row; the outer ones leave room for buttons.
struct Columns {
    current: Rect,
    take_current: Rect,
    result: Rect,
    take_incoming: Rect,
    incoming: Rect,
}

fn columns(mut area: Rect) -> Columns {
    let width = ((area.w - 2.0 * BUTTON) / 3.0).floor();
    let (current, take_current) = (area.take_left(width), area.take_left(BUTTON));
    let (result, take_incoming) = (area.take_left(width), area.take_left(BUTTON));
    Columns { current, take_current, result, take_incoming, incoming: area }
}

pub(super) fn paint(painter: &mut Painter, view: &MergeView) {
    let rects = view.rects;
    paint_header(painter, rects.header, view);
    painter.fill(rects.names, painter.theme.panel_bg);
    let names = columns(rects.names);
    let titles =
        [(names.current, format!("Current: {}", view.names.0)), (names.result, "Result".to_string()), (names.incoming, format!("Incoming: {}", view.names.1))];

    for (area, title) in titles {
        painter.ui_text(area, area.x + PADDING, &title, painter.theme.text_dim);
    }

    painter.fill(rects.body, painter.theme.editor_bg);
    painter.scene.hit(rects.body, Target::MergePage);
    painter.scene.node("merge", &format!("{} and {}", view.names.0, view.names.1), rects.body);
    paint_rows(painter, rects.body, view);
}

fn paint_header(painter: &mut Painter, header: Rect, view: &MergeView) {
    painter.fill(header, painter.theme.panel_bg);
    let left = view.merge.open();
    let (notice, color) = match left {
        0 => ("Every conflict is decided".to_string(), painter.theme.success),
        left => (format!("{} to decide", count_of(left, "conflict", "s")), painter.theme.error),
    };
    painter.ui_text(header, header.x + PADDING, &notice, color);
    let button = |label, command, active| TextButton { label, command, enabled: true, active };
    let buttons = [
        button("Previous", "merge.previous_change", false),
        button("Next", "merge.next_change", false),
        button("Rest: Current", "merge.take_open_current", false),
        button("Rest: Incoming", "merge.take_open_incoming", false),
        button("Edit as Text", "merge.edit_as_text", false),
        TextButton { label: "Apply", command: "merge.apply", enabled: left == 0, active: left == 0 },
        button("Close", "merge.close", false),
    ];
    let width: f32 = buttons.iter().map(|button| painter.ui_width(button.label) + 18.0).sum();
    let mut at = (header.right() - width - 4.0).max(header.x + PADDING * 2.0 + painter.ui_width(&notice));

    for button in &buttons {
        at = paint_text_button(painter, header, at, button);
    }

    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
}

/// The colour of a passage; `taken` is whether the column is in use.
fn tint(painter: &Painter, chunk: &Chunk, taken: bool) -> Color {
    let theme = painter.theme;
    let color = match (chunk.kind, chunk.taken) {
        (ChunkKind::Conflict, Taken::Open) => return theme.error.with_alpha(46),
        (ChunkKind::Conflict, _) => theme.warning,
        (ChunkKind::Current, _) => theme.success,
        (ChunkKind::Incoming, _) => theme.accent,
        (ChunkKind::Both, _) => theme.success,
        (ChunkKind::Same, _) => return Color::rgba(0, 0, 0, 0),
    };
    color.with_alpha(if taken { 46 } else { 16 })
}

/// A line of one column.
struct Cell<'a> {
    number: Option<usize>,
    text: &'a str,
    tint: Color,
}

fn paint_cell(painter: &mut Painter, place: Rect, (cell, digits, column): (Cell, usize, usize)) {
    let width = painter.metrics.cell;
    painter.fill(place, if cell.number.is_some() { cell.tint } else { painter.theme.panel_bg });
    let Some(number) = cell.number else {
        return;
    };
    let mut text = place;
    let gutter = text.take_left((digits as f32 + 1.5) * width);
    let label = TextSpan { text: format!("{:>digits$}", number + 1), color: painter.theme.gutter_text };
    painter.code_line(Point::new(gutter.x + width / 2.0, gutter.y), gutter, vec![label]);
    let line = crate::util::truncate(cell.text, MAX_LINE).replace('\t', "    ");
    let shown: String = line.chars().skip(column).take((text.w / width) as usize + 1).collect();
    painter.code_line(Point::new(text.x, text.y), text, vec![TextSpan { text: shown, color: painter.theme.text }]);
}

fn paint_rows(painter: &mut Painter, body: Rect, view: &MergeView) {
    let (merge, line) = (&view.merge, painter.metrics.line);
    let longest = merge.current.len().max(merge.incoming.len()).max(merge.base.len());
    let digits = longest.to_string().len().max(3);
    // Lines of the result are counted from the top of the text.
    let mut result = view.rows.iter().take(view.scroll).filter(|row| row.result.is_some()).count();
    let visible = crate::util::rows_in(body, line) + 1;

    for (slot, (index, row)) in view.rows.iter().enumerate().skip(view.scroll).take(visible).enumerate() {
        let place = columns(Rect::new(body.x, body.y + slot as f32 * line, body.w, line).intersect(&body));
        let chunk = &merge.chunks[row.chunk];
        let same = chunk.kind == ChunkKind::Same;
        let column = |number, text, taken| (Cell { number, text, tint: tint(painter, chunk, taken) }, digits, view.column);
        let current = column(row.current, row.current.map_or("", |line| merge.current.line(line)), chunk.taken.has(MergeSide::Current));
        let incoming = column(row.incoming, row.incoming.map_or("", |line| merge.incoming.line(line)), chunk.taken.has(MergeSide::Incoming));
        let middle = column(row.result.map(|_| result), row.result.map_or("", |line| merge.line_of(line)), true);
        result += usize::from(row.result.is_some());
        paint_cell(painter, place.current, current);
        paint_cell(painter, place.result, middle);
        paint_cell(painter, place.incoming, incoming);
        let first = index == 0 || view.rows[index - 1].chunk != row.chunk;

        if first && !same && chunk.kind != ChunkKind::Both {
            paint_buttons(painter, &place, (row, chunk));
        }

        if view.at == Some(row.chunk) && !same {
            painter.fill(Rect::new(place.result.x, place.result.y, 3.0, place.result.h), painter.theme.accent);
        }
    }
}

/// The arrows that take a version into the result, and the cross that
/// takes neither.
fn paint_buttons(painter: &mut Painter, place: &Columns, (row, chunk): (&MergeRow, &Chunk)) {
    for (area, side, arrow) in [(place.take_current, MergeSide::Current, "\u{00BB}"), (place.take_incoming, MergeSide::Incoming, "\u{00AB}")] {
        let offers = chunk.kind == ChunkKind::Conflict || chunk.kind == if side == MergeSide::Current { ChunkKind::Current } else { ChunkKind::Incoming };

        if !offers {
            continue;
        }

        let taken = chunk.taken.has(side);
        let button = area.inset(1.0);
        painter.fill(button, if taken { painter.theme.accent } else { painter.theme.popup_bg });
        painter.ui_text_centered(button, arrow, if taken { Color::rgb(255, 255, 255) } else { painter.theme.text });
        let name = if side == MergeSide::Current { "current" } else { "incoming" };
        painter.widget(button, Target::MergeTake { chunk: row.chunk, side }, "button", &format!("Take the {name} version"));
    }

    if chunk.kind == ChunkKind::Conflict {
        let area = Rect::new(place.result.right() - BUTTON, place.result.y, BUTTON, place.result.h).inset(1.0).intersect(&place.result);
        painter.fill(area, if chunk.taken == Taken::Base { painter.theme.accent } else { painter.theme.popup_bg });
        painter.ui_text_centered(area, "\u{00D7}", painter.theme.text);
        painter.widget(area, Target::MergeNeither(row.chunk), "button", "Take neither version");
    }
}
