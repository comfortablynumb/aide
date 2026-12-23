//! Shared plumbing for commands: turn per-selection edits into one
//! transaction and place the cursors afterwards.

use crate::document::Document;
use crate::view::View;
use aide_text::{Bias, Edit, EditSelections, Selection, SelectionSet, Transaction};

/// Document and view a command works on.
pub(crate) struct Ctx<'a> {
    pub doc: &'a mut Document,
    pub view: &'a mut View,
}

/// The edit for one selection and where its selection ends up. `anchor` and
/// `head` are char counts from the start of the inserted text.
pub(crate) struct SelEdit {
    pub edit: Edit,
    pub anchor: usize,
    pub head: usize,
}

impl SelEdit {
    /// Replaces `start..end` and leaves a cursor after the inserted text.
    pub fn replace(start: usize, end: usize, text: impl Into<String>) -> Self {
        let text = text.into();
        let caret = text.chars().count();
        Self { edit: Edit::new(start, end, text), anchor: caret, head: caret }
    }

    /// No edit; just moves the cursor `delta` chars right of `at`.
    pub fn skip(at: usize, delta: usize) -> Self {
        Self { edit: Edit::insert(at, ""), anchor: delta, head: delta }
    }
}

/// Applies one planned edit per selection. Returns false when nothing changed.
pub(crate) fn apply_plans(ctx: &mut Ctx, plans: Vec<SelEdit>) -> bool {
    let edits = plans.iter().map(|plan| plan.edit.clone()).collect();
    let Ok(transaction) = Transaction::new(edits) else {
        return false;
    };
    let placed = plans
        .iter()
        .map(|plan| {
            let start = transaction.map_offset(plan.edit.start, Bias::Left);
            Selection::new(start + plan.anchor, start + plan.head)
        })
        .collect();
    let after = SelectionSet::with_primary(placed, ctx.view.selections.primary_index());
    commit(ctx, &transaction, after)
}

/// Applies `transaction` and carries the current selections through it.
pub(crate) fn apply_mapped(ctx: &mut Ctx, transaction: &Transaction) -> bool {
    let new_len = (ctx.doc.rope().len_chars() as isize + length_delta(transaction)) as usize;
    let after = ctx.view.selections.map_through(transaction, new_len);
    commit(ctx, transaction, after)
}

/// Applies `transaction` and installs `after` as the new selections.
pub(crate) fn commit(ctx: &mut Ctx, transaction: &Transaction, after: SelectionSet) -> bool {
    let selections = EditSelections { before: ctx.view.selections.clone(), after: after.clone() };
    let changed = !transaction.is_empty();
    let known = ctx.doc.pending_changes().len();

    if ctx.doc.edit(transaction, selections).is_err() {
        return false;
    }

    ctx.view.selections = after.clamped(ctx.doc.rope().len_chars());
    ctx.view.folds.follow(&ctx.doc.pending_changes()[known..]);
    ctx.view.reveal_cursor(ctx.doc.rope());
    changed
}

fn length_delta(transaction: &Transaction) -> isize {
    transaction.edits().iter().map(|edit| edit.text.chars().count() as isize - (edit.end - edit.start) as isize).sum()
}
