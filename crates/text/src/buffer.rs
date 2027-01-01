use crate::change::Change;
use crate::clock::{Clock, SystemClock};
use crate::edit::Transaction;
use crate::error::TextError;
use crate::history::{History, HistoryEntry, HistoryState, StepId};
use crate::line_ending::LineEnding;
use crate::selection::SelectionSet;
use ropey::Rope;
use std::sync::Arc;

/// Immutable view of a buffer at one version. Cloning is O(1), so worker
/// threads (parsing, search, agents) read it without locking the UI thread.
#[derive(Debug, Clone)]
pub struct BufferSnapshot {
    pub rope: Rope,
    pub version: u64,
}

/// Selections to restore around an edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditSelections {
    pub before: SelectionSet,
    pub after: SelectionSet,
}

/// What an undo or redo did to the buffer.
#[derive(Debug, Clone)]
pub struct Reverted {
    pub changes: Vec<Change>,
    pub selections: SelectionSet,
}

/// Editable text with versioning, undo history and a saved-state marker.
pub struct Buffer {
    rope: Rope,
    version: u64,
    /// Names the text the file holds.
    saved: Option<StepId>,
    line_ending: LineEnding,
    history: History,
    clock: Arc<dyn Clock>,
}

impl Buffer {
    /// Creates a buffer from file content, normalizing line endings.
    pub fn from_text(text: &str) -> Self {
        Self::with_clock(text, Arc::new(SystemClock))
    }

    pub fn with_clock(text: &str, clock: Arc<dyn Clock>) -> Self {
        let line_ending = LineEnding::detect(text);
        let rope = Rope::from_str(&LineEnding::normalize(text));

        let history = History::default();
        Self { rope, version: 0, saved: Some(history.text_id()), line_ending, history, clock }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn snapshot(&self) -> BufferSnapshot {
        BufferSnapshot { rope: self.rope.clone(), version: self.version }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    pub fn set_line_ending(&mut self, line_ending: LineEnding) {
        self.line_ending = line_ending;
    }

    /// True when the content differs from what was last saved. Undoing
    /// everything since then makes it false again.
    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.history.text_id())
    }

    pub fn mark_saved(&mut self) {
        self.saved = Some(self.history.text_id());
        self.history.break_group();
    }

    /// The text is no longer what the file holds, whatever was typed.
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    /// Content as it should be written to disk, with original line endings.
    pub fn text_for_save(&self) -> String {
        let text = self.rope.to_string();

        match self.line_ending {
            LineEnding::Lf => text,
            LineEnding::CrLf => text.replace('\n', "\r\n"),
        }
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Applies `transaction` and records it for undo.
    pub fn apply(&mut self, transaction: &Transaction, selections: EditSelections) -> Result<Vec<Change>, TextError> {
        if transaction.is_empty() {
            return Ok(Vec::new());
        }

        let applied = transaction.apply(&mut self.rope)?;
        self.version += 1;
        self.history.record(HistoryEntry {
            forward: transaction.clone(),
            inverse: applied.inverse,
            before: selections.before,
            after: selections.after,
            time_ms: self.clock.now_ms(),
            id: 0,
        });
        Ok(applied.changes)
    }

    /// Reverts the newest undo group; `None` when there is nothing to undo.
    pub fn undo(&mut self) -> Option<Reverted> {
        let group = self.history.pop_undo()?;
        let mut changes = Vec::new();

        for entry in group.iter().rev() {
            changes.extend(self.replay(&entry.inverse));
        }

        let selections = group.first()?.before.clamped(self.len());
        Some(Reverted { changes, selections })
    }

    /// Replays the newest redo group; `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Option<Reverted> {
        let group = self.history.pop_redo()?;
        let mut changes = Vec::new();

        for entry in &group {
            changes.extend(self.replay(&entry.forward));
        }

        let selections = group.last()?.after.clamped(self.len());
        Some(Reverted { changes, selections })
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// The step that [`Buffer::undo`] takes back next.
    pub fn undo_step(&self) -> Option<StepId> {
        self.history.undo_step()
    }

    /// The step that [`Buffer::redo`] makes again next.
    pub fn redo_step(&self) -> Option<StepId> {
        self.history.redo_step()
    }

    /// Ends the current undo group (cursor moved, focus lost, saved).
    pub fn break_undo_group(&mut self) {
        self.history.break_group();
    }

    pub fn history_state(&self) -> &HistoryState {
        self.history.state()
    }

    /// Restores a persisted history. Only valid for unchanged file content.
    pub fn restore_history(&mut self, state: HistoryState) {
        let is_saved = !self.is_dirty();
        self.history = History::from_state(state);
        self.saved = is_saved.then(|| self.history.text_id());
    }

    fn replay(&mut self, transaction: &Transaction) -> Vec<Change> {
        match transaction.apply(&mut self.rope) {
            Ok(applied) => {
                self.version += 1;
                applied.changes
            }
            Err(_) => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Edit;
    use crate::selection::Selection;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[derive(Default)]
    struct FakeClock(AtomicU64);

    impl Clock for FakeClock {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    fn cursors(before: usize, after: usize) -> EditSelections {
        EditSelections { before: SelectionSet::single(Selection::cursor(before)), after: SelectionSet::single(Selection::cursor(after)) }
    }

    fn type_text(buffer: &mut Buffer, at: usize, text: &str) {
        let tx = Transaction::single(Edit::insert(at, text));
        buffer.apply(&tx, cursors(at, at + text.chars().count())).unwrap();
    }

    #[test]
    fn typing_groups_into_one_undo_step() {
        let clock = Arc::new(FakeClock::default());
        let mut buffer = Buffer::with_clock("", clock.clone());
        type_text(&mut buffer, 0, "a");
        clock.0.store(100, Ordering::SeqCst);
        type_text(&mut buffer, 1, "b");
        clock.0.store(5_000, Ordering::SeqCst);
        type_text(&mut buffer, 2, "c");
        assert_eq!(buffer.text(), "abc");

        let reverted = buffer.undo().unwrap();
        assert_eq!(buffer.text(), "ab");
        assert_eq!(reverted.selections.primary(), Selection::cursor(2));
        buffer.undo().unwrap();
        assert_eq!(buffer.text(), "");
        assert!(buffer.undo().is_none());

        let redone = buffer.redo().unwrap();
        assert_eq!(buffer.text(), "ab");
        assert_eq!(redone.selections.primary(), Selection::cursor(2));
    }

    #[test]
    fn tracks_dirty_state_across_save_and_undo() {
        let mut buffer = Buffer::from_text("x");
        assert!(!buffer.is_dirty());
        type_text(&mut buffer, 1, "y");
        assert!(buffer.is_dirty());
        buffer.mark_saved();
        assert!(!buffer.is_dirty());
        buffer.undo().unwrap();
        assert!(buffer.is_dirty());
        buffer.redo().unwrap();
        assert!(!buffer.is_dirty(), "the saved text again");
        type_text(&mut buffer, 2, "z");
        buffer.undo().unwrap();
        assert!(!buffer.is_dirty(), "typing after saving is a step of its own");
        buffer.undo().unwrap();
        type_text(&mut buffer, 1, "y");
        assert!(buffer.is_dirty(), "another step, even if it types the same");
        buffer.mark_saved();
        buffer.restore_history(HistoryState::default());
        assert!(!buffer.is_dirty() && !buffer.can_undo());
        buffer.mark_unsaved();
        buffer.restore_history(HistoryState::default());
        assert!(buffer.is_dirty());
    }

    #[test]
    fn preserves_crlf_on_save() {
        let mut buffer = Buffer::from_text("a\r\nb\r\n");
        assert_eq!(buffer.text(), "a\nb\n");
        type_text(&mut buffer, 1, "!");
        assert_eq!(buffer.text_for_save(), "a!\r\nb\r\n");
    }

    #[test]
    fn snapshot_is_isolated_from_later_edits() {
        let mut buffer = Buffer::from_text("abc");
        let snapshot = buffer.snapshot();
        type_text(&mut buffer, 0, "z");
        assert_eq!(snapshot.rope.to_string(), "abc");
        assert_eq!(buffer.version(), snapshot.version + 1);
    }

    #[test]
    fn failed_edit_leaves_buffer_untouched() {
        let mut buffer = Buffer::from_text("abc");
        let tx = Transaction::single(Edit::delete(1, 50));
        assert!(buffer.apply(&tx, cursors(0, 0)).is_err());
        assert_eq!(buffer.version(), 0);
        assert!(!buffer.can_undo());
    }
}
