//! The rendered view of a Markdown file: headings, paragraphs, lists,
//! quotes, code, tables and images (laid out by `markdown/layout.rs`).

use super::painter::Painter;
use crate::ide::Ide;
use crate::markdown::layout::{Deco, Line, Piece, CELL_PAD};
use crate::markdown::{MarkdownView, Style, MARGIN};
use crate::target::Target;
use aide_ui::{Color, DrawTextSpec, Point, Rect};

fn piece_color(painter: &Painter, style: Style, quoted: bool) -> Color {
    match style {
        Style::Link => painter.theme.accent,
        Style::Code => painter.theme.syntax_color("string"),
        _ if quoted => painter.theme.text_dim,
        _ => painter.theme.text,
    }
}

/// What stands behind a line: `at` is its top left corner on screen.
fn paint_deco(painter: &mut Painter, line: &Line, at: Point, (width, clip): (f32, Rect)) {
    let row = Rect::new(at.x, at.y, width, line.height).intersect(&clip);

    match &line.deco {
        Deco::None => {}
        Deco::Rule | Deco::Underline => {
            let y = at.y + if line.deco == Deco::Rule { (line.height / 2.0).floor() } else { 1.0 };
            painter.fill(Rect::new(at.x, y, width, 1.0).intersect(&clip), painter.theme.separator);
        }
        Deco::CodeBack => painter.fill(row, painter.theme.toolbar_bg),
        Deco::QuoteBar => painter.fill(Rect::new(at.x, at.y, 3.0, line.height).intersect(&clip), painter.theme.accent),
        Deco::Row { edges, header } => {
            let table = Rect::new(at.x, at.y, edges.last().copied().unwrap_or(0.0), line.height).intersect(&clip);

            if *header {
                painter.fill(table, painter.theme.toolbar_bg);
            }

            painter.fill(Rect::new(table.x, at.y + line.height - 1.0, table.w, 1.0).intersect(&clip), painter.theme.separator);

            for edge in edges {
                painter.fill(Rect::new(at.x + edge, at.y, 1.0, line.height).intersect(&clip), painter.theme.separator);
            }
        }
    }
}

fn paint_line(ide: &Ide, painter: &mut Painter, line: &Line, (at, clip): (Point, Rect)) {
    let quoted = line.deco == Deco::QuoteBar;
    let cell_clip = |piece: &Piece| match &line.deco {
        Deco::Row { edges, .. } => {
            let right = edges.iter().find(|edge| **edge > piece.x).copied().unwrap_or(f32::MAX);
            Rect::new(at.x + piece.x, at.y, right - piece.x - CELL_PAD, line.height).intersect(&clip)
        }
        _ => clip,
    };

    for (index, piece) in line.pieces.iter().enumerate() {
        let clip = cell_clip(piece);
        let width = match &piece.picture {
            Some(shown) => {
                paint_picture(ide, painter, Rect::new(at.x + piece.x, at.y, shown.width, shown.height), (&shown.path, clip));
                shown.width
            }
            None => {
                let color = piece_color(painter, piece.style, quoted);
                let origin = Point::new(at.x + piece.x, at.y + painter.metrics.center(line.height, piece.size));
                painter.scene.label(DrawTextSpec { origin, clip, font: piece.font, size: piece.size }, &piece.text, color);
                link_width(painter, line, index)
            }
        };

        if let Some(link) = piece.link {
            let place = Rect::new(at.x + piece.x, at.y, width, line.height).intersect(&clip);

            if piece.style == Style::Link {
                painter.fill(Rect::new(place.x, at.y + line.height - 4.0, place.w, 1.0).intersect(&clip), painter.theme.accent);
            }

            painter.scene.hit(place, Target::MarkdownLink(link));
            painter.scene.node("link", &piece.text, place);
        }
    }
}

/// How wide a piece is when it is part of a link: the line under it runs
/// on under the space before the next word of the same link.
fn link_width(painter: &Painter, line: &Line, index: usize) -> f32 {
    let piece = &line.pieces[index];

    if piece.link.is_none() {
        return 0.0;
    }

    let goes_on = line.pieces.get(index + 1).is_some_and(|next| next.link == piece.link);
    painter.measurer.text_width(if goes_on { piece.text.as_str() } else { piece.text.trim_end() }, piece.font, piece.size)
}

/// An image, or its empty place until it was read.
fn paint_picture(ide: &Ide, painter: &mut Painter, place: Rect, (path, clip): (&str, Rect)) {
    match ide.editors.previews.shots.picture(path) {
        Some(picture) => painter.scene.picture((place, clip), picture, false),
        None => painter.fill(place.intersect(&clip), painter.theme.toolbar_bg),
    }

    painter.scene.node("image", path, place.intersect(&clip));
}

/// The buttons at the top right of a Markdown file that choose between
/// its text, its rendered view, and both.
pub(super) fn paint_switch(ide: &Ide, painter: &mut Painter, area: Rect) {
    if !ide.has_markdown_view() {
        return;
    }

    let (preview, beside) = ("markdown.toggle_preview", "markdown.toggle_side_by_side");
    let buttons = match ide.markdown_view() {
        MarkdownView::Text => [("Preview", preview), ("Side by Side", beside)],
        MarkdownView::Rendered => [("Source", preview), ("Side by Side", beside)],
        MarkdownView::Both => [("Preview", preview), ("Source", beside)],
    };
    let mut right = area.right() - super::editor::SCROLLBAR_WIDTH - 8.0;

    for (label, command) in buttons {
        let width = painter.ui_width(label) + 20.0;
        let button = Rect::new(right - width, area.y + 6.0, width, 24.0);
        painter.fill(button.inset(-1.0), painter.theme.separator);
        painter.fill(button, painter.theme.toolbar_bg);
        painter.ui_text_centered(button, label, painter.theme.text);
        painter.widget(button, Target::Command(command.into()), "button", label);
        right -= width + 6.0;
    }
}

/// The selected part of a line; `at` is its top left corner on screen.
fn paint_selection(ide: &Ide, painter: &mut Painter, (index, line): (usize, &Line), (at, clip): (Point, Rect)) {
    let Some(selection) = &ide.editors.previews.selection else {
        return;
    };

    if let Some((from, to)) = line.span(&selection.columns(index, usize::MAX), painter.measurer) {
        painter.fill(Rect::new(at.x + from, at.y, to - from, line.height).intersect(&clip), painter.theme.selection);
    }
}

/// Paints the rendered view, when one is shown, where it was laid out.
pub(super) fn paint(ide: &Ide, painter: &mut Painter) {
    let previews = &ide.editors.previews;
    let Some((area, laid)) = ide.geometry.markdown.zip(previews.laid.as_ref()) else {
        return;
    };
    let scroll = ide.markdown_scroll();
    let width = (area.w - MARGIN * 2.0).min(crate::markdown::MAX_WIDTH);
    painter.fill(Rect::new(area.x - 1.0, area.y, 1.0, area.h), painter.theme.separator);
    painter.scene.hit(area, Target::MarkdownView);
    painter.scene.node("markdown-view", &format!("{} lines", laid.lines.len()), area);
    let from = laid.lines.partition_point(|line| area.y + MARGIN + line.y + line.height - scroll < area.y);

    for (index, line) in laid.lines.iter().enumerate().skip(from) {
        let at = Point::new(area.x + MARGIN, area.y + MARGIN + line.y - scroll);

        if at.y > area.bottom() {
            break;
        }

        paint_deco(painter, line, at, (width, area));
        paint_selection(ide, painter, (index, line), (at, area));
        paint_line(ide, painter, line, (at, area));
    }
}
