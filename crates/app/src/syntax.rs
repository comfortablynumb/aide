//! Keeps the syntax trees of large documents up to date without holding
//! up typing: a document that needs parsing gets a job on a background
//! thread once the keyboard has rested for a moment (at once for a file
//! just opened), and the tree is installed when the job reports back.

use crate::ide::Ide;
use crate::tabs::{DocId, Editors};
use aide_editor::{ParseJob, ParsedTree};
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, Sender};

/// How long the text must stay unchanged before it is parsed again.
pub(crate) const PARSE_DELAY_MS: u64 = 120;

/// How long a document may stay out of sight before its syntax tree is
/// given up; the tree is built again when its tab is shown.
pub(crate) const SLEEP_AFTER_MS: u64 = 60_000;

/// Documents waiting for a parse, and the results on their way back.
pub struct SyntaxJobs {
    /// Per document: the buffer version seen last and since when.
    waiting: BTreeMap<DocId, (u64, u64)>,
    /// Per document: when it was last shown in a pane or read by a tool.
    shown: BTreeMap<DocId, u64>,
    /// Document, its tree and the microseconds the parse took.
    inbox: Receiver<(DocId, ParsedTree, u64)>,
    outbox: Sender<(DocId, ParsedTree, u64)>,
}

impl Default for SyntaxJobs {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { waiting: BTreeMap::new(), shown: BTreeMap::new(), inbox, outbox }
    }
}

impl Editors {
    /// The documents on screen: the active tab's and the other pane's.
    fn shown_documents(&self) -> Vec<DocId> {
        let tabs = self.active.into_iter().chain(self.split.map(|split| split.other));
        tabs.filter_map(|index| self.tabs.get(index)).map(|tab| tab.doc).collect()
    }

    /// Wakes the trees of the documents on screen and gives up the ones
    /// of documents out of sight for [`SLEEP_AFTER_MS`].
    fn rest_hidden_trees(&mut self, now: u64) {
        let on_screen = self.shown_documents();
        let shown = &mut self.syntax.shown;
        shown.retain(|id, _| self.documents.contains_key(id));

        for (id, document) in self.documents.iter_mut() {
            let last = shown.entry(*id).or_insert(now);

            if on_screen.contains(id) {
                *last = now;
                document.wake_syntax();
            } else if now.saturating_sub(*last) >= SLEEP_AFTER_MS {
                document.sleep_syntax();
            }
        }
    }

    /// Installs the trees that arrived; returns how long each parse took.
    fn install_parsed(&mut self) -> Vec<u64> {
        let mut spent = Vec::new();

        while let Ok((id, parsed, micros)) = self.syntax.inbox.try_recv() {
            if self.document_by_id_mut(id).is_some_and(|document| document.install(parsed)) {
                spent.push(micros);
            }
        }

        spent
    }

    /// The jobs of the documents whose text has rested long enough.
    fn due_jobs(&mut self, now: u64) -> Vec<(DocId, ParseJob)> {
        let mut jobs = Vec::new();
        let waiting = &mut self.syntax.waiting;
        waiting.retain(|id, _| self.documents.get(id).is_some_and(|document| document.needs_parse()));

        for (id, document) in self.documents.iter_mut().filter(|(_, document)| document.needs_parse()) {
            let version = document.buffer().version();
            let seen = waiting.entry(*id).or_insert((version, now));

            if seen.0 != version {
                *seen = (version, now);
            }

            if document.is_unparsed() || now.saturating_sub(seen.1) >= PARSE_DELAY_MS {
                jobs.extend(document.parse_job().map(|job| (*id, job)));
                waiting.remove(id);
            }
        }

        jobs
    }

    /// Makes the waiting documents `ms` older, as time passing would.
    #[cfg(test)]
    fn age_waiting(&mut self, ms: u64) {
        self.syntax.waiting.values_mut().for_each(|(_, since)| *since = since.saturating_sub(ms));
    }

    /// Milliseconds until the next document is due, if one is waiting.
    fn parse_wait(&self, now: u64) -> Option<u64> {
        self.syntax.waiting.values().map(|(_, since)| (since + PARSE_DELAY_MS).saturating_sub(now)).min()
    }
}

impl Ide {
    /// Takes finished trees and starts the parses that are due.
    pub(crate) fn syntax_tick(&mut self) {
        for micros in self.editors.install_parsed() {
            self.os.dev.record("parse.background", micros);
            self.request_redraw();
        }

        let now = self.services.clock.now_ms();
        self.editors.rest_hidden_trees(now);

        for (id, job) in self.editors.due_jobs(now) {
            let (outbox, waker, clock) = (self.editors.syntax.outbox.clone(), self.waker.clone(), self.services.clock.clone());
            self.services.background.spawn(Box::new(move || {
                let started = clock.now_us();
                let parsed = job.run();
                let _ = outbox.send((id, parsed, clock.now_us().saturating_sub(started)));
                waker();
            }));
        }
    }

    /// When [`Ide::syntax_tick`] has to run again for a waiting document.
    pub(crate) fn syntax_wait(&self) -> Option<u64> {
        self.editors.parse_wait(self.services.clock.now_ms())
    }

    /// Parses every document that is behind its text, on this thread:
    /// tools get an exact tree whatever was typed just before.
    pub fn settle_syntax(&mut self) {
        let now = self.services.clock.now_ms();
        self.editors.syntax.shown.values_mut().for_each(|shown| *shown = now);

        for document in self.editors.documents_mut() {
            document.parse_now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_editor::{EditorAction, BACKGROUND_PARSE_BYTES};
    use aide_workspace::MemoryFs;

    fn ide_with_large_file() -> Ide {
        let text = "fn value() -> u8 { 1 }\n".repeat(BACKGROUND_PARSE_BYTES / 23 + 10);
        let fs = MemoryFs::new().with_file("/p/big.rs", &text);
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/p").unwrap();
        ide.open_file("/p/big.rs").unwrap();
        ide
    }

    fn parsed(ide: &Ide) -> bool {
        ide.editors.active_document().is_some_and(|document| document.tree().is_some() && !document.needs_parse())
    }

    #[test]
    fn a_large_file_opens_unparsed_and_is_parsed_by_the_next_ticks() {
        let mut ide = ide_with_large_file();
        assert!(ide.editors.active_document().unwrap().is_unparsed());
        ide.tick();
        ide.tick();
        assert!(parsed(&ide));
    }

    #[test]
    fn typing_waits_for_the_keyboard_to_rest_before_parsing() {
        let mut ide = ide_with_large_file();
        ide.tick();
        ide.tick();
        ide.edit(EditorAction::Paste("// typed\n".into()));
        ide.tick();
        assert!(!parsed(&ide));
        assert!(ide.syntax_wait().is_some_and(|wait| wait <= PARSE_DELAY_MS));
        ide.editors.age_waiting(PARSE_DELAY_MS);
        ide.tick();
        ide.tick();
        assert!(parsed(&ide) && ide.syntax_wait().is_none());
    }

    #[test]
    fn hidden_tabs_give_up_their_trees_and_get_them_back_when_shown() {
        let fs = MemoryFs::new().with_file("/p/a.rs", "fn a() {}\n").with_file("/p/b.rs", "fn b() {}\n");
        let mut ide = Ide::new(test_services(fs));
        ide.open_folder("/p").unwrap();
        ide.open_file("/p/a.rs").unwrap();
        ide.open_file("/p/b.rs").unwrap();
        let has_tree = |ide: &Ide, tab: usize| ide.editors.document(tab).unwrap().tree().is_some();
        ide.editors.rest_hidden_trees(1_000);
        assert!(has_tree(&ide, 0) && has_tree(&ide, 1));
        ide.editors.rest_hidden_trees(1_000 + SLEEP_AFTER_MS);
        assert!(!has_tree(&ide, 0) && has_tree(&ide, 1), "only the tab out of sight sleeps");
        ide.editors.activate(0);
        ide.editors.rest_hidden_trees(1_000 + SLEEP_AFTER_MS);
        assert!(has_tree(&ide, 0) && has_tree(&ide, 1), "shown again, and the other was seen a moment ago");
        ide.editors.rest_hidden_trees(1_000 + 2 * SLEEP_AFTER_MS);
        assert!(!has_tree(&ide, 1));
        ide.settle_syntax();
        assert!(has_tree(&ide, 1), "tools read exact syntax of every open file");
    }

    #[test]
    fn tools_settle_the_tree_first() {
        let mut ide = ide_with_large_file();
        ide.settle_syntax();
        assert!(parsed(&ide));
    }
}
