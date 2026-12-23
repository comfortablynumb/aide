//! Growing the selection step by step (word, text in brackets, line,
//! block, everything) and shrinking it again; selecting a rectangle.

use crate::document::Document;
use crate::editing::Ctx;
use crate::{display, folds};
use aide_text::{movement, Point, Rope, RopeExt, Selection, SelectionSet};
use std::ops::Range;

/// How far a bracket around the selection is looked for.
const BRACKET_REACH: usize = 20_000;

/// Selects the next larger piece of text around every selection.
pub(crate) fn extend(ctx: &mut Ctx) {
    let grown = ctx.view.selections.map(|selection| {
        let range = selection.start()..selection.end();
        let next = next_larger(ctx.doc, &range);
        Selection::new(next.start, next.end)
    });

    if grown != ctx.view.selections {
        let before = std::mem::replace(&mut ctx.view.selections, grown);
        ctx.view.grown.push((before, ctx.view.selections.clone()));
    }
}

/// Goes back to what was selected before the last [`extend`].
pub(crate) fn shrink(ctx: &mut Ctx) {
    match ctx.view.grown.pop() {
        Some((before, after)) if after == ctx.view.selections => ctx.view.selections = before,
        _ => ctx.view.grown.clear(),
    }
}

fn next_larger(document: &Document, range: &Range<usize>) -> Range<usize> {
    let rope = document.rope();
    let (first, last) = (rope.offset_to_point(range.start).line, rope.offset_to_point(range.end).line);
    let text_start = rope.line_start(first) + rope.line_text(first).chars().take_while(|c| c.is_whitespace()).count();
    let tab_width = document.settings.indent_width.max(1);
    let block = folds::block_around(rope, first, tab_width).map(|block| lines(rope, block.first, block.last + 1));
    let mut choices = vec![
        movement::word_range_at(rope, range.start),
        text_start.min(range.start)..rope.line_end(last),
        lines(rope, first, last),
        block.unwrap_or(0..rope.len_chars()),
    ];
    choices.extend(brackets_around(rope, range).into_iter().flatten());

    if let Some(node) = node_around(document, range) {
        choices.push(node);
    }

    let larger = |choice: &Range<usize>| choice.start <= range.start && choice.end >= range.end && choice.len() > range.len();
    choices.into_iter().filter(larger).min_by_key(Range::len).unwrap_or(0..rope.len_chars())
}

/// Whole lines, with the end of the last one.
fn lines(rope: &Rope, first: usize, last: usize) -> Range<usize> {
    movement::lines_range(rope, first, last.min(rope.line_count().saturating_sub(1)))
}

/// The smallest piece of the syntax tree larger than `range`.
fn node_around(document: &Document, range: &Range<usize>) -> Option<Range<usize>> {
    let rope = document.rope();
    let (start, end) = (rope.char_to_byte(range.start), rope.char_to_byte(range.end));
    let mut node = document.tree()?.root_node().descendant_for_byte_range(start, end)?;

    while node.end_byte() - node.start_byte() <= end - start {
        node = node.parent()?;
    }

    Some(rope.byte_to_char(node.start_byte())..rope.byte_to_char(node.end_byte()))
}

/// The text in the brackets around `range`, without and with them.
fn brackets_around(rope: &Rope, range: &Range<usize>) -> Option<[Range<usize>; 2]> {
    let mut closed = Vec::new();

    for at in (range.start.saturating_sub(BRACKET_REACH)..range.start).rev() {
        let c = rope.char(at);

        if matches!(c, ')' | ']' | '}') {
            closed.push(c);
        } else if matches!(c, '(' | '[' | '{') && closed.pop().is_none() {
            let (_, other) = crate::brackets::matching_bracket(rope, at)?;
            return (other >= range.end).then(|| [at + 1..other, at..other + 1]);
        }
    }

    None
}

/// A selection on every line between two places, all from one cell to
/// another: the rectangle with these corners.
pub(crate) fn rectangle(ctx: &Ctx, (from, to): (Corner, Corner)) -> SelectionSet {
    let rope = ctx.doc.rope();
    let tab_width = ctx.doc.settings.indent_width.max(1);
    let last = rope.line_count().saturating_sub(1);
    let (top, bottom) = (from.line.min(to.line).min(last), from.line.max(to.line).min(last));
    let offset = |line: usize, text: &str, cell| rope.point_to_offset(Point::new(line, display::offset_for_visual_column(text, cell, tab_width)));
    let items = (top..=bottom).filter(|line| !ctx.view.folds.is_hidden(*line)).filter_map(|line| {
        let text = rope.line_text(line);
        let reaches = display::visual_column(&text, usize::MAX, tab_width) >= from.cell.min(to.cell);
        (reaches || top == bottom).then(|| Selection::new(offset(line, &text, from.cell), offset(line, &text, to.cell)))
    });
    let mut items: Vec<Selection> = items.collect();

    if items.is_empty() {
        return SelectionSet::single(ctx.view.selections.primary());
    }

    // The last one is the primary: it is the one kept in view.
    if to.line < from.line {
        items.reverse();
    }

    SelectionSet::from_vec(items)
}

/// A line and a cell in it, which may be past its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Corner {
    pub line: usize,
    pub cell: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{apply_action, DocumentConfig, EditorAction, Motion, View};

    fn open(text: &str, caret: usize) -> (Document, View) {
        let view = View { selections: SelectionSet::single(Selection::cursor(caret)), ..View::default() };
        (Document::new(text, DocumentConfig::default()), view)
    }

    fn selected(document: &Document, view: &View) -> Vec<String> {
        view.selections.items().iter().map(|item| document.rope().slice(item.start()..item.end()).to_string()).collect()
    }

    #[test]
    fn the_selection_grows_and_shrinks_step_by_step() {
        let (mut document, mut view) = open("top\n  call(one two, x)\n", 13);
        let mut seen = Vec::new();

        for _ in 0..7 {
            apply_action(&mut document, &mut view, EditorAction::ExtendSelection);
            seen.push(selected(&document, &view).remove(0));
        }

        assert_eq!(seen[..5], ["one", "one two, x", "(one two, x)", "call(one two, x)", "  call(one two, x)\n"]);
        assert_eq!((seen[5].as_str(), &seen[5]), ("top\n  call(one two, x)\n", &seen[6]), "everything is where it ends");
        apply_action(&mut document, &mut view, EditorAction::ShrinkSelection);
        apply_action(&mut document, &mut view, EditorAction::ShrinkSelection);
        assert_eq!(selected(&document, &view), ["call(one two, x)"]);
        apply_action(&mut document, &mut view, EditorAction::Move { motion: Motion::Left, extend: false });
        apply_action(&mut document, &mut view, EditorAction::ShrinkSelection);
        assert_eq!(selected(&document, &view), [""], "nothing to go back to after moving away");
    }

    #[test]
    fn a_rectangle_takes_the_same_cells_of_every_line() {
        let (mut document, mut view) = open("abcdef\nab\n\nabcdef", 0);
        let rectangle = |from, to| EditorAction::SelectRectangle { from, to };
        apply_action(&mut document, &mut view, rectangle(Corner { line: 0, cell: 2 }, Corner { line: 3, cell: 4 }));
        assert_eq!(selected(&document, &view), ["cd", "", "cd"], "a line that ends before it has no part in it");
        assert_eq!(document.rope().offset_to_point(view.selections.primary().head).line, 3);
        apply_action(&mut document, &mut view, EditorAction::Insert("-".into()));
        assert_eq!(document.buffer().text(), "ab-ef\nab-\n\nab-ef");
        apply_action(&mut document, &mut view, rectangle(Corner { line: 3, cell: 4 }, Corner { line: 0, cell: 2 }));
        assert_eq!(document.rope().offset_to_point(view.selections.primary().head), Point::new(0, 2), "dragged up");
    }

    #[test]
    fn the_caret_steps_over_a_fold_and_editing_in_it_opens_it() {
        let (mut document, mut view) = open("a\n    b\n    c\nd\n", 8);
        apply_action(&mut document, &mut view, EditorAction::Fold);
        assert_eq!((view.folds.at(0).is_some(), view.selections.primary().head), (true, 1), "the caret goes to the line that is left");
        apply_action(&mut document, &mut view, EditorAction::Move { motion: Motion::Down, extend: false });
        assert_eq!(document.rope().offset_to_point(view.selections.primary().head).line, 3);
        apply_action(&mut document, &mut view, EditorAction::Move { motion: Motion::Up, extend: false });
        assert_eq!(document.rope().offset_to_point(view.selections.primary().head).line, 0);
        apply_action(&mut document, &mut view, EditorAction::SetCursor { offset: 7, extend: false });
        assert!(view.folds.is_empty(), "going to a hidden place shows it");
        apply_action(&mut document, &mut view, EditorAction::FoldAll);
        apply_action(&mut document, &mut view, EditorAction::ToggleFold(Some(0)));
        assert!(view.folds.is_empty());
    }
}
