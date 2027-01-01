//! Paints the Compare page: two texts side by side, removed lines red on
//! the left, added ones green on the right, and within a changed line the
//! part that differs.

use super::git::{paint_text_button, TextButton};
use super::painter::Painter;
use crate::compare::{Compared, Side};
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Color, Point, Rect, TextSpan};
use aide_vcs::{changed_part, DiffRow, LineKind, SideRow};
use std::ops::Range;

const PADDING: f32 = 10.0;
/// Characters of a line that are looked at.
const MAX_LINE: usize = 2000;

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let (Some(compared), rects) = (&ide.editors.compare.compared, ide.editors.compare.rects) else {
        return;
    };
    paint_header(ide, painter, (rects.header, compared));
    painter.fill(rects.body, painter.theme.editor_bg);
    painter.scene.hit(rects.body, Target::ComparePage);
    painter.scene.node("compare", &compared.title(), rects.body);
    let (left, right) = halves(rects.names);
    let root = ide.workspace.as_ref().map(|workspace| format!("{}/", workspace.root)).unwrap_or_default();

    for (half, side) in [(left, &compared.left), (right, &compared.right)] {
        painter.fill(half, painter.theme.panel_bg);
        // Inside the project the folder of the project says nothing.
        let title = side.title();
        let shown = title.strip_prefix(&root).unwrap_or(&title);
        painter.ui_text(half, half.x + PADDING, shown, painter.theme.text_dim);
    }

    if let Some(note) = &compared.found.note {
        let place = Rect::new(rects.body.x, rects.body.y + 6.0, rects.body.w, painter.metrics.row).intersect(&rects.body);
        return painter.ui_text(place, place.x + PADDING, note, painter.theme.text_dim);
    }

    let found = &compared.found;
    paint_rows(painter, rects.body, &Sides { rows: &found.rows, sides: &found.sides, scroll: compared.scroll, column: compared.column, buttons: (&[], 0.0) });
}

fn halves(area: Rect) -> (Rect, Rect) {
    let half = (area.w / 2.0).floor();
    (Rect::new(area.x, area.y, half, area.h), Rect::new(area.x + half + 1.0, area.y, area.w - half - 1.0, area.h))
}

fn paint_header(ide: &Ide, painter: &mut Painter, (header, compared): (Rect, &Compared)) {
    painter.fill(header, painter.theme.panel_bg);
    let found = &compared.found;
    let mut x = header.x + PADDING;
    let changes = crate::util::count_of(found.changes.len(), "change", "s");
    let place = compared.at.map_or(changes, |at| format!("change {} of {}", at + 1, found.changes.len()));
    let counts = [(format!("+{}", found.added), painter.theme.success), (format!("-{}", found.removed), painter.theme.error), (place, painter.theme.text_dim)];

    for (text, color) in counts.into_iter().filter(|_| found.note.is_none()) {
        painter.ui_text(header, x, &text, color);
        x += painter.ui_width(&text) + 10.0;
    }

    let some = !found.changes.is_empty();
    let buttons = [
        TextButton { label: "Previous", command: "compare.previous", enabled: some, active: false },
        TextButton { label: "Next", command: "compare.next", enabled: some, active: false },
        TextButton { label: "Changes Only", command: "compare.toggle_changes_only", enabled: true, active: ide.editors.compare.changes_only },
        TextButton { label: "Swap", command: "compare.swap", enabled: true, active: false },
        TextButton { label: "Close", command: "compare.close", enabled: true, active: false },
    ];
    let restore = TextButton { label: "Restore", command: "history.restore_compared", enabled: true, active: true };
    let earlier = [&compared.left, &compared.right].into_iter().any(|side| matches!(side, Side::Version { .. }));
    let buttons: Vec<TextButton> = earlier.then_some(restore).into_iter().chain(buttons).collect();
    let width: f32 = buttons.iter().map(|button| painter.ui_width(button.label) + 18.0).sum();
    let mut at = (header.right() - width - 4.0).max(x);

    for button in &buttons {
        at = paint_text_button(painter, header, at, button);
    }

    painter.fill(Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0), painter.theme.border);
}

/// Two texts side by side, and what of them is in view.
pub(super) struct Sides<'a> {
    pub rows: &'a [DiffRow],
    pub sides: &'a [SideRow],
    pub scroll: usize,
    /// Columns scrolled to the right.
    pub column: usize,
    /// The rows that end in buttons, and how wide these are.
    pub buttons: (&'a [usize], f32),
}

/// One half of a row.
struct Half<'a> {
    row: Option<&'a DiffRow>,
    /// Characters that differ from the line on the other side.
    differs: Range<usize>,
    text: String,
    on_right: bool,
    /// What the buttons at the end take.
    taken: f32,
}

pub(super) fn paint_rows(painter: &mut Painter, body: Rect, view: &Sides) {
    let line = painter.metrics.line;
    let (left, right) = halves(body);
    let last = view.rows.iter().rev().find_map(|row| row.old_line.max(row.new_line)).unwrap_or(1);
    let digits = last.to_string().len().max(3);
    let visible = crate::util::rows_in(body, line) + 1;
    let text_of = |row: Option<&DiffRow>| row.map_or(String::new(), |row| crate::util::truncate(&row.text, MAX_LINE).replace('\t', "    "));

    for (slot, sides) in view.sides.iter().skip(view.scroll).take(visible).enumerate() {
        let rows = [sides.left, sides.right].map(|index| index.map(|index| &view.rows[index]));
        let [old, new] = rows.map(text_of);
        let pair = sides.left != sides.right && sides.left.is_some() && sides.right.is_some();
        let (old_part, new_part) = if pair { changed_part(&old, &new) } else { (0..0, 0..0) };
        let parts = [(left, old, old_part), (right, new, new_part)];
        let has_buttons = view.buttons.0.binary_search(&(view.scroll + slot)).is_ok();

        for (index, (area, text, differs)) in parts.into_iter().enumerate() {
            let place = Rect::new(area.x, area.y + slot as f32 * line, area.w, line).intersect(&area);
            let taken = if has_buttons && index == 1 { view.buttons.1 } else { 0.0 };
            let half = Half { row: rows[index], differs, text, on_right: index == 1, taken };
            paint_half(painter, place, (&half, digits, view.column));
        }
    }

    painter.fill(Rect::new(left.right(), body.y, 1.0, body.h), painter.theme.border);
}

fn tint(painter: &Painter, row: Option<&DiffRow>) -> Option<Color> {
    match row.map(|row| row.kind) {
        Some(LineKind::Added) => Some(painter.theme.success.with_alpha(36)),
        Some(LineKind::Removed) => Some(painter.theme.error.with_alpha(36)),
        Some(LineKind::Hunk) => Some(painter.theme.hover),
        Some(LineKind::Same) => None,
        // There is no line on this side.
        None => Some(painter.theme.panel_bg),
    }
}

fn paint_half(painter: &mut Painter, place: Rect, (half, digits, column): (&Half, usize, usize)) {
    let cell = painter.metrics.cell;
    let mut text = place;
    let gutter = text.take_left((digits as f32 + 1.5) * cell);
    text.w = (text.w - half.taken).max(0.0);

    if let Some(color) = tint(painter, half.row) {
        painter.fill(place, color);
    }

    let Some(row) = half.row else {
        return;
    };
    let line = if half.on_right { row.new_line } else { row.old_line };

    if let Some(line) = line {
        let number = TextSpan { text: format!("{line:>digits$}"), color: painter.theme.gutter_text };
        painter.code_line(Point::new(gutter.x + cell / 2.0, gutter.y), gutter, vec![number]);
    }

    if !half.differs.is_empty() {
        let color = if half.on_right { painter.theme.success } else { painter.theme.error };
        let from = half.differs.start.saturating_sub(column) as f32 * cell;
        let width = half.differs.end.saturating_sub(column.max(half.differs.start)) as f32 * cell;
        painter.fill(Rect::new(text.x + from, text.y, width, text.h).intersect(&text), color.with_alpha(80));
    }

    let color = if row.kind == LineKind::Hunk { painter.theme.text_dim } else { painter.theme.text };
    let shown: String = half.text.chars().skip(column).take((text.w / cell) as usize + 1).collect();
    painter.code_line(Point::new(text.x, text.y), text, vec![TextSpan { text: shown, color }]);
}
