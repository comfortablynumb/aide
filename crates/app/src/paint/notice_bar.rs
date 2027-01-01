//! The yellow bars under the tab row: the file of the tab was changed
//! outside AIDE, or nothing of the folder is run before it is trusted.

use super::icons::Icon;
use super::painter::Painter;
use crate::ide::Ide;
use crate::target::Target;
use aide_ui::Rect;

const PADDING: f32 = 12.0;
const ICON: f32 = 16.0;
/// How dark the answers are on the bar, the suggested one and the other.
const FILLED: u8 = 235;
const TINTED: u8 = 28;

/// A button of the bar.
struct Answer {
    label: &'static str,
    command: &'static str,
    suggested: bool,
}

/// What a bar says, and the role it has for the tools.
struct Notice<'a> {
    role: &'static str,
    text: &'a str,
    answers: &'a [Answer],
}

const ON_DISK: [Answer; 2] = [
    Answer { label: "Reload from disk", command: "editor.reload_from_disk", suggested: true },
    Answer { label: "Keep my version", command: "editor.keep_my_version", suggested: false },
];
const TRUST: [Answer; 1] = [Answer { label: "Trust Folder...", command: "project.trust_dialog", suggested: true }];

/// Draws one answer as a filled button; returns its width.
fn paint_answer(painter: &mut Painter, bar: Rect, x: f32, answer: &Answer) -> f32 {
    let (back, text) = (painter.theme.notice_bg, painter.theme.notice_text);
    let (text, back) = if answer.suggested { (back, text.with_alpha(FILLED)) } else { (text, text.with_alpha(TINTED)) };
    let width = painter.ui_width(answer.label) + 2.0 * PADDING;
    let area = Rect::new(x, bar.y + 5.0, width, bar.h - 10.0);
    painter.fill(area, back);
    painter.ui_text_centered(area, answer.label, text);
    painter.widget(area, Target::Command(answer.command.into()), "button", answer.label);
    width
}

/// Paints the bar. Where it is narrow, the buttons cover the text.
fn paint_notice(painter: &mut Painter, bar: Rect, notice: &Notice) {
    let theme = painter.theme;
    painter.fill(bar, theme.notice_bg);
    painter.fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), theme.notice_text.with_alpha(70));
    painter.scene.hit(bar, Target::DiskBar);
    painter.icon(Rect::new(bar.x + PADDING, bar.y, ICON, bar.h), Icon::Problems, theme.notice_text);
    let text_x = bar.x + PADDING + ICON + 8.0;
    let buttons: f32 = notice.answers.iter().map(|answer| painter.ui_width(answer.label) + 2.0 * PADDING + 8.0).sum();
    let mut x = (text_x + painter.ui_width(notice.text) + 2.0 * PADDING).min(bar.right() - buttons).max(text_x);
    painter.ui_text(Rect::new(bar.x, bar.y, (x - PADDING - bar.x).max(0.0), bar.h), text_x, notice.text, theme.notice_text);
    painter.scene.node(notice.role, notice.text, bar);

    for answer in notice.answers {
        x += paint_answer(painter, bar, x, answer) + 8.0;
    }
}

/// The bar over a file that was changed outside AIDE.
pub(crate) fn paint_disk(ide: &Ide, painter: &mut Painter) {
    if let (Some(bar), Some(text)) = (ide.geometry.disk_bar, ide.disk_notice()) {
        paint_notice(painter, bar, &Notice { role: "disk-notice", text: &text, answers: &ON_DISK });
    }
}

/// The bar over everything while the folder is not trusted.
pub(crate) fn paint_trust(ide: &Ide, painter: &mut Painter) {
    if let Some(bar) = ide.geometry.trust_bar {
        paint_notice(painter, bar, &Notice { role: "trust-notice", text: crate::trust::NOTICE, answers: &TRUST });
    }
}
