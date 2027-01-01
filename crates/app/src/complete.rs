//! Completion beyond what a language server lists: the words of the
//! file when no server can answer, and the parentheses of a call when a
//! function is taken from the list.

use crate::ide::Ide;
use crate::lsp::Completion;
use aide_editor::EditorAction;
use aide_lsp::{CompletionItem, Inserts};
use aide_text::{is_word_char, Rope, RopeExt};
use std::collections::HashMap;

/// Lines above and below the caret whose words are offered.
const WORD_LINES: usize = 1500;
const WORD_LIMIT: usize = 400;
const WORD_MIN: usize = 3;
/// Typed characters after which the words of the file are offered.
const AUTO_PREFIX: usize = 2;
/// Files of prose: a list of words popping up there would take Enter.
const PROSE: [&str; 3] = ["markdown", "text", "plain text"];

/// The identifiers of at least three characters on `line`.
fn words_of(line: &str) -> impl Iterator<Item = &str> {
    let words = line.split(|c: char| !is_word_char(c));
    words.filter(|word| word.chars().count() >= WORD_MIN && !word.starts_with(|c: char| c.is_ascii_digit()))
}

/// End of the identifier that `offset` stands in or before.
fn word_end(rope: &Rope, offset: usize) -> usize {
    let mut end = offset;

    while rope.char_at(end).is_some_and(is_word_char) {
        end += 1;
    }

    end
}

/// The words around `line` of `rope` as completion items, those of the
/// nearest lines first. `typing` (the word at the caret) is left out
/// unless it also stands elsewhere.
pub(crate) fn nearby_words(rope: &Rope, line: usize, typing: &str) -> Vec<CompletionItem> {
    let (first, last) = (line.saturating_sub(WORD_LINES), (line + WORD_LINES).min(rope.line_count().saturating_sub(1)));
    let mut nearest: HashMap<String, (usize, usize)> = HashMap::new();

    for at in first..=last {
        let text = rope.line_text(at);

        for word in words_of(&text) {
            let seen = nearest.entry(word.to_string()).or_insert((usize::MAX, 0));
            *seen = (seen.0.min(at.abs_diff(line)), seen.1 + 1);
        }
    }

    let mut words: Vec<(usize, String)> =
        nearest.into_iter().filter(|(word, (_, count))| word != typing || *count > 1).map(|(word, (far, _))| (far, word)).collect();
    words.sort();
    words.truncate(WORD_LIMIT);
    words.into_iter().map(|(far, word)| word_item(word, far)).collect()
}

fn word_item(word: String, far: usize) -> CompletionItem {
    let detail = "word in this file".to_string();
    CompletionItem {
        inserts: Inserts::Text,
        label: word.clone(),
        detail,
        kind: "text",
        insert_text: word.clone(),
        edit: None,
        sort_text: format!("{far:06}"),
        filter_text: word,
        extra_edits: Vec::new(),
        resolve: None,
    }
}

/// What follows a completed name that is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    /// `(` with the caret after it, for the arguments.
    Arguments,
    /// `()`: there is nothing to pass.
    Empty,
}

/// Whether the signature in `detail` (`func(s string) string`,
/// `fn(&self) -> u32`) asks for arguments.
fn takes_arguments(detail: &str) -> bool {
    let Some((_, rest)) = detail.split_once('(') else {
        return true;
    };
    let inside = rest.split(')').next().unwrap_or_default().trim();
    !matches!(inside, "" | "self" | "&self" | "&mut self" | "mut self" | "void")
}

/// The parentheses to add after `item` when it was taken from the
/// list: for functions and methods, unless they are already there
/// (`next` is what follows the caret) or the name is only mentioned, as
/// in an import (`before` is the line up to the name).
pub(crate) fn call_of(item: &CompletionItem, before: &str, next: Option<char>) -> Option<Call> {
    let callable = matches!(item.kind, "function" | "method" | "constructor") && item.inserts == Inserts::Text;
    let inserted = item.edit.as_ref().map_or(item.insert_text.as_str(), |edit| edit.text.as_str());
    let mentioned = ["use ", "pub use ", "import ", "from ", "#include"].iter().any(|start| before.trim_start().starts_with(start));

    if !callable || mentioned || next == Some('(') || inserted.contains('(') {
        return None;
    }

    Some(if takes_arguments(&item.detail) { Call::Arguments } else { Call::Empty })
}

/// Where the text that `item` takes the place of starts: at the word at
/// `anchor`, or before it when the name begins with what is no letter,
/// as `$total`, `margin-top` and `./lib` do.
pub(crate) fn replaced_from(item: &CompletionItem, rope: &Rope, (anchor, caret): (usize, usize)) -> usize {
    let line = rope.offset_to_point(anchor).line;

    if let Some(edit) = &item.edit {
        return if edit.range.start.line == line { edit.range.start.to_offset(rope).min(anchor) } else { anchor };
    }

    let (before, text) = (rope.slice(rope.line_start(line)..anchor).to_string(), item.insert_text.as_str());
    let typed = rope.slice(anchor..caret).to_string().to_lowercase();
    let is_there = |at: &usize| before.ends_with(&text[..*at]) && text[*at..].to_lowercase().starts_with(&typed);
    let shared = text.char_indices().map(|(at, _)| at).rfind(is_there).unwrap_or(0);
    anchor - text[..shared].chars().count()
}

impl Ide {
    /// Lists the words of the file that match what is typed at the caret.
    /// True when there is something to show.
    pub(crate) fn complete_from_words(&mut self) -> bool {
        let Some((document, view)) = self.editors.active_document().zip(self.editors.active_view()) else {
            return false;
        };
        let (rope, caret) = (document.rope(), view.selections.primary().head);
        let anchor = crate::assist::word_start(rope, caret);
        let prefix = rope.slice(anchor..caret).to_string();
        let typing = rope.slice(anchor..word_end(rope, caret)).to_string();
        let mut items = nearby_words(rope, rope.offset_to_point(caret).line, &typing);
        items.extend(self.snippet_completions());
        let shown = crate::assist::filter_items(&items, &prefix);
        let path = document.path.clone().unwrap_or_default();
        self.lsp.completion = (!shown.is_empty()).then_some(Completion { path, items, shown, selected: 0, anchor });
        self.lsp.completion.is_some()
    }

    /// While typing in a code file that no language server answers for:
    /// offers the words of the file once two characters are typed.
    pub(crate) fn words_after_edit(&mut self, prefix: &str) {
        let language = self.editors.active_document().and_then(|document| document.language.clone());
        let code = language.as_deref().is_some_and(|language| !PROSE.contains(&language));

        if code && self.lsp.completion.is_none() && prefix.chars().count() >= AUTO_PREFIX {
            self.complete_from_words();
        }
    }

    /// After a function was taken from the list: types its parentheses
    /// and shows what it expects.
    pub(crate) fn complete_call(&mut self, call: Call) {
        self.edit(EditorAction::Insert("(".to_string()));

        match call {
            Call::Arguments => self.signature_after_edit(Some("(")),
            Call::Empty => {
                self.edit(EditorAction::Insert(")".to_string()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_ui::{InputEvent, Key, KeyPress, Modifiers};

    #[test]
    fn a_name_may_start_before_the_word() {
        let item = |text: &str| CompletionItem { insert_text: text.into(), ..function("") };
        let from = |line: &str, item: &CompletionItem| {
            let rope = Rope::from_str(line);
            let caret = rope.len_chars();
            replaced_from(item, &rope, (crate::assist::word_start(&rope, caret), caret))
        };
        assert_eq!((from("echo $to", &item("$total")), from("  margin-to", &item("margin-top")), from("x.pri", &item("print"))), (5, 2, 2));
        assert_eq!((from("  a.Ma", &item("a.main")), from("x = $", &item("$total"))), (2, 4), "case does not count");
        let position = |character: u32| aide_lsp::LspPosition { line: 0, character: character as _ };
        let range = aide_lsp::LspRange { start: position(6), end: position(10) };
        let path = CompletionItem { edit: Some(aide_lsp::TextEdit { range, text: "./lib".into() }), ..item("lib") };
        assert_eq!(from("from './li", &path), 6, "the server knows best");
    }

    fn function(detail: &str) -> CompletionItem {
        let name = "run".to_string();
        CompletionItem {
            inserts: Inserts::Text,
            label: name.clone(),
            detail: detail.into(),
            kind: "function",
            insert_text: name.clone(),
            edit: None,
            sort_text: name.clone(),
            filter_text: name,
            extra_edits: Vec::new(),
            resolve: None,
        }
    }

    fn ide(file: &str, text: &str) -> Ide {
        let mut ide = Ide::new(crate::services::test_services(aide_workspace::MemoryFs::new().with_file(file, text)));
        ide.open_folder("/w").unwrap();
        ide.open_file(file).unwrap();
        ide
    }

    fn type_text(ide: &mut Ide, text: &str) {
        for c in text.chars() {
            let key = if c == '\n' { Key::Enter } else { Key::Char(c) };
            let text = (c != '\n').then(|| c.to_string());
            ide.handle_input(InputEvent::Key(KeyPress { key, modifiers: Modifiers::NONE, text }));
        }
    }

    fn text_of(ide: &Ide) -> String {
        ide.editors.active_document().unwrap().rope().to_string()
    }

    #[test]
    fn without_a_language_server_typing_code_lists_the_words_of_the_file() {
        let mut ide = ide("/w/a.rs", "\nfn sum_of_squares(limit: u64) -> u64 { limit }\n");
        type_text(&mut ide, "s");
        assert!(ide.lsp.completion.is_none(), "one letter is too little");
        type_text(&mut ide, "u");
        let completion = ide.lsp.completion.as_ref().unwrap();
        assert_eq!(completion.chosen().unwrap().label, "sum_of_squares");
        type_text(&mut ide, "m\n");
        assert!(text_of(&ide).starts_with("sum_of_squares\nfn sum"), "Enter takes the word: {}", text_of(&ide));
        assert!(ide.lsp.completion.is_none());
    }

    #[test]
    fn prose_gets_no_list_unless_it_is_asked_for() {
        let mut ide = ide("/w/notes.md", "\nlimited liability\n");
        type_text(&mut ide, "lim");
        assert!(ide.lsp.completion.is_none());
        ide.request_completion();
        assert_eq!(ide.lsp.completion.as_ref().unwrap().chosen().unwrap().label, "limited");
        let mut empty = self::ide("/w/empty.md", "");
        empty.request_completion();
        assert_eq!(empty.status, "Nothing to complete here");
    }

    #[test]
    fn taking_a_function_types_its_parentheses() {
        let mut ide = ide("/w/a.rs", "");
        let item = |name: &str, detail: &str| CompletionItem { label: name.into(), insert_text: name.into(), filter_text: name.into(), ..function(detail) };
        let items = vec![item("to_upper", "fn(&self, text: &str) -> String"), item("total", "fn(&self) -> u64")];
        let offer = |ide: &mut Ide, selected: usize| {
            let anchor = ide.editors.active_view().unwrap().selections.primary().head;
            ide.lsp.completion = Some(Completion { path: "/w/a.rs".into(), items: items.clone(), shown: vec![0, 1], selected, anchor });
            ide.accept_completion();
        };
        offer(&mut ide, 0);
        type_text(&mut ide, "x");
        assert_eq!(text_of(&ide), "to_upper(x)", "the caret waits between the parentheses");
        ide.lsp.hover = Some(crate::lsp::HoverInfo { text: "docs".into(), offset: 0 });
        ide.open_file("/w/a.rs").unwrap();
        assert!(ide.lsp.hover.is_none(), "what floats over a file goes when a tab is shown");
        let mut ide = self::ide("/w/b.rs", "");
        offer(&mut ide, 1);
        type_text(&mut ide, ";");
        assert_eq!(text_of(&ide), "total();", "nothing to pass: the caret is behind them");
    }

    #[test]
    fn the_words_of_the_file_are_offered_nearest_first() {
        let rope = Rope::from_str("let total_count = 1;\nlet tot = total_count + offset;\nfn total() {}\nlet x9 = 2; // 42nd to\n");
        let labels = |line: usize, typing: &str| nearby_words(&rope, line, typing).into_iter().map(|item| item.label).collect::<Vec<_>>();
        assert_eq!(labels(1, "tot"), ["let", "offset", "total_count", "total"], "what is being typed is not offered; short words and numbers neither");
        assert_eq!(labels(2, "")[0], "total");
        assert_eq!(labels(0, "let"), ["let", "total_count", "offset", "tot", "total"], "a word that also stands elsewhere is");
        assert_eq!(nearby_words(&rope, 0, "")[0].detail, "word in this file");
    }

    #[test]
    fn a_function_taken_from_the_list_gets_its_parentheses() {
        assert_eq!(call_of(&function("func(s string) string"), "\tout := strings.", None), Some(Call::Arguments));
        assert_eq!(call_of(&function("fn(&self, limit: u64) -> u64"), "    value.", Some(';')), Some(Call::Arguments));
        assert_eq!(call_of(&function("func() string"), "", None), Some(Call::Empty));
        assert_eq!(call_of(&function("fn(&mut self)"), "", None), Some(Call::Empty));
        assert_eq!(call_of(&function(""), "", None), Some(Call::Arguments), "an unknown signature leaves room for arguments");
        assert_eq!(call_of(&function("func(s string)"), "x := ", Some('(')), None, "they are there already");
        assert_eq!(call_of(&function("fn(u8)"), "    use crate::util::", None), None, "an import only names it");
        assert_eq!(call_of(&CompletionItem { kind: "variable", ..function("u64") }, "", None), None);
        assert_eq!(call_of(&CompletionItem { insert_text: "run($0)".into(), ..function("fn()") }, "", None), None);
    }
}
