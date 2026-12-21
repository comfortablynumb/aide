//! Parsing large documents off the UI thread. Re-parsing a file of some
//! megabytes takes tens of milliseconds even incrementally, and its first
//! parse far longer, so above [`BACKGROUND_PARSE_BYTES`] an edit only
//! shifts the positions of the old tree (highlighting stays in place) and
//! the document asks for a [`ParseJob`], which any thread can run.

use crate::document::Document;
use aide_syntax::{apply_changes, parse_rope, Grammar, Tree};
use aide_text::{Change, Rope};
use std::sync::Arc;

/// Documents larger than this (in bytes) are parsed in the background.
pub const BACKGROUND_PARSE_BYTES: usize = 128 * 1024;

/// Where a document is with its background parse.
#[derive(Default)]
pub(crate) struct Reparse {
    /// The tree is older than the text.
    stale: bool,
    /// A job was handed out and its result is awaited.
    running: bool,
    /// Identifies the awaited job; results of older ones are dropped.
    job: u64,
    /// Changes made while the job runs; its tree has not seen them.
    unparsed: Vec<Change>,
    /// The tree was given up to save memory ([`Document::sleep_syntax`])
    /// and is not built again until the document is woken.
    asleep: bool,
}

/// A snapshot to parse; [`ParseJob::run`] does the work.
pub struct ParseJob {
    grammar: Arc<Grammar>,
    rope: Rope,
    old_tree: Option<Tree>,
    job: u64,
}

/// The result of a [`ParseJob`], for [`Document::install`].
pub struct ParsedTree {
    tree: Option<Tree>,
    job: u64,
}

impl ParseJob {
    pub fn run(self) -> ParsedTree {
        ParsedTree { tree: parse_rope(&self.grammar, &self.rope, self.old_tree.as_ref()), job: self.job }
    }
}

impl Document {
    fn parses_in_background(&self) -> bool {
        self.grammar.is_some() && self.buffer.rope().len_bytes() > BACKGROUND_PARSE_BYTES
    }

    /// A new document: small ones are parsed at once.
    pub(crate) fn first_parse(&mut self) {
        match self.parses_in_background() {
            true => self.reparse.stale = true,
            false => self.parse_now_with(&[]),
        }
    }

    /// Brings the tree up to date after `changes`, or leaves that to a job.
    pub(crate) fn reparse_after(&mut self, changes: &[Change]) {
        if !self.parses_in_background() {
            return self.parse_now_with(changes);
        }

        if let Some(tree) = &mut self.tree {
            apply_changes(tree, changes);
        }

        self.reparse.stale = true;

        if self.reparse.running {
            self.reparse.unparsed.extend_from_slice(changes);
        }
    }

    fn parse_now_with(&mut self, changes: &[Change]) {
        let Some(grammar) = &self.grammar else {
            return;
        };

        if let Some(tree) = &mut self.tree {
            apply_changes(tree, changes);
        }

        self.tree = parse_rope(grammar, self.buffer.rope(), self.tree.as_ref());
        // A job still running would bring an older tree: forget it.
        self.reparse = Reparse { job: self.reparse.job + 1, ..Reparse::default() };
        self.syntax_version += 1;
    }

    /// True when the tree is behind the text and no job is on its way.
    pub fn needs_parse(&self) -> bool {
        self.reparse.stale && !self.reparse.running && !self.reparse.asleep
    }

    /// True until the document was parsed for the first time.
    pub fn is_unparsed(&self) -> bool {
        self.reparse.stale && self.tree.is_none()
    }

    /// The work that brings the tree up to date, to run on any thread.
    pub fn parse_job(&mut self) -> Option<ParseJob> {
        let grammar = self.grammar.clone().filter(|_| self.needs_parse())?;
        self.reparse.running = true;
        self.reparse.job += 1;
        self.reparse.unparsed.clear();
        Some(ParseJob { grammar, rope: self.buffer.rope().clone(), old_tree: self.tree.clone(), job: self.reparse.job })
    }

    /// Takes the tree of a finished job; false when it came too late.
    /// Edits made meanwhile leave the document waiting for another job.
    pub fn install(&mut self, parsed: ParsedTree) -> bool {
        if !self.reparse.running || parsed.job != self.reparse.job {
            return false;
        }

        let unparsed = std::mem::take(&mut self.reparse.unparsed);
        self.tree = parsed.tree;

        if let Some(tree) = &mut self.tree {
            apply_changes(tree, &unparsed);
        }

        self.reparse.running = false;
        self.reparse.stale = !unparsed.is_empty();
        self.syntax_version += 1;
        true
    }

    /// Gives up the syntax tree, which takes several times the memory of
    /// the text: for documents nobody looks at. False when there is no
    /// up-to-date tree to give up.
    pub fn sleep_syntax(&mut self) -> bool {
        if self.tree.is_none() || self.reparse.stale || self.reparse.running {
            return false;
        }

        self.tree = None;
        self.reparse = Reparse { stale: true, asleep: true, job: self.reparse.job, ..Reparse::default() };
        self.syntax_version += 1;
        true
    }

    /// Brings back the tree of a document that sleeps: at once for small
    /// documents, with the next [`ParseJob`] for large ones.
    pub fn wake_syntax(&mut self) {
        if !self.reparse.asleep {
            return;
        }

        self.reparse.asleep = false;

        if !self.parses_in_background() {
            self.parse_now_with(&[]);
        }
    }

    pub fn is_asleep(&self) -> bool {
        self.reparse.asleep
    }

    /// Parses on the calling thread when the tree is behind the text.
    pub fn parse_now(&mut self) {
        if self.reparse.stale {
            self.parse_now_with(&[]);
        }
    }

    /// Changes whenever the tree does; what is derived from the tree is
    /// cached under it.
    pub fn syntax_version(&self) -> u64 {
        self.syntax_version
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::DocumentConfig;
    use aide_syntax::GrammarSource;
    use aide_text::{Edit, EditSelections, Selection, SelectionSet, Transaction};

    fn grammar() -> Arc<Grammar> {
        let source = GrammarSource { name: "rust", language: tree_sitter_rust::LANGUAGE.into(), highlights_query: tree_sitter_rust::HIGHLIGHTS_QUERY };
        Arc::new(Grammar::new(source).unwrap())
    }

    fn large_document() -> Document {
        let text = "fn value() -> u8 { 1 }\n".repeat(BACKGROUND_PARSE_BYTES / 23 + 10);
        Document::new(&text, DocumentConfig { grammar: Some(grammar()), ..DocumentConfig::default() })
    }

    fn type_at_start(document: &mut Document, text: &str) {
        let caret = SelectionSet::single(Selection::cursor(0));
        let selections = EditSelections { before: caret.clone(), after: caret };
        document.edit(&Transaction::single(Edit::insert(0, text)), selections).unwrap();
    }

    #[test]
    fn a_sleeping_document_has_no_tree_until_it_is_woken_or_edited() {
        let config = || DocumentConfig { grammar: Some(grammar()), ..DocumentConfig::default() };
        let mut document = Document::new("fn main() {}\n", config());
        assert!(document.sleep_syntax() && document.tree().is_none() && document.is_asleep());
        assert!(!document.needs_parse() && document.parse_job().is_none() && !document.sleep_syntax());
        document.wake_syntax();
        assert!(document.tree().is_some() && !document.is_asleep());
        document.sleep_syntax();
        type_at_start(&mut document, "// note\n");
        assert!(document.tree().is_some() && !document.is_asleep(), "an edit parses a small document again");
        let mut large = large_document();
        assert!(!large.sleep_syntax(), "nothing to give up before the first parse");
        let job = large.parse_job().unwrap();
        large.install(job.run());
        assert!(large.sleep_syntax() && !large.needs_parse());
        large.wake_syntax();
        assert!(large.tree().is_none() && large.needs_parse() && large.is_unparsed(), "a large document waits for a job");
    }

    #[test]
    fn a_large_document_is_parsed_by_a_job() {
        let mut document = large_document();
        assert!(document.tree().is_none() && document.is_unparsed() && document.needs_parse());
        let job = document.parse_job().unwrap();
        assert!(!document.needs_parse() && document.parse_job().is_none());
        assert!(document.install(job.run()));
        assert!(document.tree().is_some() && !document.needs_parse());
        assert_eq!(document.syntax_version(), 1);
    }

    #[test]
    fn edits_during_a_job_shift_its_tree_and_ask_for_another() {
        let mut document = large_document();
        let job = document.parse_job().unwrap();
        type_at_start(&mut document, "pub  ");
        assert!(document.install(job.run()));
        // The tree of the job is moved by the five typed bytes.
        assert_eq!(document.tree().unwrap().root_node().child(0).unwrap().start_byte(), 5);
        assert!(document.needs_parse());
        let again = document.parse_job().unwrap();
        assert!(document.install(again.run()));
        assert!(!document.needs_parse());
        assert_eq!(document.tree().unwrap().root_node().child(0).unwrap().start_byte(), 0);
    }

    #[test]
    fn parsing_now_drops_the_job_under_way() {
        let mut document = large_document();
        let job = document.parse_job().unwrap();
        document.parse_now();
        assert!(document.tree().is_some() && !document.needs_parse());
        assert!(!document.install(job.run()));
    }

    #[test]
    fn a_small_document_is_parsed_at_once() {
        let mut document = Document::new("fn a() {}\n", DocumentConfig { grammar: Some(grammar()), ..DocumentConfig::default() });
        assert!(document.tree().is_some() && !document.needs_parse());
        type_at_start(&mut document, "pub ");
        assert!(!document.needs_parse() && document.parse_job().is_none());
        assert_eq!(document.syntax_version(), 2);
    }
}
