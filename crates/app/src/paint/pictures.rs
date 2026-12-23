//! Paints a picture in place of the text of its tab.

use super::git::{paint_text_button, TextButton};
use super::painter::Painter;
use crate::pictures::{Content, PictureView};
use crate::target::Target;
use aide_ui::{Color, Rect};

const PADDING: f32 = 12.0;
/// Side of the squares behind see-through parts.
const SQUARE: f32 = 16.0;
/// From this scale on single pixels are seen as squares.
const CRISP_FROM: f32 = 2.0;

/// The room of the picture below the bar with its buttons.
pub(crate) fn split(mut area: Rect, row: f32) -> (Rect, Rect) {
    (area.take_top(row + 10.0), area)
}

/// Paints the picture; the pane with the keyboard has the buttons.
pub(super) fn paint(painter: &mut Painter, pane: Rect, (view, primary): (&PictureView, bool)) {
    let (bar, area) = split(pane, painter.metrics.row);
    painter.fill(bar, painter.theme.panel_bg);

    if primary {
        painter.scene.hit(area, Target::PictureArea);
    }

    let about = match &view.content {
        Content::Loading => "Reading the picture\u{2026}".to_string(),
        Content::Failed(error) => format!("The picture cannot be shown: {error}"),
        Content::Ready(loaded) => {
            let place = view.place();

            if !loaded.opaque {
                paint_squares(painter, place.intersect(&area));
            }

            painter.scene.picture((place, area), &loaded.picture, view.scale() >= CRISP_FROM);
            painter.scene.node("picture", &loaded.about, place.intersect(&area));
            format!("{} \u{00B7} {:.0}%", loaded.about, view.scale() * 100.0)
        }
    };
    painter.ui_text(bar, bar.x + PADDING, &about, painter.theme.text_dim);

    if primary && matches!(view.content, Content::Ready(_)) {
        paint_buttons(painter, bar, (view, bar.x + PADDING * 2.0 + painter.ui_width(&about)));
    }
}

fn paint_buttons(painter: &mut Painter, bar: Rect, (view, from): (&PictureView, f32)) {
    let buttons = [
        TextButton { label: "Fit", command: "view.zoom_reset", enabled: true, active: view.zoom.is_none() },
        TextButton { label: "1:1", command: "view.picture_actual_size", enabled: true, active: view.zoom == Some(1.0) },
        TextButton { label: "\u{2212}", command: "view.zoom_out", enabled: true, active: false },
        TextButton { label: "+", command: "view.zoom_in", enabled: true, active: false },
    ];
    let width: f32 = buttons.iter().map(|button| painter.ui_width(button.label) + 18.0).sum();
    let mut at = (bar.right() - width - 4.0).max(from);

    for button in &buttons {
        at = paint_text_button(painter, bar, at, button);
    }
}

/// Squares that show where a picture is see-through.
fn paint_squares(painter: &mut Painter, area: Rect) {
    painter.fill(area, Color::rgb(204, 204, 204));
    let (columns, rows) = ((area.w / SQUARE).ceil() as usize, (area.h / SQUARE).ceil() as usize);

    for row in 0..rows {
        for column in (row % 2..columns).step_by(2) {
            let square = Rect::new(area.x + column as f32 * SQUARE, area.y + row as f32 * SQUARE, SQUARE, SQUARE);
            painter.fill(square.intersect(&area), Color::rgb(255, 255, 255));
        }
    }
}
