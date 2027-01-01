//! The list of what a rename changes, in the Usages tool window: a box
//! to tick per file, and the lines with the old and the new name.

use super::painter::Painter;
use crate::ide::Ide;
use crate::panels::{PanelLine, Tone};
use crate::refactor::{Piece, Preview, PreviewRow};
use crate::target::Target;
use crate::util::count_of;
use aide_ui::{Point, Rect, TextSpan};
use aide_vcs::Check;

const PADDING: f32 = 12.0;
const CHECK: f32 = 13.0;

/// The previewed change, when `window` shows one.
pub(super) fn shown_in<'a>(ide: &'a Ide, window: &str) -> Option<&'a Preview> {
    ide.lsp.refactor.preview.as_ref().filter(|_| window == "usages")
}

/// One row: the name of a file, or a line of it.
pub(super) fn paint_row(painter: &mut Painter, row: Rect, (preview, at, line): (&Preview, PreviewRow, &PanelLine)) {
    let previewed = &preview.files[at.file];
    let base = super::panel::tone_color(painter, line.tone);

    let Some(place) = at.place.and_then(|place| previewed.places.get(place)) else {
        let spans = vec![TextSpan { text: line.text.clone(), color: base }];
        return painter.code_line(Point::new(row.x + PADDING + CHECK + 9.0, row.y), row, spans);
    };
    let dim = painter.theme.text_dim;
    let mut spans = vec![TextSpan { text: format!("{:>6}  ", place.line), color: dim }];
    let plain = |text: &str| text.replace('\t', "    ");

    for piece in &place.pieces {
        match piece {
            Piece::Same(text) => spans.push(TextSpan { text: plain(text), color: base }),
            Piece::Replaced { old, new } if line.tone == Tone::Normal => spans.extend([
                TextSpan { text: plain(old), color: painter.theme.error },
                TextSpan { text: "\u{2192}".into(), color: dim },
                TextSpan { text: plain(new), color: painter.theme.success },
            ]),
            Piece::Replaced { old, .. } => spans.push(TextSpan { text: plain(old), color: base }),
        }
    }

    painter.code_line(Point::new(row.x + PADDING, row.y), row, spans);
}

/// The box of a file, over its row.
pub(super) fn paint_check(ide: &Ide, painter: &mut Painter, (row, index): (Rect, usize)) {
    let Some(preview) = ide.lsp.refactor.preview.as_ref() else {
        return;
    };
    let Some(at) = preview.rows().nth(index).filter(|at| at.place.is_none()) else {
        return;
    };
    let previewed = &preview.files[at.file];
    let place = Rect::new(row.x + PADDING, row.y + ((row.h - CHECK) / 2.0).round(), CHECK, CHECK).intersect(&row);
    super::git::paint_check(painter, place, if previewed.included { Check::On } else { Check::Off });
    painter.widget(place.inset(-3.0).intersect(&row), Target::PreviewCheck(at.file), "checkbox", &previewed.file.path);
}

/// The buttons that make the change or give it up, behind the tabs.
pub(super) fn paint_buttons(painter: &mut Painter, (header, x): (Rect, f32), preview: &Preview) {
    let label = format!("Rename in {}", count_of(preview.included(), "File", "s"));
    let after = x + super::panel::paint_header_button(painter, (header, x), (&label, "refactor.apply_preview", painter.theme.accent));
    super::panel::paint_header_button(painter, (header, after), ("Cancel", "refactor.cancel_preview", painter.theme.text));
}
