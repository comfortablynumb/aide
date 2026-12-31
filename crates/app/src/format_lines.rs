//! Reformatting some lines of a file: the selected ones, or those that
//! differ from the last commit. The language server formats the whole
//! file, since few can do less, and only what touches the lines is taken.

use crate::ide::Ide;
use aide_lsp::{FileEdits, LspEvent, Request};
use aide_text::{Edit, Rope, RopeExt};
use aide_vcs::{changes, touches, Change};
use std::collections::BTreeMap;
use std::ops::Range;

/// The lines a formatting request was made for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormatLines {
    /// Version of the text they are lines of.
    version: u64,
    /// 0-based.
    lines: Vec<Range<usize>>,
}

/// The requests on their way: server and id.
pub(crate) type FormatRequests = BTreeMap<(String, u64), FormatLines>;

/// `text` after the edits of a server.
fn applied(rope: &Rope, edits: &[aide_lsp::TextEdit]) -> String {
    let place = |edit: &aide_lsp::TextEdit| edit.range.start.to_offset(rope)..edit.range.end.to_offset(rope);
    let mut edits: Vec<(Range<usize>, &str)> = edits.iter().map(|edit| (place(edit), edit.text.as_str())).collect();
    edits.sort_by_key(|(place, _)| (place.start, place.end));
    let mut result = String::with_capacity(rope.len_bytes());
    let mut done = 0;

    for (place, text) in edits {
        result.extend(rope.slice(done..place.start.max(done)).chunks());
        result.push_str(&text.replace("\r\n", "\n"));
        done = place.end.max(done);
    }

    result.extend(rope.slice(done..).chunks());
    result
}

/// A change split into the smallest parts in which only spaces and line
/// ends differ; what is left after them belongs together.
fn split(change: Change, old: &[&str], new: &[&str]) -> Vec<Change> {
    let letters = |lines: &[&str]| lines.iter().flat_map(|line| line.chars()).filter(|letter| !letter.is_whitespace()).collect::<String>();
    let (mut parts, mut from) = (Vec::new(), (change.old.start, change.new.start));
    let mut to = from;

    while to.0 < change.old.end && to.1 < change.new.end {
        to = (to.0 + 1, to.1 + 1);
        let (mut before, mut after) = (letters(&old[from.0..to.0]), letters(&new[from.1..to.1]));

        // The side that has less of the text takes another line.
        while before != after {
            if before.starts_with(&after) && to.1 < change.new.end {
                after.push_str(&letters(&new[to.1..to.1 + 1]));
                to.1 += 1;
            } else if after.starts_with(&before) && to.0 < change.old.end {
                before.push_str(&letters(&old[to.0..to.0 + 1]));
                to.0 += 1;
            } else {
                parts.push(Change { old: from.0..change.old.end, new: from.1..change.new.end });
                return parts;
            }
        }

        parts.push(Change { old: from.0..to.0, new: from.1..to.1 });
        from = to;
    }

    if from != (change.old.end, change.new.end) {
        parts.push(Change { old: from.0..change.old.end, new: from.1..change.new.end });
    }

    parts
}

/// The edits that give the wanted lines of `rope` the text they have in
/// `formatted`.
fn edits_of_lines(rope: &Rope, formatted: &str, wanted: &[Range<usize>]) -> Vec<Edit> {
    let text = rope.to_string();
    let (old, new): (Vec<&str>, Vec<&str>) = (text.split_inclusive('\n').collect(), formatted.split_inclusive('\n').collect());
    let found = changes(&text, formatted).into_iter().flat_map(|change| split(change, &old, &new));
    let start = |line: usize| if line >= old.len() { rope.len_chars() } else { rope.line_start(line) };
    found
        .filter(|change| wanted.iter().any(|lines| touches(lines, &change.old)))
        .map(|change| Edit::new(start(change.old.start), start(change.old.end), new[change.new].concat()))
        .collect()
}

impl Ide {
    /// The lines the carets and selections of the active editor are on. A
    /// selection that ends before the first character of a line leaves
    /// that line out.
    fn selected_lines(&self) -> Vec<Range<usize>> {
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return Vec::new();
        };
        let rope = document.rope();
        let lines = |range: Range<usize>| {
            let (first, last) = (rope.offset_to_point(range.start), rope.offset_to_point(range.end));
            let end = if last.column == 0 && last.line > first.line { last.line } else { last.line + 1 };
            first.line..end
        };
        view.selections.items().iter().map(|selection| lines(selection.start()..selection.end())).collect()
    }

    /// Whether text is selected in the active editor.
    pub(crate) fn has_selection(&self) -> bool {
        self.editors.active_view().is_some_and(|view| view.selections.items().iter().any(|selection| !selection.is_empty()))
    }

    /// Reformats the selected lines, or the line of the caret.
    pub fn reformat_selection(&mut self) {
        let lines = self.selected_lines();
        self.reformat_lines(lines);
    }

    /// Reformats the lines that differ from the last commit.
    pub fn reformat_changed(&mut self) {
        match self.lines_changed_since_commit() {
            Ok(lines) if lines.is_empty() => self.set_status("No line differs from the last commit"),
            Ok(lines) => self.reformat_lines(lines),
            Err(message) => self.set_status(message),
        }
    }

    fn reformat_lines(&mut self, lines: Vec<Range<usize>>) {
        let request = self.formatting_params();
        let sent = request.and_then(|(index, params)| Some((index, self.lsp_request(index, Request::Formatting, params, false)?)));

        match sent.and_then(|(index, key)| Some((key, self.editors.document(index)?.buffer().version()))) {
            Some((key, version)) => drop(self.lsp.format_lines.insert(key, FormatLines { version, lines })),
            None => self.set_status(self.why_no_answer()),
        }
    }

    /// Takes what belongs to the lines out of the server's answer.
    pub(crate) fn finish_format_lines(&mut self, event: LspEvent, asked: &FormatLines) {
        match event {
            LspEvent::Edits { files, .. } => {
                let done = files.first().map_or(Ok(0), |file| self.apply_to_lines(file, asked));
                self.set_status(match done {
                    Ok(0) => "The lines are formatted already".to_string(),
                    Ok(count) => format!("Reformatted {}", crate::util::count_of(count, "place", "s")),
                    Err(message) => message,
                });
            }
            LspEvent::Failed { message, .. } => self.set_status(message),
            _ => {}
        }
    }

    fn apply_to_lines(&mut self, file: &FileEdits, asked: &FormatLines) -> Result<usize, String> {
        let index = self.editors.find_path(&file.path).ok_or("The file was closed before it was reformatted")?;
        let document = self.editors.document(index).ok_or("The file was closed before it was reformatted")?;

        if document.buffer().version() != asked.version {
            return Err("The text changed meanwhile: reformat again".to_string());
        }

        let rope = document.rope();
        let edits = edits_of_lines(rope, &applied(rope, &file.edits), &asked.lines);
        let count = edits.len();

        if count > 0 {
            self.apply_edits_to_tab(index, edits).map_err(|error| error.to_string())?;
        }

        Ok(count)
    }
}

#[cfg(test)]
// One range of lines is what a selection comes to.
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;
    use crate::services::test_services;
    use aide_lsp::{LspPosition, LspRange, Pending, TextEdit};
    use aide_workspace::MemoryFs;

    const TEXT: &str = "fn a(){\nlet x=1;\n  let y = 2;\n}\nfn b( ){}\n";
    const FORMATTED: &str = "fn a() {\n    let x = 1;\n    let y = 2;\n}\nfn b() {}\n";

    #[test]
    fn lines_that_become_several_leave_their_neighbours_alone() {
        let old: Vec<&str> = vec!["let a=1;\n", "if b { return ; }\n", "f(a,\n", "b);\n", "g(x)\n"];
        let new: Vec<&str> = vec!["let a = 1;\n", "if b {\n", "    return;\n", "}\n", "f(a, b);\n", "g(x, )\n"];
        let parts = split(Change { old: 0..5, new: 0..6 }, &old, &new);
        let places: Vec<_> = parts.into_iter().map(|part| (part.old, part.new)).collect();
        assert_eq!(places, [(0..1, 0..1), (1..2, 1..4), (2..4, 4..5), (4..5, 5..6)]);
    }

    fn event(text: &str) -> LspEvent {
        let whole = LspRange { start: LspPosition { line: 0, character: 0 }, end: LspPosition { line: 5, character: 0 } };
        let pending = Pending { id: 1, request: Request::Formatting, path: "/w/a.rs".into(), version: 1 };
        LspEvent::Edits { pending, files: vec![FileEdits { path: "/w/a.rs".into(), edits: vec![TextEdit { range: whole, text: text.into() }] }] }
    }

    fn formatted(lines: Vec<Range<usize>>) -> (String, String) {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", TEXT)));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        let version = ide.editors.active_document().unwrap().buffer().version();
        ide.finish_format_lines(event(FORMATTED), &FormatLines { version, lines });
        (ide.editors.active_document().unwrap().buffer().text(), ide.status.clone())
    }

    #[test]
    fn only_the_wanted_lines_change() {
        let (text, status) = formatted(vec![2..3]);
        assert_eq!(text, "fn a(){\nlet x=1;\n    let y = 2;\n}\nfn b( ){}\n");
        assert_eq!(status, "Reformatted 1 place");
        let (text, _) = formatted(vec![4..5]);
        assert!(text.starts_with("fn a(){\nlet x=1;") && text.ends_with("fn b() {}\n"), "{text}");
        assert_eq!(formatted(vec![3..4]), (TEXT.to_string(), "The lines are formatted already".to_string()));
    }

    #[test]
    fn lines_that_were_joined_change_together() {
        let rope = Rope::from_str("f(a,\n  b);\nend\n");
        let edits = edits_of_lines(&rope, "f(a, b);\nend\n", std::slice::from_ref(&(1..2)));
        assert_eq!(edits, [Edit::new(0, 11, "f(a, b);\n")]);
    }

    #[test]
    fn an_answer_for_an_older_text_is_not_used() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", TEXT)));
        ide.open_file("/w/a.rs").unwrap();
        ide.finish_format_lines(event(FORMATTED), &FormatLines { version: 999, lines: vec![0..9] });
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), TEXT);
        assert!(ide.status.contains("changed meanwhile"));
        ide.reformat_selection();
        assert_eq!(ide.status, "No language server is ready for this file");
    }

    #[test]
    fn a_selection_that_ends_at_the_start_of_a_line_leaves_it_out() {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.rs", TEXT)));
        ide.open_file("/w/a.rs").unwrap();
        assert_eq!((ide.selected_lines(), ide.has_selection()), (vec![0..1], false));
        ide.editors.active_pair_mut().unwrap().1.selections = aide_text::SelectionSet::single(aide_text::Selection::new(8, 17));
        assert_eq!((ide.selected_lines(), ide.has_selection()), (vec![1..2], true));
    }
}
