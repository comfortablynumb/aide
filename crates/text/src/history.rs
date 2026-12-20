use crate::edit::Transaction;
use crate::selection::SelectionSet;
use serde::{Deserialize, Serialize};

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
}

/// Serializable form of the history, persisted per file.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HistoryState {
    pub undo: Vec<Vec<HistoryEntry>>,
    pub redo: Vec<Vec<HistoryEntry>>,
}

/// Operation log grouped by time and cursor movement (no snapshots).
#[derive(Debug, Clone, Default)]
pub struct History {
    state: HistoryState,
    group_open: bool,
}

impl History {
    pub fn from_state(state: HistoryState) -> Self {
        Self { state, group_open: false }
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

    /// Records an applied entry, joining the open group when it is recent.
    pub fn record(&mut self, entry: HistoryEntry) {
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
    fn state_survives_serialization() {
        let mut history = History::default();
        history.record(entry(1));
        let json = serde_json::to_string(history.state()).unwrap();
        let restored = History::from_state(serde_json::from_str(&json).unwrap());
        assert!(restored.can_undo());
    }
}
