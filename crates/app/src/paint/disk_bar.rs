//! Paints the bar under the tab row that says the file of the tab was
//! changed outside AIDE and asks what to do.

use super::icons::Icon;
use super::painter::Painter;
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::{Color, Rect};

const PADDING: f32 = 12.0;
const ICON: f32 = 16.0;
/// How dark the answers are on the bar, the suggested one and the other.
const FILLED: u8 = 235;
const TINTED: u8 = 28;

struct Answer {
    label: &'static str,
    command: &'static str,
    text: Color,
    back: Color,
}

fn answers(painter: &Painter) -> [Answer; 2] {
    let (back, text) = (painter.theme.notice_bg, painter.theme.notice_text);
    [
        Answer { label: "Reload from disk", command: "editor.reload_from_disk", text: back, back: text.with_alpha(FILLED) },
        Answer { label: "Keep my version", command: "editor.keep_my_version", text, back: text.with_alpha(TINTED) },
    ]
}

/// Draws one answer as a filled button; returns its width.
fn paint_answer(painter: &mut Painter, bar: Rect, x: f32, answer: &Answer) -> f32 {
    let width = painter.ui_width(answer.label) + 2.0 * PADDING;
    let area = Rect::new(x, bar.y + 5.0, width, bar.h - 10.0);
    painter.fill(area, answer.back);
    painter.ui_text_centered(area, answer.label, answer.text);
    painter.widget(area, Target::Command(answer.command.into()), "button", answer.label);
    width
}

pub(crate) fn paint(ide: &Ide, painter: &mut Painter) {
    let (Some(bar), Some(notice)) = (ide.geometry.disk_bar, ide.disk_notice()) else {
        return;
    };
    let theme = painter.theme;
    painter.fill(bar, theme.notice_bg);
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), theme.notice_text.with_alpha(70));
    painter.scene.hit(bar, Target::DiskBar);
    painter.icon(Rect::new(bar.x + PADDING, bar.y, ICON, bar.h), Icon::Problems, theme.notice_text);
    let text_x = bar.x + PADDING + ICON + 8.0;
    painter.ui_text(bar, text_x, &notice, theme.notice_text);
    painter.scene.node("disk-notice", &notice, bar);
    let mut x = text_x + painter.ui_width(&notice) + 2.0 * PADDING;

    for answer in answers(painter) {
        x += paint_answer(painter, bar, x, &answer) + 8.0;
    }
}
