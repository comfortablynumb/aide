//! Code vision: a dim "N usages" note after the line that declares a
//! function, counted through the language server. Clicking it lists the
//! usages.

use crate::hints::Hint;
use crate::ide::{Focus, Ide};
use aide_editor::{Document, EditorAction};
use aide_lsp::{LspEvent, LspPosition, Request, SymbolInfo};
use aide_text::RopeExt;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// How long a server must be quiet before the usages are counted again.
const RECOUNT_REST_MS: u64 = 1500;
/// Functions counted per file; more would flood the server.
const MAX_FUNCTIONS: usize = 60;

type RequestKey = (String, u64);

#[derive(Default)]
pub struct LensState {
    /// Notes per file: offset of the function name and its label.
    pub(crate) by_path: BTreeMap<String, Vec<Hint>>,
    outlines: BTreeSet<RequestKey>,
    /// Files to count again once their server has been quiet.
    later: crate::refresh::Later,
    /// Usage counts on their way: the file and the offset they are for.
    counts: BTreeMap<RequestKey, (String, usize)>,
    /// Counts an edit made pointless; their answers are still ours, to
    /// throw away (they are not the answer to Find Usages).
    cancelled: BTreeSet<RequestKey>,
}

pub(crate) fn usages_label(count: usize) -> String {
    match count {
        0 => "no usages".to_string(),
        1 => "1 usage".to_string(),
        count => format!("{count} usages"),
    }
}

/// Where the functions that get a usage count are named: every function
/// and method except those on the `started` lines.
fn counted_functions(symbols: &[SymbolInfo], started: &BTreeSet<usize>) -> Vec<LspPosition> {
    let counted = |symbol: &&SymbolInfo| matches!(symbol.kind, "function" | "method") && !started.contains(&symbol.location.range.start.line);
    symbols.iter().filter(counted).take(MAX_FUNCTIONS).map(|symbol| symbol.location.range.start).collect()
}

impl Ide {
    pub(crate) fn lenses_of(&self, document: &Document) -> &[Hint] {
        let lenses = document.path.as_ref().filter(|_| document.settings.code_vision).and_then(|path| self.lens.by_path.get(path));
        lenses.map(Vec::as_slice).unwrap_or_default()
    }

    /// Counts the usages of every function of a file again.
    pub(crate) fn request_lenses(&mut self, path: &str) {
        let Some(index) = self.editors.find_path(path) else {
            return;
        };

        if !self.editors.document(index).is_some_and(|document| document.settings.code_vision && !document.is_large()) {
            return;
        }

        let params = json!({ "textDocument": aide_lsp::text_document(path) });

        if let Some(key) = self.lsp_request(index, Request::Symbols, params, false) {
            self.lens.outlines.insert(key);
        }
    }

    /// Counts again once the server has analysed the file anew and has
    /// been quiet for a moment: while typing it reports after every key.
    pub(crate) fn recount_lenses(&mut self, path: &str) {
        let due = self.services.clock.now_ms() + RECOUNT_REST_MS;
        self.lens.later.defer(path, due);
    }

    /// Counts again in every open file of a language; its server has
    /// finished indexing, so the counts can now see the whole project.
    pub(crate) fn recount_open_files(&mut self, language: &str) {
        let of_language = |index: usize| self.editors.document(index).filter(|document| document.language.as_deref() == Some(language))?.path.clone();
        let paths: Vec<String> = self.editors.document_tabs().into_iter().filter_map(of_language).collect();

        for path in paths {
            self.recount_lenses(&path);
        }
    }

    /// Starts the counts whose server has been quiet long enough.
    pub(crate) fn lens_tick(&mut self) {
        let now = self.services.clock.now_ms();

        for path in self.lens.later.take_due(now) {
            self.request_lenses(&path);
        }
    }

    /// Milliseconds until [`Ide::lens_tick`] has something to do.
    pub(crate) fn lens_wait(&self) -> Option<u64> {
        self.lens.later.wait(self.services.clock.now_ms())
    }

    /// An edit moves the notes and cancels counts that are on their way.
    pub(crate) fn lenses_follow(&mut self, path: &str, changes: &[aide_text::Change]) {
        if let Some(lenses) = self.lens.by_path.get_mut(path) {
            crate::hints::shift_hints(lenses, changes);
        }

        let lens = &mut self.lens;
        let outdated: Vec<RequestKey> = lens.counts.iter().filter(|(_, (file, _))| file == path).map(|(key, _)| key.clone()).collect();

        for key in outdated {
            lens.counts.remove(&key);
            lens.cancelled.insert(key);
        }
    }

    pub(crate) fn clear_lenses(&mut self) {
        self.lens = LensState::default();
    }

    /// Takes the answer to a request this module sent; false if it is not one.
    pub(crate) fn lens_event(&mut self, key: &RequestKey, event: &LspEvent) -> bool {
        if self.lens.outlines.remove(key) {
            if let LspEvent::Symbols { pending, symbols } = event {
                self.count_usages(&pending.path, symbols);
            }

            return true;
        }

        if self.lens.cancelled.remove(key) {
            return true;
        }

        let Some((path, offset)) = self.lens.counts.remove(key) else {
            return false;
        };

        if let LspEvent::Locations { locations, .. } = event {
            let lenses = self.lens.by_path.entry(path).or_default();
            lenses.retain(|lens| lens.offset != offset);
            lenses.push(Hint { offset, label: usages_label(locations.len()) });
            lenses.sort_by_key(|lens| lens.offset);
            self.request_redraw();
        }

        true
    }

    fn count_usages(&mut self, path: &str, symbols: &[SymbolInfo]) {
        let Some(index) = self.editors.find_path(path) else {
            return;
        };
        let Some(document) = self.editors.document(index) else {
            return;
        };
        let rope = document.rope().clone();
        // `main` and tests are started by the runtime; "no usages" there
        // would read as dead code.
        let started: BTreeSet<usize> = self.entry_points_of(document).iter().map(|entry| entry.line).collect();
        self.lens.by_path.remove(path);

        for position in counted_functions(symbols, &started) {
            let params = json!({ "textDocument": aide_lsp::text_document(path), "position": position, "context": { "includeDeclaration": false } });

            if let Some(key) = self.lsp_request(index, Request::References, params, false) {
                self.lens.counts.insert(key, (path.to_string(), position.to_offset(&rope)));
            }
        }
    }

    /// A click on a note: lists the usages of its function.
    pub(crate) fn activate_lens(&mut self, offset: usize) {
        self.focus = Focus::Editor;
        self.edit(EditorAction::SetCursor { offset, extend: false });
        self.find_usages();
    }

    /// The notes of a file as (1-based line, label), for tools.
    pub fn usage_counts(&self, index: usize) -> Vec<(usize, String)> {
        let Some(document) = self.editors.document(index) else {
            return Vec::new();
        };
        let rope = document.rope();
        self.lenses_of(document).iter().map(|lens| (rope.offset_to_point(lens.offset.min(rope.len_chars())).line + 1, lens.label.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_lsp::{LspLocation, LspPosition, LspRange, Pending};
    use aide_workspace::MemoryFs;

    fn range(line: usize, character: usize) -> LspRange {
        LspRange { start: LspPosition { line, character }, end: LspPosition { line, character: character + 1 } }
    }

    fn pending(request: Request) -> Pending {
        Pending { id: 9, request, path: "/w/a.c".into(), version: 1 }
    }

    #[test]
    fn entry_points_and_other_symbols_are_not_counted() {
        let symbol = |kind: &'static str, line: usize| SymbolInfo {
            name: "x".into(),
            kind,
            detail: String::new(),
            depth: 0,
            location: LspLocation { path: "/w/main.rs".into(), range: range(line, 3) },
        };
        let symbols = [symbol("function", 0), symbol("struct", 2), symbol("function", 4), symbol("method", 6)];
        let lines: Vec<usize> = counted_functions(&symbols, &BTreeSet::from([4])).iter().map(|position| position.line).collect();
        assert_eq!(lines, [0, 6]);
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/main.rs", "fn helper() {}\n\nfn main() {}\n")));
        let index = ide.open_file("/w/main.rs").unwrap();
        let entries = ide.entry_points_of(ide.editors.document(index).unwrap());
        assert_eq!(entries.iter().map(|entry| entry.line).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn answers_to_counts_an_edit_cancelled_are_dropped_not_shown_as_usages() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "int f();\nint g();\n")));
        ide.open_file("/w/a.c").unwrap();
        let key = ("c".to_string(), 9);
        ide.lens.counts.insert(key.clone(), ("/w/a.c".into(), 13));
        ide.lenses_follow("/w/a.c", &[]);
        let locations = vec![LspLocation { path: "/w/b.c".into(), range: range(3, 0) }; 2];
        let answer = LspEvent::Locations { pending: pending(Request::References), locations };
        assert!(ide.lens_event(&key, &answer), "still an answer to this module");
        assert!(ide.usage_counts(0).is_empty());
        assert!(!ide.lens_event(&key, &answer), "taken once");
    }

    #[test]
    fn run_markers_are_found_for_the_lines_shown_only() {
        let text = format!("fn main() {{}}\n{}#[test]\nfn works() {{}}\n", "\n".repeat(200));
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/main.rs", &text)));
        ide.open_file("/w/main.rs").unwrap();
        ide.refresh_entries();
        assert_eq!(ide.entries.items.iter().map(|entry| entry.line).collect::<Vec<_>>(), [0]);
        ide.editors.tabs[0].view.scroll_line = 190;
        ide.refresh_entries();
        assert_eq!(ide.entries.items.iter().map(|entry| entry.line).collect::<Vec<_>>(), [202]);
        let all = ide.entry_points_of(ide.editors.active_document().unwrap());
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn recounts_wait_until_the_server_is_quiet() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "int f();\n")));
        ide.open_file("/w/a.c").unwrap();
        ide.recount_lenses("/w/a.c");
        ide.recount_open_files("c");
        ide.lens_tick();
        assert!(ide.lens_wait().is_some_and(|wait| wait > 0 && wait <= RECOUNT_REST_MS), "nothing is asked yet");
        ide.lens.later.defer("/w/a.c", 0);
        ide.lens_tick();
        assert_eq!(ide.lens_wait(), None);
    }

    #[test]
    fn labels_read_naturally() {
        assert_eq!([usages_label(0), usages_label(1), usages_label(7)], ["no usages", "1 usage", "7 usages"]);
    }

    #[test]
    fn counts_arrive_per_function_and_only_for_own_requests() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.c", "int f();\nint g();\n")));
        ide.open_file("/w/a.c").unwrap();
        let key = ("c".to_string(), 9);
        let locations = vec![LspLocation { path: "/w/b.c".into(), range: range(3, 0) }; 2];
        let answer = LspEvent::Locations { pending: pending(Request::References), locations };
        assert!(!ide.lens_event(&key, &answer), "not a request of this module");
        ide.lens.counts.insert(key.clone(), ("/w/a.c".into(), 13));
        assert!(ide.lens_event(&key, &answer));
        assert_eq!(ide.usage_counts(0), [(2, "2 usages".to_string())]);
        ide.lens.outlines.insert(key.clone());
        let symbol = SymbolInfo {
            name: "f".into(),
            kind: "function",
            detail: String::new(),
            depth: 0,
            location: LspLocation { path: "/w/a.c".into(), range: range(0, 4) },
        };
        assert!(ide.lens_event(&key, &LspEvent::Symbols { pending: pending(Request::Symbols), symbols: vec![symbol] }));
        assert!(ide.usage_counts(0).is_empty(), "a new outline starts the counts afresh");
    }
}
