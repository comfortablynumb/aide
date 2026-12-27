//! The other places of the symbol the caret is on, marked in the editor
//! once the caret rests. The language server finds them, so that names
//! that only look the same are left out.

use crate::ide::{Focus, Ide};
use aide_lsp::{LspPosition, LspRange, Request};
use aide_text::{is_word_char, RopeExt};
use std::collections::BTreeSet;
use std::ops::Range;

/// How long the caret must rest before the server is asked.
const REST_MS: u64 = 250;
/// Places kept; more would not help the reader.
const MAX_PLACES: usize = 2000;

/// The state of the text and the caret that places were asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Spot {
    path: String,
    version: u64,
    caret: usize,
}

#[derive(Debug, Default)]
pub struct Occurrences {
    spot: Option<Spot>,
    /// Char ranges in the file of `spot`, first to last.
    places: Vec<Range<usize>>,
    /// When to ask about `spot`.
    due: Option<u64>,
    /// The request on its way.
    asked: Option<(String, u64)>,
    /// Languages whose server cannot tell.
    unsupported: BTreeSet<String>,
}

impl Occurrences {
    /// Forgets the places when the text or the caret moved on. Within
    /// the same symbol they stay. True when something shown went away.
    fn follow(&mut self, now: Option<Spot>, due: u64) -> bool {
        if self.spot == now {
            return false;
        }

        let same_text = self.spot.as_ref().zip(now.as_ref()).is_some_and(|(before, now)| (&before.path, before.version) == (&now.path, now.version));
        let inside = now.as_ref().is_some_and(|spot| self.places.iter().any(|place| place.start <= spot.caret && spot.caret <= place.end));
        self.spot = now;

        if same_text && inside {
            return false;
        }

        self.asked = None;
        self.due = self.spot.is_some().then_some(due);
        !std::mem::take(&mut self.places).is_empty()
    }
}

impl Ide {
    /// Where the caret is, if it is on a name a server can be asked about.
    fn spot(&self) -> Option<Spot> {
        let (document, view) = self.editors.active_document().zip(self.editors.active_view())?;
        let (path, language) = (document.path.as_ref()?, document.language.as_deref()?);
        let caret = view.selections.primary().head;
        let single = self.focus == Focus::Editor && view.selections.len() == 1 && view.selections.primary().is_empty();
        let asks = single && !document.is_large() && self.lsp.is_ready(language) && !self.lsp.occurrences.unsupported.contains(self.lsp.host_of(language));
        let rope = document.rope();
        let on_name = || [Some(caret), caret.checked_sub(1)].into_iter().flatten().any(|at| rope.char_at(at).is_some_and(is_word_char));
        (asks && on_name()).then(|| Spot { path: path.clone(), version: document.buffer().version(), caret })
    }

    /// Follows the caret, and asks about the name it rests on.
    pub(crate) fn occurrences_tick(&mut self) {
        let (spot, now) = (self.spot(), self.services.clock.now_ms());

        if self.lsp.occurrences.follow(spot, now + REST_MS) {
            self.request_redraw();
        }

        if self.lsp.occurrences.due.is_some_and(|due| due <= now) {
            self.lsp.occurrences.due = None;
            self.ask_occurrences();
        }
    }

    fn ask_occurrences(&mut self) {
        let Some((spot, index)) = self.lsp.occurrences.spot.clone().zip(self.editors.active) else {
            return;
        };
        let Some(position) = self.editors.document(index).map(|document| LspPosition::from_offset(document.rope(), spot.caret)) else {
            return;
        };
        self.lsp.occurrences.asked = self.lsp_request(index, Request::Highlights, aide_lsp::text_document_position(&spot.path, position), false);
    }

    /// Milliseconds until [`Ide::occurrences_tick`] has something to do.
    pub(crate) fn occurrences_wait(&self) -> Option<u64> {
        self.lsp.occurrences.due.map(|due| due.saturating_sub(self.services.clock.now_ms()))
    }

    /// Takes the answer, unless the caret or the text moved on.
    pub(crate) fn store_occurrences(&mut self, language: &str, id: u64, ranges: &[LspRange]) {
        let awaited = self.lsp.occurrences.asked.as_ref().is_some_and(|(asked, wanted)| asked == language && *wanted == id);
        let current = self.lsp.occurrences.spot.is_some() && self.spot() == self.lsp.occurrences.spot;
        let Some(document) = self.editors.active_document().filter(|_| awaited && current) else {
            return;
        };
        let rope = document.rope();
        let mut places: Vec<Range<usize>> = ranges.iter().take(MAX_PLACES).map(|range| range.start.to_offset(rope)..range.end.to_offset(rope)).collect();
        places.sort_by_key(|place| place.start);
        self.lsp.occurrences.asked = None;
        self.lsp.occurrences.places = places;
        self.request_redraw();
    }

    pub(crate) fn occurrences_failed(&mut self, language: &str, unsupported: bool) {
        self.lsp.occurrences.asked = None;

        if unsupported {
            self.lsp.occurrences.unsupported.insert(language.to_string());
        }
    }

    /// The marked places of the file `path` that reach into `within`.
    pub(crate) fn occurrences_in(&self, path: Option<&str>, within: Range<usize>) -> &[Range<usize>] {
        let found = &self.lsp.occurrences;

        if path.is_none() || found.spot.as_ref().map(|spot| spot.path.as_str()) != path {
            return &[];
        }

        let first = found.places.partition_point(|place| place.end <= within.start);
        let last = found.places.partition_point(|place| place.start < within.end);
        &found.places[first..last.max(first)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_workspace::MemoryFs;

    fn spot(version: u64, caret: usize) -> Option<Spot> {
        Some(Spot { path: "/w/a.rs".into(), version, caret })
    }

    #[test]
    fn places_stay_within_a_symbol_and_go_with_an_edit() {
        let mut found = Occurrences::default();
        assert!(!found.follow(spot(1, 4), 250));
        assert_eq!(found.due, Some(250));
        (found.due, found.places) = (None, vec![4..7, 20..23]);
        assert!(!found.follow(spot(1, 22), 900), "on another place of the same symbol");
        assert_eq!((found.due, found.places.len()), (None, 2));
        assert!(found.follow(spot(2, 22), 900), "the text changed");
        assert_eq!((found.due, found.places.len()), (Some(900), 0));
        assert!(!found.follow(None, 950));
        assert_eq!(found.due, None);
    }

    #[test]
    fn nothing_is_asked_without_a_server() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", "let a = 1;\n")));
        ide.open_file("/w/a.rs").unwrap();
        ide.occurrences_tick();
        assert_eq!((ide.spot(), ide.occurrences_wait()), (None, None));
    }

    #[test]
    fn only_the_places_in_view_of_the_same_file_are_given() {
        let mut ide = Ide::new(test_services(MemoryFs::new()));
        (ide.lsp.occurrences.spot, ide.lsp.occurrences.places) = (spot(1, 4), vec![4..7, 20..23, 40..43]);
        assert_eq!(ide.occurrences_in(Some("/w/a.rs"), 10..41), [20..23, 40..43]);
        assert!(ide.occurrences_in(Some("/w/b.rs"), 0..99).is_empty() && ide.occurrences_in(None, 0..99).is_empty());
    }
}
