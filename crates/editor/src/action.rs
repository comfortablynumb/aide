use crate::brackets::matching_bracket;
use crate::comment::{toggle_block_comment, toggle_line_comment};
use crate::document::Document;
use crate::editing::Ctx;
use crate::view::View;
use crate::{lines, multicursor, transform, typing};
use aide_text::{movement, Rope, RopeExt, Selection, SelectionSet};

/// Cursor motions shared by move and select commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocumentStart,
    DocumentEnd,
    PageUp,
    PageDown,
}

/// Every command the editor understands. Keymaps, the command palette and
/// agent tools all go through this one enum.
#[derive(Debug, Clone, PartialEq)]
pub enum EditorAction {
    Insert(String),
    Paste(String),
    Newline,
    Backspace,
    Delete,
    DeleteWordLeft,
    DeleteWordRight,
    Tab,
    Indent,
    Outdent,
    Move {
        motion: Motion,
        extend: bool,
    },
    SetCursor {
        offset: usize,
        extend: bool,
    },
    AddCursor {
        offset: usize,
    },
    SetSelections(SelectionSet),
    SelectAll,
    SelectWordAt(usize),
    SelectLineAt(usize),
    AddCursorAbove,
    AddCursorBelow,
    AddNextOccurrence,
    SelectAllOccurrences,
    CollapseSelections,
    Undo,
    Redo,
    DuplicateLine,
    DeleteLine,
    MoveLinesUp,
    MoveLinesDown,
    ToggleLineComment,
    ToggleBlockComment,
    JoinLines,
    SortLines,
    ChangeCase {
        upper: bool,
    },
    /// A new line below the caret's, wherever in it the caret is.
    StartNewLine,
    /// From a bracket to the one that belongs to it.
    GoToBracket,
}

/// Runs `action`. Returns true when the document text changed.
pub fn apply_action(doc: &mut Document, view: &mut View, action: EditorAction) -> bool {
    let mut ctx = Ctx { doc, view };

    match action {
        EditorAction::Insert(text) => typing::insert_text(&mut ctx, &text),
        EditorAction::Paste(text) => typing::insert_raw(&mut ctx, &text),
        EditorAction::Newline => typing::newline(&mut ctx),
        EditorAction::Backspace => typing::backspace(&mut ctx),
        EditorAction::Delete => typing::delete_to(&mut ctx, movement::right),
        EditorAction::DeleteWordLeft => typing::delete_to(&mut ctx, movement::word_left),
        EditorAction::DeleteWordRight => typing::delete_to(&mut ctx, movement::word_right),
        EditorAction::Tab => lines::tab(&mut ctx),
        EditorAction::Indent => lines::indent(&mut ctx),
        EditorAction::Outdent => lines::outdent(&mut ctx),
        EditorAction::DuplicateLine => lines::duplicate(&mut ctx),
        EditorAction::DeleteLine => lines::delete_lines(&mut ctx),
        EditorAction::MoveLinesUp => lines::move_lines(&mut ctx, -1),
        EditorAction::MoveLinesDown => lines::move_lines(&mut ctx, 1),
        EditorAction::ToggleLineComment => toggle_line_comment(&mut ctx),
        EditorAction::ToggleBlockComment => toggle_block_comment(&mut ctx),
        EditorAction::JoinLines => transform::join_lines(&mut ctx),
        EditorAction::SortLines => transform::sort_lines(&mut ctx),
        EditorAction::ChangeCase { upper } => transform::change_case(&mut ctx, upper),
        EditorAction::StartNewLine => {
            move_all(&mut ctx, Motion::LineEnd, false);
            typing::newline(&mut ctx)
        }
        EditorAction::Undo => restore(&mut ctx, Document::undo),
        EditorAction::Redo => restore(&mut ctx, Document::redo),
        other => {
            navigate(&mut ctx, other);
            false
        }
    }
}

fn restore(ctx: &mut Ctx, step: fn(&mut Document) -> Option<SelectionSet>) -> bool {
    match step(ctx.doc) {
        Some(selections) => {
            ctx.view.selections = selections;
            ctx.view.reveal_cursor(ctx.doc.rope());
            true
        }
        None => false,
    }
}

/// Selection-only commands; they also close the current undo group.
fn navigate(ctx: &mut Ctx, action: EditorAction) {
    ctx.doc.break_undo_group();
    let len = ctx.doc.rope().len_chars();

    match action {
        EditorAction::Move { motion, extend } => move_all(ctx, motion, extend),
        EditorAction::SetCursor { offset, extend } => set_cursor(ctx, offset.min(len), extend),
        EditorAction::AddCursor { offset } => ctx.view.selections.push(Selection::cursor(offset.min(len))),
        EditorAction::SetSelections(selections) => ctx.view.selections = selections.clamped(len),
        EditorAction::SelectAll => ctx.view.selections = SelectionSet::single(Selection::new(0, len)),
        EditorAction::SelectWordAt(offset) => select_range(ctx, movement::word_range_at(ctx.doc.rope(), offset)),
        EditorAction::SelectLineAt(offset) => {
            let line = ctx.doc.rope().offset_to_point(offset).line;
            select_range(ctx, movement::lines_range(ctx.doc.rope(), line, line));
        }
        EditorAction::AddCursorAbove => multicursor::add_cursor_vertical(ctx, -1),
        EditorAction::AddCursorBelow => multicursor::add_cursor_vertical(ctx, 1),
        EditorAction::AddNextOccurrence => multicursor::add_next_occurrence(ctx),
        EditorAction::SelectAllOccurrences => multicursor::select_all_occurrences(ctx),
        EditorAction::CollapseSelections => collapse(ctx),
        EditorAction::GoToBracket => {
            if let Some((_, other)) = matching_bracket(ctx.doc.rope(), ctx.view.selections.primary().head) {
                set_cursor(ctx, other, false);
            }
        }
        _ => {}
    }

    if !matches!(ctx.view.selections.len(), 0) {
        ctx.view.reveal_cursor(ctx.doc.rope());
    }
}

fn set_cursor(ctx: &mut Ctx, offset: usize, extend: bool) {
    let primary = ctx.view.selections.primary();
    ctx.view.selections = SelectionSet::single(primary.moved_to(offset, extend));
}

fn select_range(ctx: &mut Ctx, range: std::ops::Range<usize>) {
    ctx.view.selections = SelectionSet::single(Selection::new(range.start, range.end));
}

fn collapse(ctx: &mut Ctx) {
    if ctx.view.selections.len() > 1 {
        ctx.view.selections.collapse_to_primary();
        return;
    }

    let head = ctx.view.selections.primary().head;
    ctx.view.selections = SelectionSet::single(Selection::cursor(head));
}

fn move_all(ctx: &mut Ctx, motion: Motion, extend: bool) {
    let rope = ctx.doc.rope();
    let page = ctx.view.visible_lines.max(2) as isize - 1;
    ctx.view.selections = ctx.view.selections.map(|selection| move_one(rope, selection, MoveSpec { motion, extend, page }));
}

struct MoveSpec {
    motion: Motion,
    extend: bool,
    page: isize,
}

fn move_one(rope: &Rope, selection: &Selection, spec: MoveSpec) -> Selection {
    let head = selection.head;

    if !spec.extend && !selection.is_empty() {
        match spec.motion {
            Motion::Left => return Selection::cursor(selection.start()),
            Motion::Right => return Selection::cursor(selection.end()),
            _ => {}
        }
    }

    let lines = match spec.motion {
        Motion::Up => Some(-1),
        Motion::Down => Some(1),
        Motion::PageUp => Some(-spec.page),
        Motion::PageDown => Some(spec.page),
        _ => None,
    };

    if let Some(delta) = lines {
        let moved = movement::vertical(rope, head, delta, selection.goal_column);
        let mut result = selection.moved_to(moved.offset, spec.extend);
        result.goal_column = Some(moved.goal_column);
        return result;
    }

    selection.moved_to(horizontal_target(rope, head, spec.motion), spec.extend)
}

fn horizontal_target(rope: &Rope, head: usize, motion: Motion) -> usize {
    match motion {
        Motion::Left => movement::left(rope, head),
        Motion::Right => movement::right(rope, head),
        Motion::WordLeft => movement::word_left(rope, head),
        Motion::WordRight => movement::word_right(rope, head),
        Motion::LineStart => movement::line_start(rope, head),
        Motion::LineEnd => movement::line_end(rope, head),
        Motion::DocumentStart => 0,
        _ => rope.len_chars(),
    }
}
