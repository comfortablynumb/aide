//! What is marked behind the text of the editor: the matches of the last
//! search, other places of the selected text, and the bracket that
//! belongs to the one at the caret. Only the lines in view are looked at.

use super::editor::EditorFrame;
use super::painter::Painter;
use crate::ide::Ide;
use aide_editor::matching_bracket;
use aide_text::RopeExt;
use aide_ui::Color;
use std::ops::Range;

/// Selections of this many characters show where else their text is.
const SELECTED: Range<usize> = 2..200;

/// The byte ranges of `needle` in `text`, one after another.
fn places_of(text: &str, needle: &str) -> Vec<Range<usize>> {
    text.match_indices(needle).map(|(at, _)| at..at + needle.len()).collect()
}

/// The selected text, when it is one worth looking for elsewhere.
fn selected_text(frame: &EditorFrame) -> Option<String> {
    let selection = frame.view.selections.primary();
    let single = frame.view.selections.len() == 1 && SELECTED.contains(&(selection.end() - selection.start()));
    let text = single.then(|| frame.document.rope().slice(selection.start()..selection.end()).to_string())?;
    (!text.contains('\n') && !text.trim().is_empty()).then_some(text)
}

pub(super) fn paint(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    let marks = ide.find.marks.as_ref().filter(|_| frame.primary);
    let selected = selected_text(frame).filter(|_| marks.is_none());

    if marks.is_some() || selected.is_some() {
        let (found, same) = (painter.theme.warning.with_alpha(70), painter.theme.accent.with_alpha(50));

        for line in frame.lines() {
            let text = frame.document.rope().line_prefix(line, frame.shown_chars(line));
            let (places, color) = match (marks, &selected) {
                (Some(marks), _) => (marks.pattern.find_iter(&text).map(|hit| hit.range()).filter(|hit| !hit.is_empty()).collect(), found),
                (None, Some(needle)) => (places_of(&text, needle), same),
                (None, None) => return,
            };
            paint_places(frame, painter, (line, &text, &places), color);
        }
    }

    if frame.primary && marks.is_none() && selected.is_none() {
        paint_occurrences(ide, frame, painter);
    }

    paint_brackets(frame, painter);

    if frame.primary {
        paint_link(ide, frame, painter);
    }
}

/// The line under a name that a click goes to the definition of.
fn paint_link(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    let Some(name) = ide.input.link.name.as_ref().filter(|name| name.end <= frame.document.rope().len_chars()) else {
        return;
    };
    let start = frame.document.rope().offset_to_point(name.start);

    for span in frame.spans(start.line, start.column..start.column + name.len(), &painter.metrics) {
        painter.fill(aide_ui::Rect::new(span.x, span.bottom() - 2.0, span.w, 1.0), painter.theme.accent);
    }
}

/// The other places of the symbol the caret rests on.
fn paint_occurrences(ide: &Ide, frame: &EditorFrame, painter: &mut Painter) {
    let rope = frame.document.rope();
    let color = painter.theme.accent.with_alpha(50);

    for line in frame.lines() {
        let start = rope.line_start(line);

        for place in ide.occurrences_in(frame.document.path.as_deref(), start..rope.line_end(line)) {
            let end = place.end.min(rope.line_end(line));
            fill_cells(frame, painter, (line, place.start.max(start) - start..end - start), color);
        }
    }
}

fn paint_places(frame: &EditorFrame, painter: &mut Painter, (line, text, places): (usize, &str, &[Range<usize>]), color: Color) {
    for place in places {
        let start = text[..place.start].chars().count();
        let length = text[place.clone()].chars().count();
        fill_cells(frame, painter, (line, start..start + length), color);
    }
}

fn fill_cells(frame: &EditorFrame, painter: &mut Painter, (line, columns): (usize, Range<usize>), color: Color) {
    for span in frame.spans(line, columns, &painter.metrics) {
        painter.fill(span, color);
    }
}

fn paint_brackets(frame: &EditorFrame, painter: &mut Painter) {
    let selection = frame.view.selections.primary();

    if !frame.focused || !selection.is_empty() || frame.view.selections.len() > 1 {
        return;
    }

    let rope = frame.document.rope();
    let Some((here, other)) = matching_bracket(rope, selection.head) else {
        return;
    };
    let color = painter.theme.accent.with_alpha(90);

    for at in [here, other] {
        let point = rope.offset_to_point(at);

        if frame.is_visible(point.line) {
            fill_cells(frame, painter, (point.line, point.column..point.column + 1), color);
        }
    }
}
