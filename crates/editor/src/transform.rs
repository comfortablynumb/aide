//! Commands that rewrite the selected text: joining and sorting lines,
//! and changing case.

use crate::editing::{apply_plans, Ctx, SelEdit};
use crate::lines::{apply_transaction, selected_line_ranges};
use aide_text::{movement, Edit, RopeExt, Selection};

/// Joins the selected lines into one, or the caret's line with the next.
/// The break and the spaces around it become one space.
pub(crate) fn join_lines(ctx: &mut Ctx) -> bool {
    let rope = ctx.doc.rope().clone();
    let last_line = rope.line_count().saturating_sub(1);
    let mut breaks: Vec<usize> = selected_line_ranges(&rope, &ctx.view.selections)
        .into_iter()
        .flat_map(|(first, last)| first..last.max(first + 1))
        .filter(|line| *line < last_line)
        .collect();
    breaks.dedup();
    let edits = breaks
        .iter()
        .map(|&line| {
            let kept = rope.line_text(line).trim_end().chars().count();
            let (start, end) = (rope.line_start(line) + kept, movement::first_non_blank(&rope, line + 1));
            // Nothing before the first line of a group needs no space.
            let leads = kept == 0 && !(line > 0 && breaks.contains(&(line - 1)));
            let gap = if leads || end == rope.line_end(line + 1) { "" } else { " " };
            Edit::new(start, end, gap)
        })
        .collect();
    apply_transaction(ctx, edits)
}

/// Sorts each group of selected lines.
pub(crate) fn sort_lines(ctx: &mut Ctx) -> bool {
    let rope = ctx.doc.rope().clone();
    let edits = selected_line_ranges(&rope, &ctx.view.selections)
        .into_iter()
        .filter_map(|(first, last)| {
            let lines: Vec<String> = (first..=last).map(|line| rope.line_text(line)).collect();
            let mut sorted = lines.clone();
            sorted.sort();
            (sorted != lines).then(|| Edit::new(rope.line_start(first), rope.line_end(last), sorted.join("\n")))
        })
        .collect();
    apply_transaction(ctx, edits)
}

/// Writes the selections, or the word at a caret, in upper or lower case.
pub(crate) fn change_case(ctx: &mut Ctx, upper: bool) -> bool {
    let rope = ctx.doc.rope().clone();
    let plan = |selection: &Selection| {
        let range = if selection.is_empty() { movement::word_range_at(&rope, selection.head) } else { selection.start()..selection.end() };
        let text = rope.slice(range.clone()).to_string();
        let changed = if upper { text.to_uppercase() } else { text.to_lowercase() };
        let length = changed.chars().count();
        // The selection stays, and a caret stays where it was.
        let (anchor, head) = if selection.is_empty() { (selection.head - range.start, selection.head - range.start) } else { (0, length) };
        SelEdit { edit: Edit::new(range.start, range.end, changed), anchor: anchor.min(length), head: head.min(length) }
    };
    let plans = ctx.view.selections.items().iter().map(plan).collect();
    apply_plans(ctx, plans)
}

#[cfg(test)]
mod tests {
    use crate::{apply_action, Document, DocumentConfig, EditorAction, View};
    use aide_text::{Selection, SelectionSet};

    /// `action` on `text` with one selection: the text and the selection after.
    fn run(text: &str, (anchor, head): (usize, usize), action: EditorAction) -> (String, (usize, usize)) {
        let mut settings = DocumentConfig::default();
        settings.settings.comment_line = Some("//".to_string());
        let (mut document, mut view) = (Document::new(text, settings), View::default());
        view.selections = SelectionSet::single(Selection::new(anchor, head));
        apply_action(&mut document, &mut view, action);
        let primary = view.selections.primary();
        (document.buffer().text(), (primary.start(), primary.end()))
    }

    #[test]
    fn joins_lines_with_one_space() {
        assert_eq!(run("let a =  \n    1;\nb\n", (0, 0), EditorAction::JoinLines).0, "let a = 1;\nb\n");
        assert_eq!(run("a\n\n  b\nc", (0, 6), EditorAction::JoinLines).0, "a b\nc", "an empty line adds nothing");
        assert_eq!(run("last", (0, 0), EditorAction::JoinLines).0, "last");
    }

    #[test]
    fn sorts_the_selected_lines() {
        assert_eq!(run("z\nc\na\nb\n", (2, 8), EditorAction::SortLines).0, "z\na\nb\nc\n");
    }

    #[test]
    fn changes_the_case_of_the_word_or_the_selection() {
        assert_eq!(run("one two", (5, 5), EditorAction::ChangeCase { upper: true }), ("one TWO".to_string(), (5, 5)));
        assert_eq!(run("One TWO", (0, 7), EditorAction::ChangeCase { upper: false }), ("one two".to_string(), (0, 7)));
    }

    #[test]
    fn a_block_comment_wraps_the_selection_and_goes_again() {
        let (text, range) = run("a + b", (4, 5), EditorAction::ToggleBlockComment);
        assert_eq!((text.as_str(), range), ("a + /* b */", (4, 11)));
        assert_eq!(run(&text, range, EditorAction::ToggleBlockComment), ("a + b".to_string(), (4, 5)));
        assert_eq!(run("x", (1, 1), EditorAction::ToggleBlockComment), ("x/*  */".to_string(), (4, 4)), "the caret goes inside");
    }

    #[test]
    fn a_new_line_starts_from_anywhere_in_a_line() {
        assert_eq!(run("  abc\nd", (3, 3), EditorAction::StartNewLine), ("  abc\n  \nd".to_string(), (8, 8)));
    }

    #[test]
    fn jumps_to_the_matching_bracket() {
        assert_eq!(run("f(ab)", (1, 1), EditorAction::GoToBracket).1, (4, 4));
        assert_eq!(run("f(ab)", (4, 4), EditorAction::GoToBracket).1, (1, 1));
    }
}
