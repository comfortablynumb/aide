//! Paints a terminal: the cells the program drew, with their colours,
//! and the cursor.

use super::painter::Painter;
use crate::ide::Ide;
use crate::term_session::{TermPlace, TermSession};
use aide_term::{palette, palette_on_light, Cell, Color as TermColor, Style};
use aide_ui::{Color, Point, Rect, TextSpan, Theme};

/// Cells next to each other that are drawn alike.
struct Run {
    start: usize,
    /// Cells it covers.
    width: usize,
    text: String,
    fg: Color,
    bg: Option<Color>,
    underline: bool,
    /// Only characters every monospace font has at the width of a cell;
    /// others are placed one by one, so that a font standing in for a
    /// missing character cannot shift the rest of the line.
    plain: bool,
}

pub(super) fn named(theme: &Theme, color: TermColor) -> Option<Color> {
    let (r, g, b) = match color {
        TermColor::Default => return None,
        TermColor::Indexed(index) if theme.is_light() => palette_on_light(index),
        TermColor::Indexed(index) => palette(index),
        TermColor::Rgb(r, g, b) => (r, g, b),
    };
    Some(Color::rgb(r, g, b))
}

fn mix(a: Color, b: Color) -> Color {
    let half = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
    Color::rgb(half(a.r, b.r), half(a.g, b.g), half(a.b, b.b))
}

/// Text and background colours of a cell; no background means the
/// page's own. The cell under the cursor swaps them.
fn look(painter: &Painter, style: Style, cursor: bool) -> (Color, Option<Color>) {
    let theme = painter.theme;
    let (mut fg, mut bg) = (named(theme, style.fg).unwrap_or(theme.text), named(theme, style.bg));

    if style.inverse != cursor {
        (fg, bg) = (bg.unwrap_or(theme.editor_bg), Some(fg));
    }

    if style.dim {
        fg = mix(fg, bg.unwrap_or(theme.editor_bg));
    }

    (fg, bg)
}

fn runs(painter: &Painter, cells: &[Cell], cursor: Option<usize>) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();

    for (col, cell) in cells.iter().enumerate() {
        if cell.is_spacer() {
            if let Some(run) = runs.last_mut() {
                run.width += 1;
            }

            continue;
        }

        let (fg, bg) = look(painter, cell.style, cursor == Some(col));
        let (plain, underline) = (cell.ch.is_ascii(), cell.style.underline);
        let joins = |run: &Run| run.plain && plain && run.fg == fg && run.bg == bg && run.underline == underline;

        match runs.last_mut().filter(|run| joins(run)) {
            Some(run) => {
                run.text.push(cell.ch);
                run.width += 1;
            }
            None => runs.push(Run { start: col, width: 1, text: cell.ch.to_string(), fg, bg, underline, plain }),
        }
    }

    runs
}

/// One line of the screen at `origin`; `cursor` is the column the
/// cursor block is on, if it is on this line.
fn paint_row(painter: &mut Painter, place: (Point, Rect), cells: &[Cell], cursor: Option<usize>) {
    let (origin, clip) = place;
    let (line, cell) = (painter.metrics.line, painter.metrics.cell);

    for run in runs(painter, cells, cursor) {
        let area = Rect::new(origin.x + run.start as f32 * cell, origin.y, run.width as f32 * cell, line);

        if area.x >= clip.right() {
            break;
        }

        if let Some(bg) = run.bg {
            painter.fill(area, bg);
        }

        if run.underline {
            painter.fill(Rect::new(area.x, area.bottom() - 2.0, area.w, 1.0), run.fg);
        }

        if !run.text.trim().is_empty() {
            painter.code_line(Point::new(area.x, area.y), clip, vec![TextSpan { text: run.text, color: run.fg }]);
        }
    }
}

/// Underlines the path or address the mouse is on while Ctrl is held, on
/// every row it takes up.
fn paint_link(ide: &Ide, painter: &mut Painter, (session, place): (&TermSession, TermPlace)) {
    let Some(link) = ide.input.link.term.as_ref().filter(|link| link.place == place) else {
        return;
    };
    let (area, line, cell) = (ide.term_rect(place), painter.metrics.line, painter.metrics.cell);

    for (row, columns) in link.rest.iter().map(|(row, columns)| (*row, columns)).chain([(link.line, &link.columns)]) {
        if let Some(row) = row.checked_sub(session.first_line()).filter(|row| *row < session.screen.size().0) {
            let (x, y) = (area.x + columns.start as f32 * cell, area.y + (row + 1) as f32 * line - 2.0);
            painter.fill(Rect::new(x, y, columns.len() as f32 * cell, 1.0), painter.theme.accent);
        }
    }
}

/// The cursor of a terminal that does not have the keyboard: a frame.
pub(super) fn paint_idle_cursor(painter: &mut Painter, cell: Rect) {
    let color = painter.theme.text_dim;

    for edge in [
        Rect::new(cell.x, cell.y, cell.w, 1.0),
        Rect::new(cell.x, cell.bottom() - 1.0, cell.w, 1.0),
        Rect::new(cell.x, cell.y, 1.0, cell.h),
        Rect::new(cell.right() - 1.0, cell.y, 1.0, cell.h),
    ] {
        painter.fill(edge, color);
    }
}

/// Marks the selected cells of a row; cells with a background of their
/// own are drawn over it.
fn paint_selected(painter: &mut Painter, session: &TermSession, (row, origin): (usize, Point)) {
    let Some(selection) = session.selection else {
        return;
    };
    let columns = selection.columns(session.first_line() + row, session.screen.size().1);
    let (line, cell) = (painter.metrics.line, painter.metrics.cell);
    painter.fill(Rect::new(origin.x + columns.start as f32 * cell, origin.y, columns.len() as f32 * cell, line), painter.theme.selection);
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter, (session, place): (&TermSession, TermPlace)) {
    let area = ide.term_rect(place);
    let (line, cell) = (painter.metrics.line, painter.metrics.cell);
    let focused = ide.term_focused(place);
    let cursor = session.screen.cursor().filter(|_| session.scroll == 0 && session.is_running());

    for row in 0..session.screen.size().0 {
        let origin = Point::new(area.x, area.y + row as f32 * line);
        let column = cursor.filter(|(cursor_row, _)| *cursor_row == row).map(|(_, column)| column);
        paint_selected(painter, session, (row, origin));
        paint_row(painter, (origin, area), session.screen.line(row, session.scroll), column.filter(|_| focused));

        if let Some(column) = column.filter(|_| !focused) {
            paint_idle_cursor(painter, Rect::new(origin.x + column as f32 * cell, origin.y, cell, line));
        }
    }

    paint_link(ide, painter, (session, place));
    let node = match place {
        TermPlace::Agent => "agent-terminal",
        TermPlace::Shell => "terminal",
        TermPlace::Run => "run-terminal",
        TermPlace::Debug => "debug-terminal",
    };
    painter.scene.node(node, &session.screen.text().join("\n"), area);
}
