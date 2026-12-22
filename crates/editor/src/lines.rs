//! Whole-line commands: indent, outdent, duplicate, delete and move.

use crate::display::visual_column;
use crate::editing::{apply_mapped, apply_plans, commit, Ctx, SelEdit};
use aide_text::{movement, Edit, Rope, RopeExt, Selection, SelectionSet, Transaction};
use aide_workspace::IndentStyle;

/// Inclusive line ranges touched by the selections, merged and sorted.
pub(crate) fn selected_line_ranges(rope: &Rope, selections: &SelectionSet) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();

    for selection in selections.items() {
        let first = rope.offset_to_point(selection.start()).line;
        let last = last_selected_line(rope, selection, first);

        match ranges.last_mut() {
            Some(previous) if first <= previous.1 + 1 => previous.1 = previous.1.max(last),
            _ => ranges.push((first, last)),
        }
    }

    ranges
}

fn last_selected_line(rope: &Rope, selection: &Selection, first: usize) -> usize {
    let end = rope.offset_to_point(selection.end());

    if end.column == 0 && end.line > first {
        return end.line - 1;
    }

    end.line
}

fn selected_lines(rope: &Rope, selections: &SelectionSet) -> Vec<usize> {
    selected_line_ranges(rope, selections).into_iter().flat_map(|(first, last)| first..=last).collect()
}

/// Tab key: indents the selected lines, or inserts up to the next tab stop.
pub(crate) fn tab(ctx: &mut Ctx) -> bool {
    let rope = ctx.doc.rope().clone();
    let multiline =
        ctx.view.selections.items().iter().any(|selection| rope.offset_to_point(selection.start()).line != rope.offset_to_point(selection.end()).line);

    if multiline {
        return indent(ctx);
    }

    let width = ctx.doc.settings.indent_width.max(1);
    let style = ctx.doc.settings.indent_style;
    let plans = ctx
        .view
        .selections
        .items()
        .iter()
        .map(|selection| SelEdit::replace(selection.start(), selection.end(), tab_text(&rope, selection.start(), style, width)))
        .collect();
    apply_plans(ctx, plans)
}

fn tab_text(rope: &Rope, offset: usize, style: IndentStyle, width: usize) -> String {
    if style == IndentStyle::Tabs {
        return "\t".to_string();
    }

    let point = rope.offset_to_point(offset);
    let column = visual_column(&rope.line_prefix(point.line, point.column), point.column, width);
    " ".repeat(width - column % width)
}

pub(crate) fn indent(ctx: &mut Ctx) -> bool {
    let unit = ctx.doc.settings.indent_unit();
    let rope = ctx.doc.rope().clone();
    let edits = selected_lines(&rope, &ctx.view.selections)
        .into_iter()
        .filter(|line| rope.line_len(*line) > 0)
        .map(|line| Edit::insert(rope.line_start(line), unit.clone()))
        .collect();
    apply_transaction(ctx, edits)
}

pub(crate) fn outdent(ctx: &mut Ctx) -> bool {
    let width = ctx.doc.settings.indent_width.max(1);
    let rope = ctx.doc.rope().clone();
    let edits = selected_lines(&rope, &ctx.view.selections)
        .into_iter()
        .filter_map(|line| {
            let start = rope.line_start(line);
            let remove = outdent_len(&rope, line, width);
            (remove > 0).then(|| Edit::delete(start, start + remove))
        })
        .collect();
    apply_transaction(ctx, edits)
}

fn outdent_len(rope: &Rope, line: usize, width: usize) -> usize {
    let start = rope.line_start(line);

    if rope.char_at(start) == Some('\t') {
        return 1;
    }

    let indent = movement::first_non_blank(rope, line) - start;
    indent.min(width)
}

/// Duplicates each selection, or the whole line for a bare cursor.
pub(crate) fn duplicate(ctx: &mut Ctx) -> bool {
    let rope = ctx.doc.rope().clone();
    let plans = ctx.view.selections.items().iter().map(|selection| plan_duplicate(&rope, selection)).collect();
    apply_plans(ctx, plans)
}

fn plan_duplicate(rope: &Rope, selection: &Selection) -> SelEdit {
    if !selection.is_empty() {
        let text = rope.slice(selection.start()..selection.end()).to_string();
        let len = text.chars().count();
        return SelEdit { edit: Edit::insert(selection.end(), text), anchor: 0, head: len };
    }

    let point = rope.offset_to_point(selection.head);
    let end = rope.line_end(point.line);
    let text = format!("\n{}", rope.line_text(point.line));
    let caret = 1 + point.column;
    SelEdit { edit: Edit::insert(end, text), anchor: caret, head: caret }
}

pub(crate) fn delete_lines(ctx: &mut Ctx) -> bool {
    let rope = ctx.doc.rope().clone();
    let edits = selected_line_ranges(&rope, &ctx.view.selections)
        .into_iter()
        .map(|(first, last)| {
            let range = movement::lines_range(&rope, first, last);
            let at_end = range.end == rope.len_chars() && range.start > 0 && rope.char_at(range.end - 1) != Some('\n');
            Edit::delete(if at_end { range.start - 1 } else { range.start }, range.end)
        })
        .collect();
    apply_transaction(ctx, edits)
}

/// Moves the selected lines one line up (`delta < 0`) or down.
pub(crate) fn move_lines(ctx: &mut Ctx, delta: isize) -> bool {
    let rope = ctx.doc.rope().clone();
    let ranges = selected_line_ranges(&rope, &ctx.view.selections);
    let &[(first, last)] = ranges.as_slice() else {
        return false;
    };
    let blocked = (delta < 0 && first == 0) || (delta > 0 && last + 1 >= rope.line_count());

    if blocked {
        return false;
    }

    let (from, to) = if delta < 0 { (first - 1, last) } else { (first, last + 1) };
    let mut lines: Vec<String> = (from..=to).map(|line| rope.line_text(line)).collect();
    let shift = rotate(&mut lines, delta < 0);
    let edit = Edit::new(rope.line_start(from), rope.line_end(to), lines.join("\n"));
    let after = ctx.view.selections.map(|selection| shifted(selection, shift));
    commit(ctx, &Transaction::single(edit), after)
}

/// Rotates the neighbour line to the other side; returns the cursor shift.
fn rotate(lines: &mut Vec<String>, up: bool) -> isize {
    if up {
        let neighbour = lines.remove(0);
        let shift = -(neighbour.chars().count() as isize + 1);
        lines.push(neighbour);
        return shift;
    }

    let neighbour = lines.pop().unwrap_or_default();
    let shift = neighbour.chars().count() as isize + 1;
    lines.insert(0, neighbour);
    shift
}

fn shifted(selection: &Selection, shift: isize) -> Selection {
    Selection::new((selection.anchor as isize + shift) as usize, (selection.head as isize + shift) as usize)
}

pub(crate) fn apply_transaction(ctx: &mut Ctx, edits: Vec<Edit>) -> bool {
    match Transaction::new(edits) {
        Ok(transaction) => apply_mapped(ctx, &transaction),
        Err(_) => false,
    }
}
