use crate::editing::{apply_mapped, Ctx};
use crate::lines::selected_line_ranges;
use aide_text::{movement, Edit, Rope, RopeExt, Transaction};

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
