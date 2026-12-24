//! The blocks around a line: named ones from the syntax tree, headings
//! in Markdown, and by the indentation in files without a grammar.

use crate::document::Document;
use crate::folds::{block_at, can_fold, indent_of};
use crate::view::View;
use aide_syntax::{scopes_at, scopes_in, NamedScope};
use aide_text::{Rope, RopeExt};
use aide_workspace::is_markdown;
use std::ops::Range;

/// Header lines kept at the top of the editor.
pub const MOST_PINNED: usize = 5;
/// How far up the lines around one are looked for by the indentation.
const REACH: usize = 20_000;
const LONGEST_LABEL: usize = 60;

/// A block of lines with a name: a function, a type, a heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub label: String,
    /// `function`, `struct`, `heading` or `block`.
    pub kind: &'static str,
    /// Zero-based line with its name, and the last line it goes to; of a
    /// block told by its indentation, as far as it was followed.
    pub line: usize,
    pub end: usize,
}

impl From<NamedScope> for Scope {
    fn from(scope: NamedScope) -> Self {
        Self { label: scope.name, kind: scope.kind, line: scope.row, end: scope.end_row }
    }
}

/// How the scopes of a document are found.
enum Source<'a> {
    Tree(&'a aide_syntax::Tree),
    Headings,
    Indentation(usize),
}

fn source(document: &Document) -> Option<Source<'_>> {
    if document.grammar.is_some() {
        return document.tree().map(Source::Tree);
    }

    if document.is_large() || document.is_picture() {
        return None;
    }

    match document.path.as_deref().is_some_and(is_markdown) {
        true => Some(Source::Headings),
        false => document.lexical().map(|_| Source::Indentation(document.settings.indent_width.max(1))),
    }
}

/// A line as the name of the block it begins: `"scripts": {` is
/// `scripts`. `None` for a line of brackets alone.
fn label_of(rope: &Rope, line: usize) -> Option<String> {
    let text = rope.line_prefix(line, 200);
    let bare = text.trim().trim_end_matches(['{', '[', '(', ':', '=', ' ']).trim_matches(['"', '\'']).trim();
    bare.chars().any(char::is_alphanumeric).then(|| bare.chars().take(LONGEST_LABEL).collect())
}

/// The block that `line` begins. Its end is not looked for: it is given
/// as `end`.
fn block(rope: &Rope, (line, end): (usize, usize), tab_width: usize) -> Option<Scope> {
    // A brace on a line of its own belongs to the line before it.
    let named = label_of(rope, line).map(|label| (label, line));
    let header = || line.checked_sub(1).filter(|before| indent_of(rope, *before, tab_width) == indent_of(rope, line, tab_width));
    let (label, line) = named.or_else(|| header().and_then(|before| Some((label_of(rope, before)?, before))))?;
    Some(Scope { label, kind: "block", line, end })
}

/// The lines around `line` that are indented less and less, going up;
/// what they begin goes at least to `line`.
fn blocks_at(rope: &Rope, line: usize, tab_width: usize) -> Vec<Scope> {
    let first = line.saturating_sub(REACH);
    let mut inside = (line..rope.line_count()).take(50).find_map(|at| indent_of(rope, at, tab_width)).unwrap_or(0);
    let own = can_fold(rope, line, tab_width).then(|| block(rope, (line, line), tab_width)).flatten();
    let mut scopes: Vec<Scope> = own.into_iter().collect();

    for above in (first..line).rev() {
        if inside == 0 {
            break;
        }

        if let Some(indent) = indent_of(rope, above, tab_width).filter(|indent| *indent < inside) {
            scopes.extend(block(rope, (above, line), tab_width));
            inside = indent;
        }
    }

    scopes.reverse();
    scopes
}

/// The outermost blocks among `lines`.
fn blocks_in(rope: &Rope, lines: Range<usize>, tab_width: usize) -> Vec<Scope> {
    let mut found = Vec::new();
    let mut line = lines.start;

    while line < lines.end {
        let fold = block_at(rope, line, tab_width);
        let end = fold.map_or(line, |fold| fold.last);
        found.extend(fold.and_then(|_| block(rope, (line, end), tab_width)));
        line = end + 1;
    }

    found
}

/// The headings of a Markdown text; `#` in a block of code is none.
fn headings(rope: &Rope) -> Vec<Scope> {
    let mut found: Vec<(usize, Scope)> = Vec::new();
    let mut code = false;
    let last = rope.line_count().saturating_sub(1);

    for line in 0..=last {
        // Most lines are told by their first characters.
        let start = rope.line_prefix(line, 8);
        let fence = start.trim_start();
        code ^= fence.starts_with("```") || fence.starts_with("~~~");
        let level = start.chars().take_while(|letter| *letter == '#').count();

        if code || !(1..=6).contains(&level) || !start[level..].starts_with(' ') {
            continue;
        }

        let label = rope.line_text(line)[level..].trim().trim_end_matches('#').trim().chars().take(LONGEST_LABEL).collect();
        found.push((level, Scope { label, kind: "heading", line, end: last }));
    }

    for index in 0..found.len() {
        let level = found[index].0;

        if let Some((_, next)) = found[index + 1..].iter().find(|(other, _)| *other <= level) {
            found[index].1.end = next.line - 1;
        }
    }

    found.into_iter().map(|(_, scope)| scope).collect()
}

/// Those of `scopes`, which come in order, that are in no other.
fn outermost<'a>(scopes: impl Iterator<Item = &'a Scope>) -> Vec<Scope> {
    let mut found: Vec<Scope> = Vec::new();

    for scope in scopes {
        if found.last().is_none_or(|last| scope.line > last.end) {
            found.push(scope.clone());
        }
    }

    found
}

/// Finds the scopes of one version of a document.
#[derive(Debug, Default)]
pub struct Outline {
    /// Those of a Markdown file, which takes reading all of it.
    headings: Vec<Scope>,
}

impl Outline {
    pub fn new(document: &Document) -> Self {
        let headings = if matches!(source(document), Some(Source::Headings)) { headings(document.rope()) } else { Vec::new() };
        Self { headings }
    }

    /// Whether the document has scopes to look for.
    pub fn covers(document: &Document) -> bool {
        source(document).is_some()
    }

    /// The scopes `line` is in, the outermost first; one that begins
    /// there is the last.
    pub fn around(&self, document: &Document, line: usize) -> Vec<Scope> {
        let rope = document.rope();

        match source(document) {
            Some(Source::Tree(tree)) => scopes_at(tree, rope, line).into_iter().map(Scope::from).collect(),
            Some(Source::Headings) => self.headings.iter().filter(|scope| (scope.line..=scope.end).contains(&line)).cloned().collect(),
            Some(Source::Indentation(tab_width)) => blocks_at(rope, line, tab_width),
            None => Vec::new(),
        }
    }

    /// The scopes directly inside `parent`, or the outermost ones.
    pub fn inside(&self, document: &Document, parent: Option<&Scope>) -> Vec<Scope> {
        let rope = document.rope();

        match source(document) {
            Some(Source::Tree(tree)) => {
                let parent = parent.map(|scope| NamedScope { kind: scope.kind, name: scope.label.clone(), row: scope.line, end_row: scope.end });
                scopes_in(tree, rope, parent.as_ref()).into_iter().map(Scope::from).collect()
            }
            Some(Source::Headings) => {
                let lines = parent.map_or(0..rope.line_count(), |parent| parent.line + 1..parent.end + 1);
                outermost(self.headings.iter().filter(|scope| lines.contains(&scope.line)))
            }
            Some(Source::Indentation(tab_width)) => {
                let end = |line| block_at(rope, line, tab_width).map_or(line, |fold| fold.last) + 1;
                blocks_in(rope, parent.map_or(0..rope.line_count(), |parent| parent.line + 1..end(parent.line)), tab_width)
            }
            None => Vec::new(),
        }
    }

    /// The scopes whose first lines are kept at the top of `view`,
    /// because they are above it while what is below them is still in it.
    pub fn pinned(&self, document: &Document, view: &View) -> Vec<Scope> {
        let rope = document.rope();
        let most = MOST_PINNED.min(view.visible_lines / 3);
        let mut kept = Vec::new();

        // Each line that is kept covers one more of those below it.
        for covered in 0..most {
            let top = view.walk(rope, view.top(), covered as isize).line;
            let mut around = self.around(document, top);
            // A scope that starts right there needs no line of its own.
            around.retain(|scope| scope.line < top || (scope.line == view.scroll_line && view.scroll_row > 0));
            around.dedup_by_key(|scope| scope.line);

            if around.len() <= covered {
                break;
            }

            around.truncate(covered + 1);
            kept = around;
        }

        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::DocumentConfig;
    use aide_syntax::{Grammar, GrammarSource};
    use std::sync::Arc;

    fn rust(text: &str) -> Document {
        let source = GrammarSource { name: "rust", language: tree_sitter_rust::LANGUAGE.into(), highlights_query: tree_sitter_rust::HIGHLIGHTS_QUERY };
        Document::new(text, DocumentConfig { grammar: Some(Arc::new(Grammar::new(source).unwrap())), ..Default::default() })
    }

    fn file(path: &str, text: &str) -> Document {
        Document::new(text, DocumentConfig { path: Some(path.into()), ..Default::default() })
    }

    fn labels(scopes: &[Scope]) -> Vec<&str> {
        scopes.iter().map(|scope| scope.label.as_str()).collect()
    }

    const RUST: &str =
        "mod outer {\n    impl<T> Show for Item<T> {\n        fn first(&self) {\n            if x {\n                y();\n            }\n        }\n\n        fn second() {}\n    }\n\n    struct Item;\n}\n";

    fn around(document: &Document, line: usize) -> Vec<Scope> {
        Outline::new(document).around(document, line)
    }

    fn inside(document: &Document, parent: Option<&Scope>) -> Vec<Scope> {
        Outline::new(document).inside(document, parent)
    }

    #[test]
    fn blocks_of_code_are_named_by_the_syntax_tree() {
        let document = rust(RUST);
        let scopes = around(&document, 4);
        assert_eq!(labels(&scopes), ["outer", "impl Show for Item<T>", "first"]);
        assert_eq!((scopes[2].line, scopes[2].end, scopes[2].kind), (2, 6, "function"));
        assert_eq!(labels(&inside(&document, None)), ["outer"]);
        assert_eq!(labels(&inside(&document, Some(&scopes[0]))), ["impl Show for Item<T>", "Item"]);
        assert_eq!(labels(&inside(&document, Some(&scopes[1]))), ["first", "second"]);
    }

    #[test]
    fn data_files_go_by_their_indentation() {
        let json =
            file("/w/a.json", "{\n  \"scripts\": {\n    \"build\": \"x\",\n    \"env\": {\n      \"a\": 1\n    }\n  },\n  \"files\": [\n    \"b\"\n  ]\n}\n");
        let scopes = around(&json, 4);
        assert_eq!(labels(&scopes), ["scripts", "env"], "a line with only a brace has no name");
        assert_eq!(labels(&inside(&json, Some(&scopes[0]))), ["env"]);
        let java = file("/w/A.java", "class A\n{\n    void run()\n    {\n        go();\n    }\n}\n");
        assert_eq!(labels(&around(&java, 4)), ["class A", "void run()"], "a brace alone belongs to the line before it");
        assert!(around(&file("/w/notes.txt", "a\n  b\n"), 1).is_empty());
    }

    #[test]
    fn markdown_goes_by_its_headings() {
        let text = "# Guide\n\ntext\n\n## Install\n\n```sh\n# not one\n```\n\n### Mac ###\n\nx\n\n## Use\n\ny\n";
        let guide = file("/w/README.md", text);
        assert_eq!(labels(&around(&guide, 12)), ["Guide", "Install", "Mac"]);
        assert_eq!(labels(&around(&guide, 15)), ["Guide", "Use"]);
        let title = inside(&guide, None);
        assert_eq!((labels(&title), labels(&inside(&guide, Some(&title[0])))), (vec!["Guide"], vec!["Install", "Use"]));
    }

    #[test]
    fn headers_above_the_view_are_pinned_while_their_block_is_in_it() {
        let document = rust(&format!("{RUST}{}", "// end\n".repeat(60)));
        let at = |top: usize| {
            let mut view = View { visible_lines: 30, ..View::default() };
            view.scroll_to(top, document.rope());
            Outline::new(&document).pinned(&document, &view).iter().map(|scope| scope.line).collect::<Vec<_>>()
        };
        assert_eq!((at(0), at(1)), (Vec::new(), vec![0, 1, 2]), "the lines that are kept cover the next headers");
        assert_eq!(at(5), [0, 1], "the first function ends under the lines that would be kept");
        assert_eq!(at(10), [0]);
        assert!(at(13).is_empty());
    }
}
