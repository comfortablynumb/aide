use crate::document::Document;
use crate::editing::{apply_mapped, apply_plans, Ctx, SelEdit};
use crate::lines::selected_line_ranges;
use aide_text::{movement, Edit, Rope, RopeExt, Selection, Transaction};

/// Toggles the language's line comment on every selected line.
pub(crate) fn toggle_line_comment(ctx: &mut Ctx) -> bool {
    let Some(token) = ctx.doc.settings.comment_line.clone() else {
        return false;
    };
    let rope = ctx.doc.rope().clone();
    let lines: Vec<usize> =
        selected_line_ranges(&rope, &ctx.view.selections).into_iter().flat_map(|(first, last)| first..=last).filter(|line| !is_blank(&rope, *line)).collect();

    if lines.is_empty() {
        return false;
    }

    let all_commented = lines.iter().all(|line| is_commented(&rope, *line, &token));
    let edits = if all_commented { uncomment(&rope, &lines, &token) } else { comment(&rope, &lines, &token) };

    match Transaction::new(edits) {
        Ok(transaction) => apply_mapped(ctx, &transaction),
        Err(_) => false,
    }
}

/// Puts each selection between the language's block comment marks, or
/// takes them away; without a selection the caret goes between new ones.
pub(crate) fn toggle_block_comment(ctx: &mut Ctx) -> bool {
    let Some((open, close)) = block_marks(ctx.doc) else {
        return false;
    };
    let rope = ctx.doc.rope().clone();
    let plan = |selection: &Selection| {
        let (start, end) = (selection.start(), selection.end());
        let text = rope.slice(start..end).to_string();
        let inner = text.strip_prefix(&open).and_then(|rest| rest.strip_suffix(&close));

        if let Some(inner) = inner {
            let inner = inner.strip_prefix(' ').unwrap_or(inner);
            let inner = inner.strip_suffix(' ').unwrap_or(inner).to_string();
            return SelEdit { anchor: 0, head: inner.chars().count(), edit: Edit::new(start, end, inner) };
        }

        let commented = format!("{open} {text} {close}");
        let (inside, length) = (open.chars().count() + 1, commented.chars().count());
        let (anchor, head) = if text.is_empty() { (inside, inside) } else { (0, length) };
        SelEdit { anchor, head, edit: Edit::new(start, end, commented) }
    };
    let plans = ctx.view.selections.items().iter().map(plan).collect();
    apply_plans(ctx, plans)
}

/// The marks of the file's language: from its table, or those of C for
/// the languages whose line comments are like C's.
fn block_marks(document: &Document) -> Option<(String, String)> {
    if let Some((open, close)) = document.lexical().and_then(|lexical| lexical.block_comment()) {
        return Some((open.to_string(), close.to_string()));
    }

    let like_c = document.settings.comment_line.as_deref() == Some("//");
    like_c.then(|| ("/*".to_string(), "*/".to_string()))
}

fn is_blank(rope: &Rope, line: usize) -> bool {
    movement::first_non_blank(rope, line) == rope.line_end(line)
}

fn indent_of(rope: &Rope, line: usize) -> usize {
    movement::first_non_blank(rope, line) - rope.line_start(line)
}

fn is_commented(rope: &Rope, line: usize, token: &str) -> bool {
    rope.line_text(line).trim_start().starts_with(token)
}

fn comment(rope: &Rope, lines: &[usize], token: &str) -> Vec<Edit> {
    let column = lines.iter().map(|line| indent_of(rope, *line)).min().unwrap_or(0);
    lines.iter().map(|line| Edit::insert(rope.line_start(*line) + column, format!("{token} "))).collect()
}

fn uncomment(rope: &Rope, lines: &[usize], token: &str) -> Vec<Edit> {
    lines
        .iter()
        .map(|line| {
            let start = movement::first_non_blank(rope, *line);
            let mut end = start + token.chars().count();

            if rope.char_at(end) == Some(' ') {
                end += 1;
            }

            Edit::delete(start, end)
        })
        .collect()
}
