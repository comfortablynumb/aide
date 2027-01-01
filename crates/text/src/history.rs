use crate::edit::Transaction;
use crate::selection::SelectionSet;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

/// Edits closer together than this join one undo group.
pub const GROUP_INTERVAL_MS: u64 = 500;
const MAX_GROUPS: usize = 10_000;

/// One applied transaction with what is needed to undo and redo it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub forward: Transaction,
    pub inverse: Transaction,
    pub before: SelectionSet,
    pub after: SelectionSet,
    pub time_ms: u64,
    /// Given by [`History::record`].
    #[serde(skip)]
    pub id: u64,
}

/// Serializable form of the history, persisted per file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HistoryState {
    pub undo: Vec<Vec<HistoryEntry>>,
    pub redo: Vec<Vec<HistoryEntry>>,
}

/// Tells one step of the history from all others, also after it was
/// undone. The newest step that is not undone names the text as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepId(u64);

impl StepId {
    fn of(group: Option<&Vec<HistoryEntry>>) -> Option<Self> {
        Some(Self(group?.last()?.id))
    }

    /// One that no step has.
    fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Operation log grouped by time and cursor movement (no snapshots).
#[derive(Debug, Clone)]
pub struct History {
    state: HistoryState,
    group_open: bool,
    /// Names the text when everything is undone.
    oldest: StepId,
}

impl Default for History {
    fn default() -> Self {
        Self::from_state(HistoryState::default())
    }
}

impl History {
    pub fn from_state(mut state: HistoryState) -> Self {
        state.undo.iter_mut().chain(&mut state.redo).flatten().for_each(|entry| entry.id = StepId::fresh().0);
        Self { state, group_open: false, oldest: StepId::fresh() }
    }

    pub fn state(&self) -> &HistoryState {
        &self.state
    }

    pub fn can_undo(&self) -> bool {
        !self.state.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.state.redo.is_empty()
    }

    /// The step that is undone next.
    pub fn undo_step(&self) -> Option<StepId> {
        StepId::of(self.state.undo.last())
    }

    /// The step that is made again next.
    pub fn redo_step(&self) -> Option<StepId> {
        StepId::of(self.state.redo.last())
    }

    /// Names the text as it is now: the same for the same text only.
    pub fn text_id(&self) -> StepId {
        self.undo_step().unwrap_or(self.oldest)
    }

    /// Records an applied entry, joining the open group when it is recent.
    pub fn record(&mut self, mut entry: HistoryEntry) {
        entry.id = StepId::fresh().0;
        self.state.redo.clear();

        if self.joins_open_group(entry.time_ms) {
            if let Some(group) = self.state.undo.last_mut() {
                group.push(entry);
                return;
            }
        }

        self.state.undo.push(vec![entry]);
        self.group_open = true;
        self.trim();
    }

    /// Ends the current group; called when the cursor moves or focus changes.
    pub fn break_group(&mut self) {
        self.group_open = false;
    }

    /// Pops the newest undo group. Entries must be reverted last to first.
    pub fn pop_undo(&mut self) -> Option<Vec<HistoryEntry>> {
        let group = self.state.undo.pop()?;
        self.state.redo.push(group.clone());
        self.group_open = false;
        Some(group)
    }

    /// Pops the newest redo group. Entries must be replayed first to last.
    pub fn pop_redo(&mut self) -> Option<Vec<HistoryEntry>> {
        let group = self.state.redo.pop()?;
        self.state.undo.push(group.clone());
        self.group_open = false;
        Some(group)
    }

    fn joins_open_group(&self, time_ms: u64) -> bool {
        if !self.group_open {
            return false;
        }

        let last_time = self.state.undo.last().and_then(|group| group.last()).map(|entry| entry.time_ms);

        match last_time {
            Some(last) => time_ms.saturating_sub(last) <= GROUP_INTERVAL_MS,
            None => false,
        }
    }

    fn trim(&mut self) {
        if self.state.undo.len() > MAX_GROUPS {
            let excess = self.state.undo.len() - MAX_GROUPS;
            self.oldest = StepId::of(self.state.undo.get(excess - 1)).unwrap_or(self.oldest);
            self.state.undo.drain(..excess);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(time_ms: u64) -> HistoryEntry {
        HistoryEntry {
            forward: Transaction::default(),
            inverse: Transaction::default(),
            before: SelectionSet::default(),
            after: SelectionSet::default(),
            time_ms,
            id: 0,
        }
    }

    #[test]
    fn groups_by_time() {
        let mut history = History::default();
        history.record(entry(0));
        history.record(entry(300));
        history.record(entry(2_000));
        assert_eq!(history.state().undo.len(), 2);
        assert_eq!(history.state().undo[0].len(), 2);
    }

    #[test]
    fn cursor_movement_breaks_group() {
        let mut history = History::default();
        history.record(entry(0));
        history.break_group();
        history.record(entry(10));
        assert_eq!(history.state().undo.len(), 2);
    }

    #[test]
    fn undo_then_edit_clears_redo() {
        let mut history = History::default();
        history.record(entry(0));
        assert!(history.pop_undo().is_some());
        assert!(history.can_redo());
        history.record(entry(5_000));
        assert!(!history.can_redo());
    }

    #[test]
    fn a_step_keeps_its_name_when_it_is_undone() {
        let mut history = History::default();
        assert_eq!((history.undo_step(), history.redo_step()), (None, None));
        history.record(entry(0));
        let first = history.undo_step().unwrap();
        history.record(entry(5_000));
        assert_ne!(history.undo_step(), Some(first));
        history.pop_undo();
        assert_eq!(history.undo_step(), Some(first), "the one after it was undone");
        history.pop_undo();
        assert_eq!((history.undo_step(), history.redo_step()), (None, Some(first)), "the same step, now to be made again");
        history.record(entry(9_000));
        assert_ne!(history.undo_step(), Some(first), "another step in its place");
    }

    #[test]
    fn state_survives_serialization() {
        let mut history = History::default();
        history.record(entry(1));
        let json = serde_json::to_string(history.state()).unwrap();
        let restored = History::from_state(serde_json::from_str(&json).unwrap());
        assert!(restored.can_undo());
        assert_ne!(restored.text_id(), History::from_state(restored.state().clone()).text_id());
    }

    #[test]
    fn a_text_is_not_the_first_one_when_old_steps_are_gone() {
        let mut history = History::default();
        let first = history.text_id();
        history.record(entry(0));
        history.pop_undo();
        assert_eq!(history.text_id(), first);

        for index in 0..=MAX_GROUPS as u64 {
            history.record(entry(index * 1_000));
        }

        while history.pop_undo().is_some() {}
        assert!(history.text_id() != first && history.text_id() == history.text_id());
    }
}
