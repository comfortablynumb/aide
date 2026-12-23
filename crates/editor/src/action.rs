use crate::brackets::matching_bracket;
use crate::comment::{toggle_block_comment, toggle_line_comment};
use crate::document::Document;
use crate::editing::Ctx;
use crate::expand::{self, Corner};
use crate::folds::{self, Folds};
use crate::snippet::{self, Snippet};
use crate::view::View;
use crate::{lines, multicursor, transform, typing};
use aide_text::movement::VerticalMove;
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
    /// The next larger piece of text around the selection, and back.
    ExtendSelection,
    ShrinkSelection,
    /// The rectangle between two corners, a selection on each line.
    SelectRectangle {
        from: Corner,
        to: Corner,
    },
    /// Folds the block at the caret, or opens it.
    Fold,
    Unfold,
    /// A snippet in place of the `typed` characters before each caret.
    InsertSnippet {
        snippet: Snippet,
        typed: usize,
    },
    /// The same for the block at the caret, or the one that begins at a line.
    ToggleFold(Option<usize>),
    FoldAll,
    UnfoldAll,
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
        // Tab goes through the places of a snippet while one is filled in.
        EditorAction::Tab => !snippet::step(&mut ctx, true) && lines::tab(&mut ctx),
        EditorAction::Indent => lines::indent(&mut ctx),
        EditorAction::Outdent => !snippet::step(&mut ctx, false) && lines::outdent(&mut ctx),
        EditorAction::InsertSnippet { snippet, typed } => snippet::insert(&mut ctx, &snippet, typed),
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
    let known = ctx.doc.pending_changes().len();

    match step(ctx.doc) {
        Some(selections) => {
            ctx.view.selections = selections;
            ctx.view.follow(&ctx.doc.pending_changes()[known..]);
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
        EditorAction::ExtendSelection => expand::extend(ctx),
        EditorAction::ShrinkSelection => expand::shrink(ctx),
        EditorAction::SelectRectangle { from, to } => ctx.view.selections = expand::rectangle(ctx, (from, to)),
        EditorAction::Fold => fold(ctx, None),
        EditorAction::Unfold => unfold(ctx, None),
        EditorAction::ToggleFold(line) => {
            let folded = ctx.view.folds.at(line.unwrap_or_else(|| caret_line(ctx))).is_some();

            match folded {
                true => unfold(ctx, line),
                false => fold(ctx, line),
            }
        }
        EditorAction::FoldAll => {
            ctx.view.folds = folds::outer_blocks(ctx.doc.rope(), ctx.doc.settings.indent_width.max(1));
            leave_folds(ctx);
        }
        EditorAction::UnfoldAll => ctx.view.folds.clear(),
        _ => {}
    }

    if !matches!(ctx.view.selections.len(), 0) {
        ctx.view.reveal_cursor(ctx.doc.rope());
    }
}

fn caret_line(ctx: &Ctx) -> usize {
    ctx.doc.rope().offset_to_point(ctx.view.selections.primary().head).line
}

fn fold(ctx: &mut Ctx, line: Option<usize>) {
    let line = line.unwrap_or_else(|| caret_line(ctx));

    if let Some(block) = folds::block_around(ctx.doc.rope(), line, ctx.doc.settings.indent_width.max(1)) {
        ctx.view.folds.add(block);
        leave_folds(ctx);
    }
}

fn unfold(ctx: &mut Ctx, line: Option<usize>) {
    let line = line.unwrap_or_else(|| caret_line(ctx));
    ctx.view.folds.remove(line);
}

/// Moves the carets that were folded away to the line that stands for
/// their block.
fn leave_folds(ctx: &mut Ctx) {
    let (rope, folds) = (ctx.doc.rope(), &ctx.view.folds);
    ctx.view.selections = ctx.view.selections.map(|selection| {
        let line = rope.offset_to_point(selection.head).line;

        match folds.is_hidden(line) {
            true => Selection::cursor(rope.line_end(folds.shown(line))),
            false => *selection,
        }
    });
}

fn set_cursor(ctx: &mut Ctx, offset: usize, extend: bool) {
    let primary = ctx.view.selections.primary();
    ctx.view.selections = SelectionSet::single(primary.moved_to(offset, extend));
}

fn select_range(ctx: &mut Ctx, range: std::ops::Range<usize>) {
    ctx.view.selections = SelectionSet::single(Selection::new(range.start, range.end));
}

fn collapse(ctx: &mut Ctx) {
    ctx.view.tour = None;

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
    let view = &*ctx.view;
    ctx.view.selections = view.selections.map(|selection| move_one(rope, selection, MoveSpec { motion, extend, page, view }));
}

struct MoveSpec<'a> {
    motion: Motion,
    extend: bool,
    page: isize,
    view: &'a View,
}

/// How many lines of the text `rows` rows up or down are, given what is
/// folded between them.
fn lines_of(folds: &Folds, line: usize, rows: isize) -> isize {
    let row = folds.row_of(line) as isize + rows;

    match row < 0 {
        true => -1 - line as isize,
        false => folds.line_of_row(row as usize) as isize - line as isize,
    }
}

/// Moves up or down by rows of the view, keeping the goal column.
fn move_rows(rope: &Rope, view: &View, (head, goal): (usize, Option<usize>), rows: isize) -> VerticalMove {
    if view.wrap.is_none() {
        return movement::vertical(rope, head, lines_of(&view.folds, rope.offset_to_point(head).line, rows), goal);
    }

    let (point, from) = (rope.offset_to_point(head), view.row_at(rope, head));
    let row = view.rows_of(rope, from.line).row(from.row);
    let cell = view.cell_of(rope, point);
    let goal_column = goal.unwrap_or(cell - row.cells.start + row.indent);
    let to = view.walk(rope, from, rows);

    if to == from {
        // There is no row further on: to the start or the end of the text.
        return VerticalMove { offset: if rows < 0 { 0 } else { rope.len_chars() }, goal_column };
    }

    let cell = view.rows_of(rope, to.line).cell_at(to.row, goal_column);
    VerticalMove { offset: rope.line_start(to.line) + view.column_at(rope, to.line, cell), goal_column }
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

    if let Some(rows) = lines {
        let moved = move_rows(rope, spec.view, (head, selection.goal_column), rows);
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
