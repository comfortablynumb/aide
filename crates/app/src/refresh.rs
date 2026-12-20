//! Bookkeeping for per-file requests that are repeated after every edit
//! (inlay hints, semantic tokens): one request per file at a time, asked
//! again when the file changed meanwhile, never asked of a server that
//! cannot answer.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub struct Refresh {
    /// Files with a request on its way.
    pending: BTreeSet<String>,
    /// Files edited while a request was on its way.
    stale: BTreeSet<String>,
    /// Languages whose server does not have the feature.
    unsupported: BTreeSet<String>,
}

impl Refresh {
    /// Whether to send a request for `path` now. While one is on its way
    /// the file is only marked to be asked about again.
    pub fn may_ask(&mut self, path: &str, language: &str) -> bool {
        if self.unsupported.contains(language) {
            return false;
        }

        if self.pending.contains(path) {
            self.stale.insert(path.to_string());
            return false;
        }

        true
    }

    pub fn sent(&mut self, path: &str) {
        self.pending.insert(path.to_string());
    }

    /// Records an answer; true when it is outdated and must be asked again.
    pub fn answered(&mut self, path: &str) -> bool {
        self.pending.remove(path);
        self.stale.remove(path)
    }

    /// Records a failure. A busy server is asked again at the next
    /// change; one without the feature is never asked again.
    pub fn failed(&mut self, path: &str, language: &str, unsupported: bool) {
        self.pending.remove(path);
        self.stale.remove(path);

        if unsupported {
            self.unsupported.insert(language.to_string());
        }
    }
}

/// Files to ask the server about once typing has rested: asking after
/// every keystroke makes the server and the editor redo the whole file
/// each time.
#[derive(Debug, Default)]
pub struct Later {
    /// Per file, when to ask (milliseconds of the clock).
    due: BTreeMap<String, u64>,
}

impl Later {
    /// Asks about `path` at `at`; a later call moves the time.
    pub fn defer(&mut self, path: &str, at: u64) {
        self.due.insert(path.to_string(), at);
    }

    /// The files whose time has come; they are forgotten.
    pub fn take_due(&mut self, now: u64) -> Vec<String> {
        let due: Vec<String> = self.due.iter().filter(|(_, at)| **at <= now).map(|(path, _)| path.clone()).collect();
        self.due.retain(|_, at| *at > now);
        due
    }

    /// Milliseconds until the next file is due.
    pub fn wait(&self, now: u64) -> Option<u64> {
        self.due.values().map(|at| at.saturating_sub(now)).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_files_come_due_once_and_typing_moves_the_time() {
        let mut later = Later::default();
        later.defer("/a", 100);
        later.defer("/b", 300);
        later.defer("/a", 200);
        assert_eq!((later.wait(150), later.take_due(150).len()), (Some(50), 0));
        assert_eq!(later.take_due(200), ["/a"]);
        assert_eq!((later.take_due(250).len(), later.wait(250)), (0, Some(50)));
        assert_eq!(later.take_due(300), ["/b"]);
        assert_eq!(later.wait(300), None);
    }

    #[test]
    fn asks_once_at_a_time_and_again_after_changes() {
        let mut refresh = Refresh::default();
        assert!(refresh.may_ask("/a", "c"));
        refresh.sent("/a");
        assert!(!refresh.may_ask("/a", "c"));
        assert!(refresh.answered("/a"), "edited while waiting");
        refresh.sent("/a");
        assert!(!refresh.answered("/a"));
        refresh.sent("/a");
        refresh.failed("/a", "c", false);
        assert!(refresh.may_ask("/a", "c"), "a busy server is asked again");
        refresh.failed("/a", "c", true);
        assert!(!refresh.may_ask("/b", "c") && refresh.may_ask("/b", "go"));
    }
}
