use crate::display::{offset_for_visual_column, visual_column};
use crate::editing::Ctx;
use crate::search::{find_all, find_next, SearchOptions};
use aide_text::{movement, Rope, RopeExt, Selection, SelectionSet};

const EXACT: SearchOptions = SearchOptions { case_sensitive: true, whole_word: false };

/// Adds a cursor on the line above (`delta < 0`) or below the outermost one.
pub(crate) fn add_cursor_vertical(ctx: &mut Ctx, delta: isize) {
    let rope = ctx.doc.rope();
    let width = ctx.doc.settings.indent_width.max(1);
    let items = ctx.view.selections.items();
    let source = if delta < 0 { items[0] } else { items[items.len() - 1] };
    let point = rope.offset_to_point(source.head);
    let target = ctx.view.folds.step(point.line, delta);

    if target == point.line || target >= rope.line_count() {
        return;
    }

    let column = visual_column(&rope.line_text(point.line), point.column, width);
    let line = target;
    let offset = rope.line_start(line) + offset_for_visual_column(&rope.line_text(line), column, width);
    ctx.view.selections.push(Selection::cursor(offset));
    ctx.view.reveal_cursor(ctx.doc.rope());
}

/// Selects the word under the cursor, or adds the next occurrence of the
/// selected text as another selection.
pub(crate) fn add_next_occurrence(ctx: &mut Ctx) {
    let rope = ctx.doc.rope();
    let primary = ctx.view.selections.primary();

    if primary.is_empty() {
        select_word(ctx);
        return;
    }

    let needle = rope.slice(primary.start()..primary.end()).to_string();
    let last_end = ctx.view.selections.items().iter().map(Selection::end).max().unwrap_or(0);

    if let Some(found) = find_next(rope, &needle, last_end, EXACT) {
        ctx.view.selections.push(Selection::new(found.start, found.end));
        ctx.view.reveal_cursor(ctx.doc.rope());
    }
}

/// Selects every occurrence of the primary selection (or word under cursor).
pub(crate) fn select_all_occurrences(ctx: &mut Ctx) {
    if ctx.view.selections.primary().is_empty() {
        select_word(ctx);
    }

    let rope = ctx.doc.rope();
    let primary = ctx.view.selections.primary();

    if primary.is_empty() {
        return;
    }

    let needle = rope.slice(primary.start()..primary.end()).to_string();
    let found: Vec<Selection> = find_all(rope, &needle, EXACT).into_iter().map(|r| Selection::new(r.start, r.end)).collect();
    let primary_index = found.iter().position(|selection| selection.start() == primary.start()).unwrap_or(0);
    ctx.view.selections = SelectionSet::with_primary(found, primary_index);
}

fn select_word(ctx: &mut Ctx) {
    let rope: &Rope = ctx.doc.rope();
    let range = movement::word_range_at(rope, ctx.view.selections.primary().head);
    let index = ctx.view.selections.primary_index();
    let mut items = ctx.view.selections.items().to_vec();
    items[index] = Selection::new(range.start, range.end);
    ctx.view.selections = SelectionSet::with_primary(items, index);
}
