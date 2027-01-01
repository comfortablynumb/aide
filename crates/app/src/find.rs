//! Text search: in the active editor, and across the files of the project.

use crate::find_files::{search_files, Scope, Wanted};
use crate::ide::Ide;
use crate::lsp::Usage;
use crate::run::Location;
use aide_editor::EditorAction;
use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

pub const DEFAULT_LIMIT: usize = 500;
/// The words that mark something left to do, and how many are listed.
const TODO_WORDS: &str = "TODO|FIXME|HACK|XXX";
const TODO_LIMIT: usize = 5000;

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, schemars::JsonSchema)]
pub struct Query {
    /// Text to find, or a regular expression when `regex` is true.
    pub text: String,
    /// Treat `text` as a regular expression (default false).
    #[serde(default)]
    pub regex: bool,
    /// Match case exactly. By default the search ignores case unless the
    /// text contains an upper-case letter.
    pub case_sensitive: Option<bool>,
    /// Match whole words only (default false).
    #[serde(default)]
    pub whole_word: bool,
}

/// A search of the project's files: what to find and where.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileSearch {
    pub query: Query,
    /// Files to look at, e.g. `*.rs, toml, !docs/*`; all when `None`.
    pub mask: Option<String>,
    /// Folder to search; the whole project when `None`.
    pub scope: Option<String>,
    pub limit: usize,
}

impl Query {
    pub fn plain(text: &str) -> Self {
        Self { text: text.to_string(), ..Self::default() }
    }

    pub fn compile(&self) -> Result<Regex, String> {
        let pattern = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        let pattern = if self.whole_word { format!(r"\b(?:{pattern})\b") } else { pattern };
        let sensitive = self.case_sensitive.unwrap_or_else(|| self.text.chars().any(char::is_uppercase));
        RegexBuilder::new(&pattern).case_insensitive(!sensitive).multi_line(true).build().map_err(|error| error.to_string())
    }

    /// True when the pattern matches a line exactly where it matches the
    /// whole text: always for plain text, and for a regular expression
    /// that does not anchor to the start or end of the line.
    pub fn line_independent(&self) -> bool {
        !self.regex || !(self.text.contains(['^', '$']) || self.text.contains(r"\A") || self.text.contains(r"\z"))
    }
}

/// Every match of `pattern` in `text`, at most one per line start, as
/// 1-based positions with the line they are on.
pub fn matches_in(path: &str, text: &str, pattern: &Regex, limit: usize) -> Vec<Usage> {
    let mut found = Vec::new();

    for (index, line) in text.lines().enumerate() {
        for hit in pattern.find_iter(line).filter(|hit| !hit.is_empty()) {
            if found.len() >= limit {
                return found;
            }

            let column = line[..hit.start()].chars().count() + 1;
            found.push(Usage { location: Location { path: path.to_string(), line: index + 1, column }, text: line.trim().to_string() });
        }
    }

    found
}

/// Results of a project-wide search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Found {
    pub query: String,
    pub matches: Vec<Usage>,
    pub files: usize,
    /// More matches exist than the limit allowed.
    pub truncated: bool,
}

pub struct FindState {
    /// The text of the last find, repeated by Find Next.
    pub last: Option<Query>,
    /// The matches highlighted in the editor.
    pub marks: Option<crate::replace::FindMarks>,
    pub searching: bool,
    /// Counts finished project searches; tools wait for it to change.
    pub finished: u64,
    pub results: Found,
    /// What to put in place of what the search finds.
    pub(crate) replacing: Option<crate::replace_files::Replacing>,
    /// When the search under way began (developer mode only).
    started: Option<u64>,
    generation: u64,
    /// Tells the search under way to stop.
    stop: Arc<std::sync::atomic::AtomicBool>,
    inbox: Receiver<(u64, Found)>,
    outbox: Arc<Mutex<Sender<(u64, Found)>>>,
}

impl Default for FindState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            last: None,
            marks: None,
            searching: false,
            finished: 0,
            results: Found::default(),
            replacing: None,
            started: None,
            generation: 0,
            stop: Arc::default(),
            inbox,
            outbox: Arc::new(Mutex::new(outbox)),
        }
    }
}

impl Ide {
    /// Selects the next (or previous) match of `query` after the caret,
    /// wrapping around the file.
    pub fn find_in_file(&mut self, query: &Query, forward: bool) -> Result<bool, String> {
        let pattern = query.compile()?;
        self.find.last = Some(query.clone());
        self.mark_matches(query);
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return Ok(false);
        };
        let (rope, selection) = (document.rope(), view.selections.primary());
        let text = rope.to_string();
        let ranges: Vec<(usize, usize)> =
            pattern.find_iter(&text).filter(|hit| !hit.is_empty()).map(|hit| (rope.byte_to_char(hit.start()), rope.byte_to_char(hit.end()))).collect();
        let next = match forward {
            true => ranges.iter().find(|range| range.0 >= selection.end()).or(ranges.first()),
            false => ranges.iter().rev().find(|range| range.1 <= selection.start()).or(ranges.last()),
        };
        let Some(&(start, end)) = next else {
            self.set_status(format!("`{}` was not found", query.text));
            return Ok(false);
        };
        let position = ranges.iter().position(|range| *range == (start, end)).unwrap_or(0) + 1;
        self.edit(EditorAction::SetCursor { offset: start, extend: false });
        self.edit(EditorAction::SetCursor { offset: end, extend: true });
        self.set_status(format!("Match {position} of {}", ranges.len()));
        Ok(true)
    }

    /// Repeats the last find.
    pub fn find_again(&mut self, forward: bool) -> Result<bool, String> {
        let query = self.find.last.clone().ok_or("nothing has been searched for yet")?;
        self.find_in_file(&query, forward)
    }

    /// Searches the project's files in the background; the results fill the
    /// Usages tool window. `glob` limits the files, e.g. `*.rs`.
    pub fn find_in_files(&mut self, query: &Query, glob: Option<&str>, limit: usize) -> Result<(), String> {
        self.search_project(&FileSearch { query: query.clone(), mask: glob.map(str::to_string), scope: None, limit })
    }

    /// Searches the files a [`FileSearch`] names, in the background.
    pub fn search_project(&mut self, search: &FileSearch) -> Result<(), String> {
        let (query, limit) = (&search.query, search.limit);
        let pattern = query.compile()?;
        let workspace = self.workspace.as_ref().ok_or("no folder is open")?;
        let scope = Scope {
            paths: workspace.index.snapshot(),
            root: workspace.root.clone(),
            folder: search.scope.as_ref().map(|scope| format!("{}/", scope.trim_end_matches('/'))),
            mask: aide_workspace::FileMask::parse(search.mask.as_deref().unwrap_or_default()),
            open: self.open_texts(),
        };
        self.find.started = self.timer();
        let find = &mut self.find;
        find.generation += 1;
        find.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        find.stop = Arc::default();
        let stop = find.stop.clone();
        find.searching = true;
        find.replacing = None;
        find.last = Some(query.clone());
        let (outbox, waker, generation, fs, query) = (find.outbox.clone(), self.waker.clone(), find.generation, self.services.fs.clone(), query.clone());
        self.services.background.spawn(Box::new(move || {
            let wanted = Wanted { pattern: &pattern, prefilter: query.line_independent(), limit, stop: &stop };
            let mut found = search_files(&scope.candidates(), &wanted, fs.as_ref());
            found.query = query.text;

            if let Ok(outbox) = outbox.lock() {
                let _ = outbox.send((generation, found));
            }

            waker();
        }));
        Ok(())
    }

    /// The text of the files that are open, as edited.
    pub(crate) fn open_texts(&self) -> std::collections::HashMap<String, String> {
        self.editors.documents().filter_map(|document| Some((document.path.clone()?, document.rope().to_string()))).collect()
    }

    /// Lists the comments that leave something to do, as a search.
    pub fn find_todos(&mut self) -> Result<(), String> {
        let last = self.find.last.clone();
        let query = Query { text: TODO_WORDS.to_string(), regex: true, case_sensitive: Some(true), whole_word: true };
        let started = self.search_project(&FileSearch { query, limit: TODO_LIMIT, ..FileSearch::default() });
        // Find goes on offering what was typed last.
        self.find.last = last;
        started
    }

    /// Gives up the project search under way: its threads stop and its
    /// result is dropped.
    pub fn cancel_project_search(&mut self) {
        self.find.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.find.generation += 1;
        self.find.searching = false;
        self.find.started = None;
    }

    pub(crate) fn drain_find_results(&mut self) {
        while let Ok((generation, found)) = self.find.inbox.try_recv() {
            if generation != self.find.generation {
                continue;
            }

            let more = if found.truncated { "+" } else { "" };
            let noun = if found.matches.len() == 1 { "match" } else { "matches" };
            let files = crate::util::count_of(found.files, "file", "s");
            self.set_status(format!("{}{more} {noun} for `{}` in {files}", found.matches.len(), found.query));
            let matches = found.matches.clone();
            self.find.results = found;
            let started = self.find.started.take();
            self.timed("search.project", started);
            self.find.searching = false;
            self.find.finished += 1;
            self.list_usages(matches);
            self.ask_to_replace();
        }
    }

    /// Moves the caret to `line[:column]` as typed into the Go to Line prompt.
    pub fn go_to_line(&mut self, text: &str) -> Result<(), String> {
        let (line, column) = text.split_once(':').unwrap_or((text, "1"));
        let parse = |part: &str| part.trim().parse::<usize>().ok().filter(|number| *number >= 1).ok_or_else(|| format!("`{text}` is not a line number"));
        let path = self.editors.active_document().and_then(|document| document.path.clone()).ok_or("no file is open")?;
        self.open_location(&Location { path, line: parse(line)?, column: parse(column)? }).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::MockProcessHost;
    use aide_workspace::MemoryFs;

    fn ide() -> Ide {
        let fs = MemoryFs::new()
            .with_file("/w/a.rs", "let total = 1;\nlet Total = total + 2;\n")
            .with_file("/w/b.txt", "the total\n")
            .with_file("/w/c.bin", "to\0tal total");
        let mut ide = Ide::new(test_services_with(fs, MockProcessHost::new()));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        ide
    }

    fn selection(ide: &Ide) -> (usize, usize) {
        let primary = ide.editors.active_view().unwrap().selections.primary();
        (primary.start(), primary.end())
    }

    #[test]
    fn finds_matches_with_smart_case_and_regex() {
        let pattern = Query::plain("total").compile().unwrap();
        let found = matches_in("/w/a.rs", "let total = 1;\nlet Total = total + 2;\n", &pattern, 10);
        assert_eq!(found.iter().map(|usage| (usage.location.line, usage.location.column)).collect::<Vec<_>>(), [(1, 5), (2, 5), (2, 13)]);
        assert_eq!(matches_in("p", "Total total", &Query::plain("Total").compile().unwrap(), 10).len(), 1);
        let regex = Query { text: r"\bt\w+l\b".into(), regex: true, case_sensitive: Some(true), whole_word: false };
        assert_eq!(matches_in("p", "Total total", &regex.compile().unwrap(), 10)[0].location.column, 7);
        assert!(Query { text: "(".into(), regex: true, case_sensitive: None, whole_word: false }.compile().is_err());
        let word = Query { whole_word: true, ..Query::plain("tot") };
        assert!(matches_in("p", "total tot", &word.compile().unwrap(), 10).iter().map(|usage| usage.location.column).eq([7]));
        assert!(Query::plain("(").compile().is_ok());
    }

    #[test]
    fn find_next_and_previous_wrap_around_the_file() {
        let mut ide = ide();
        assert!(ide.find_in_file(&Query::plain("total"), true).unwrap());
        assert_eq!(selection(&ide), (4, 9));
        ide.find_again(true).unwrap();
        ide.find_again(true).unwrap();
        assert_eq!((selection(&ide), ide.status.as_str()), ((27, 32), "Match 3 of 3"));
        ide.find_again(true).unwrap();
        assert_eq!(selection(&ide), (4, 9));
        ide.find_again(false).unwrap();
        assert_eq!(selection(&ide), (27, 32));
        assert!(!ide.find_in_file(&Query::plain("absent"), true).unwrap());
    }

    #[test]
    fn a_cancelled_project_search_leaves_no_result() {
        let mut ide = ide();
        ide.find_in_files(&Query::plain("total"), None, 100).unwrap();
        ide.cancel_project_search();
        ide.drain_find_results();
        assert!(ide.find.results.matches.is_empty() && !ide.find.searching && ide.find.finished == 0);
        ide.find_in_files(&Query::plain("total"), None, 100).unwrap();
        ide.drain_find_results();
        assert!(!ide.find.results.matches.is_empty(), "the next search is not affected");
    }

    #[test]
    fn project_search_uses_unsaved_text_and_skips_binaries() {
        let mut ide = ide();
        ide.edit(EditorAction::Insert("total ".into()));
        ide.find_in_files(&Query::plain("total"), None, 100).unwrap();
        ide.tick();
        assert_eq!((ide.find.results.matches.len(), ide.find.results.files, ide.find.finished), (5, 2, 1));
        assert_eq!(ide.panel_lines("usages", 0, 1)[0].text, "a.rs:1  total let total = 1;");
        ide.find_in_files(&Query::plain("total"), Some("*.txt"), 100).unwrap();
        ide.tick();
        assert_eq!(ide.lsp.usages.len(), 1);
        ide.find_in_files(&Query::plain("total"), None, 2).unwrap();
        ide.tick();
        assert!(ide.find.results.truncated && ide.status.starts_with("2+ matches"));
        let scoped = FileSearch { query: Query::plain("total"), mask: Some("rs, txt".into()), scope: Some("/w/sub".into()), limit: 100 };
        ide.search_project(&scoped).unwrap();
        ide.tick();
        assert_eq!(ide.lsp.usages.len(), 0, "nothing below /w/sub");
        ide.search_project(&FileSearch { scope: Some("/w".into()), mask: Some("!*.rs".into()), ..scoped }).unwrap();
        ide.tick();
        assert_eq!(ide.lsp.usages.iter().map(|usage| usage.location.path.as_str()).collect::<Vec<_>>(), ["/w/b.txt"]);
    }

    #[test]
    fn goes_to_a_typed_line_and_column() {
        let mut ide = ide();
        ide.go_to_line("2:5").unwrap();
        assert_eq!(selection(&ide), (19, 19));
        assert!(ide.go_to_line("zero").is_err());
    }

    #[test]
    fn todo_comments_are_listed_and_find_keeps_its_text() {
        let mut ide = ide();
        ide.find.last = Some(Query::plain("total"));
        ide.services.fs.write("/w/b.txt", b"// TODO: later\ntodo TODOS\n# FIXME now\n").unwrap();
        ide.find_todos().unwrap();
        ide.tick();
        assert_eq!(ide.lsp.usages.iter().map(|usage| usage.location.line).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(ide.find.last, Some(Query::plain("total")));
    }
}
