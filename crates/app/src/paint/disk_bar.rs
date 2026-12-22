//! Paints the bar under the tab row that says the file of the tab was
//! changed outside AIDE and asks what to do.

use super::agent::header_button;
use super::painter::Painter;
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Point, Rect};

const PADDING: f32 = 12.0;

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let (Some(bar), Some(notice)) = (ide.geometry.disk_bar, ide.disk_notice()) else {
        return;
    };
    let theme = painter.theme;
    painter.fill(bar, theme.panel_bg);
    painter.fill(Rect::new(bar.x, bar.y, 3.0, bar.h), theme.warning);
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), theme.border);
    painter.scene.hit(bar, Target::DiskBar);
    painter.ui_text(bar, bar.x + PADDING, &notice, theme.warning);
    painter.scene.node("disk-notice", &notice, bar);
    let mut x = bar.x + PADDING + painter.ui_width(&notice) + PADDING;

    for button in [("Reload from disk", "editor.reload_from_disk", theme.accent), ("Keep my version", "editor.keep_my_version", theme.text)] {
        x += header_button(painter, Point::new(x, bar.y), bar.h, button);
    }
}
