//! Character-level commands: typing, auto-pairs, newline, deletion, paste.

use crate::editing::{apply_plans, Ctx, SelEdit};
use aide_text::{char_class, movement, CharClass, Edit, Rope, RopeExt, Selection};

/// Types `text` at every cursor, applying auto-pairs for single chars.
pub(crate) fn insert_text(ctx: &mut Ctx, text: &str) -> bool {
    let pairs = ctx.doc.settings.auto_pairs.clone();
    let rope = ctx.doc.rope().clone();
    let plans = ctx.view.selections.items().iter().map(|selection| plan_typed(&rope, selection, text, &pairs)).collect();
    apply_plans(ctx, plans)
}

/// Inserts `text` verbatim (paste). With one clipboard line per cursor, each
/// cursor receives its own line.
pub(crate) fn insert_raw(ctx: &mut Ctx, text: &str) -> bool {
    let selections = ctx.view.selections.items().to_vec();
    let lines: Vec<&str> = text.lines().collect();
    let distribute = selections.len() > 1 && lines.len() == selections.len();
    let plans = selections
        .iter()
        .enumerate()
        .map(|(index, selection)| {
            let piece = if distribute { lines[index] } else { text };
            SelEdit::replace(selection.start(), selection.end(), piece)
        })
        .collect();
    apply_plans(ctx, plans)
}

/// Inserts a line break, copying indentation and opening blocks.
pub(crate) fn newline(ctx: &mut Ctx) -> bool {
    let unit = ctx.doc.settings.indent_unit();
    let rope = ctx.doc.rope().clone();
    let plans = ctx.view.selections.items().iter().map(|selection| plan_newline(&rope, selection, &unit)).collect();
    apply_plans(ctx, plans)
}

pub(crate) fn backspace(ctx: &mut Ctx) -> bool {
    let pairs = ctx.doc.settings.auto_pairs.clone();
    let width = ctx.doc.settings.indent_width.max(1);
    let rope = ctx.doc.rope().clone();
    let plans = ctx
        .view
        .selections
        .items()
        .iter()
        .map(|selection| {
            let start = backspace_start(&rope, selection, width);
            let end = backspace_end(&rope, selection, &pairs);
            SelEdit::replace(start, end, "")
        })
        .collect();
    apply_plans(ctx, plans)
}

/// Deletes from each cursor to the offset `target` computes for it.
pub(crate) fn delete_to(ctx: &mut Ctx, target: fn(&Rope, usize) -> usize) -> bool {
    let rope = ctx.doc.rope().clone();
    let plans = ctx
        .view
        .selections
        .items()
        .iter()
        .map(|selection| {
            if !selection.is_empty() {
                return SelEdit::replace(selection.start(), selection.end(), "");
            }

            let other = target(&rope, selection.head);
            SelEdit::replace(other.min(selection.head), other.max(selection.head), "")
        })
        .collect();
    apply_plans(ctx, plans)
}

fn plan_typed(rope: &Rope, selection: &Selection, text: &str, pairs: &[String]) -> SelEdit {
    let mut chars = text.chars();
    let (Some(typed), None) = (chars.next(), chars.next()) else {
        return SelEdit::replace(selection.start(), selection.end(), text);
    };
    let next = rope.char_at(selection.end());

    if selection.is_empty() && next == Some(typed) && is_closer(pairs, typed) {
        return SelEdit::skip(selection.head, 1);
    }

    let Some(closer) = closer_for(pairs, typed) else {
        return SelEdit::replace(selection.start(), selection.end(), text);
    };

    if !selection.is_empty() {
        return surround(rope, selection, typed, closer);
    }

    if !should_pair(rope, selection.head, typed, closer) {
        return SelEdit::replace(selection.start(), selection.end(), text);
    }

    let pair: String = [typed, closer].iter().collect();
    SelEdit { edit: Edit::insert(selection.head, pair), anchor: 1, head: 1 }
}

fn surround(rope: &Rope, selection: &Selection, opener: char, closer: char) -> SelEdit {
    let inner = rope.slice(selection.start()..selection.end()).to_string();
    let len = inner.chars().count();
    let text = format!("{opener}{inner}{closer}");
    SelEdit { edit: Edit::new(selection.start(), selection.end(), text), anchor: 1, head: 1 + len }
}

fn should_pair(rope: &Rope, offset: usize, opener: char, closer: char) -> bool {
    let next_ok = match rope.char_at(offset) {
        None => true,
        Some(next) => next.is_whitespace() || matches!(next, ')' | ']' | '}' | ',' | ';'),
    };

    if opener != closer {
        return next_ok;
    }

    let previous_is_word = offset > 0 && char_class(rope.char(offset - 1)) == CharClass::Word;
    next_ok && !previous_is_word
}

fn closer_for(pairs: &[String], opener: char) -> Option<char> {
    pairs.iter().find_map(|pair| {
        let mut chars = pair.chars();
        (chars.next() == Some(opener)).then(|| chars.next()).flatten()
    })
}

fn is_closer(pairs: &[String], typed: char) -> bool {
    pairs.iter().any(|pair| pair.chars().nth(1) == Some(typed))
}

fn plan_newline(rope: &Rope, selection: &Selection, unit: &str) -> SelEdit {
    let (start, end) = (selection.start(), selection.end());
    let line = rope.offset_to_point(start).line;
    let line_start = rope.line_start(line);
    let indent_end = movement::first_non_blank(rope, line).min(start);
    let indent = rope.slice(line_start..indent_end).to_string();
    let before = last_non_blank_before(rope, line_start, start);
    let opens_block = matches!(before, Some('{' | '(' | '['));

    if !opens_block {
        return SelEdit::replace(start, end, format!("\n{indent}"));
    }

    let inner = format!("\n{indent}{unit}");
    let caret = inner.chars().count();
    let closes_here = matches!((before, rope.char_at(end)), (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']')));
    let text = if closes_here { format!("{inner}\n{indent}") } else { inner };
    SelEdit { edit: Edit::new(start, end, text), anchor: caret, head: caret }
}

fn last_non_blank_before(rope: &Rope, line_start: usize, offset: usize) -> Option<char> {
    (line_start..offset).rev().map(|index| rope.char(index)).find(|c| !c.is_whitespace())
}

fn backspace_start(rope: &Rope, selection: &Selection, indent_width: usize) -> usize {
    if !selection.is_empty() {
        return selection.start();
    }

    let head = selection.head;
    let point = rope.offset_to_point(head);
    let line_start = head - point.column;
    let in_indent = point.column > 0 && (line_start..head).all(|index| rope.char(index) == ' ');

    if in_indent {
        let previous_stop = (point.column - 1) / indent_width * indent_width;
        return line_start + previous_stop;
    }

    head.saturating_sub(1)
}

fn backspace_end(rope: &Rope, selection: &Selection, pairs: &[String]) -> usize {
    if !selection.is_empty() || selection.head == 0 {
        return selection.end();
    }

    let previous = rope.char(selection.head - 1);
    let inside_pair = closer_for(pairs, previous).is_some() && rope.char_at(selection.head) == closer_for(pairs, previous);

    if inside_pair {
        return selection.head + 1;
    }

    selection.head
}
