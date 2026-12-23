//! Markdown as blocks to draw (the rendered view of a `.md` file), and
//! which files show that view instead of their text.

use crate::ide::Ide;
use crate::tabs::DocId;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

/// How a run of text inside a block is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Plain,
    Bold,
    Italic,
    Code,
    Link,
}

/// A run of text with one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub style: Style,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: usize,
        text: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    /// An entry of a list: how deep it is nested and what stands before it.
    Item {
        depth: usize,
        marker: String,
        text: Vec<Inline>,
    },
    Quote(Vec<Inline>),
    Code(Vec<String>),
    Rule,
    /// Rows of cells; the first row is the header.
    Table(Vec<Vec<String>>),
}

/// The rendered views: which documents show one, and how far each is
/// scrolled.
#[derive(Debug, Default)]
pub struct Previews {
    pub shown: BTreeSet<DocId>,
    pub scroll: BTreeMap<DocId, f32>,
    /// How far the view drawn last can be scrolled.
    pub max_scroll: Cell<f32>,
}

/// The end of the run that `mark` opens at the start of `text`: the
/// index of its closing mark.
fn closing(text: &str, mark: &str) -> Option<usize> {
    text[mark.len()..].find(mark).filter(|length| *length > 0).map(|length| length + mark.len())
}

/// `[label](target)` or `![label](target)` at the start of `text`: the
/// label and how many bytes the whole link takes.
fn link(text: &str) -> Option<(&str, usize)> {
    let start = if text.starts_with('!') { 2 } else { 1 };
    let close = text.find("](")?;
    let end = close + text[close..].find(')')?;
    (text[start - 1..].starts_with('[') && !text[start..close].contains('[')).then(|| (&text[start..close], end + 1))
}

/// The styled run that starts `text`, when a mark opens one, and its
/// length in bytes.
fn styled_run(text: &str) -> Option<(Inline, usize)> {
    let run = |mark: &str, style: Style| closing(text, mark).map(|end| (Inline { text: text[mark.len()..end].to_string(), style }, end + mark.len()));

    match text.chars().next()? {
        '`' => run("`", Style::Code),
        '*' if text.starts_with("**") => run("**", Style::Bold),
        '_' if text.starts_with("__") => run("__", Style::Bold),
        '*' | '_' if !text[1..].starts_with(' ') => run(&text[..1], Style::Italic),
        '!' if text.starts_with("![") => link(text).map(|(label, length)| (Inline { text: format!("[image: {label}]"), style: Style::Italic }, length)),
        '[' => link(text).map(|(label, length)| (Inline { text: label.to_string(), style: Style::Link }, length)),
        _ => None,
    }
}

/// Splits `text` into runs: bold, italics, code and links apart from
/// the plain text around them.
pub fn inlines(text: &str) -> Vec<Inline> {
    let mut runs = Vec::new();
    let mut plain = String::new();
    let mut at = 0;

    while at < text.len() {
        // An underscore inside a word (`snake_case`) is a letter.
        let inside_word = text[at..].starts_with('_') && text[..at].chars().next_back().is_some_and(char::is_alphanumeric);

        if let Some((run, length)) = styled_run(&text[at..]).filter(|_| !inside_word) {
            runs.extend((!plain.is_empty()).then(|| Inline { text: std::mem::take(&mut plain), style: Style::Plain }));
            runs.push(run);
            at += length;
            continue;
        }

        let c = text[at..].chars().next().unwrap_or(' ');
        plain.push(c);
        at += c.len_utf8();
    }

    runs.extend((!plain.is_empty()).then_some(Inline { text: plain, style: Style::Plain }));
    runs
}

/// The marker and the text of a list entry: `- x`, `* x`, `1. x`, and
/// the boxes of a task list.
fn list_item(line: &str) -> Option<(String, &str)> {
    let (first, rest) = line.split_once(' ')?;
    let numbered = first.len() > 1 && first.ends_with(['.', ')']) && first[..first.len() - 1].chars().all(|c| c.is_ascii_digit());
    let marker = match first {
        "-" | "*" | "+" => "\u{2022}".to_string(),
        _ if numbered => format!("{}.", &first[..first.len() - 1]),
        _ => return None,
    };
    let rest = rest.trim_start();

    match rest.get(..3) {
        Some("[ ]") => Some(("[ ]".to_string(), rest[3..].trim_start())),
        Some("[x]" | "[X]") => Some(("[x]".to_string(), rest[3..].trim_start())),
        _ => Some((marker, rest)),
    }
}

fn is_rule(line: &str) -> bool {
    let marks: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3 && matches!(marks[0], '-' | '*' | '_') && marks.iter().all(|c| *c == marks[0])
}

/// The cells of a table row; `None` for the row of dashes under the
/// header.
fn table_row(line: &str) -> Option<Vec<String>> {
    let cells: Vec<String> = line.trim().trim_matches('|').split('|').map(|cell| cell.trim().to_string()).collect();
    let dashes = cells.iter().all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':' | ' ')));
    (!dashes).then_some(cells)
}

/// What is being collected while the lines are read.
#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    paragraph: String,
    code: Option<Vec<String>>,
}

impl Reader {
    fn end_paragraph(&mut self) {
        if !self.paragraph.is_empty() {
            let text = std::mem::take(&mut self.paragraph);
            self.blocks.push(Block::Paragraph(inlines(&text)));
        }
    }

    fn push(&mut self, block: Block) {
        self.end_paragraph();

        match (self.blocks.last_mut(), block) {
            (Some(Block::Table(rows)), Block::Table(more)) => rows.extend(more),
            (Some(Block::Quote(text)), Block::Quote(more)) => {
                text.push(Inline { text: " ".to_string(), style: Style::Plain });
                text.extend(more);
            }
            (_, block) => self.blocks.push(block),
        }
    }

    /// A line outside a code block.
    fn line(&mut self, line: &str) {
        let trimmed = line.trim_start();
        let depth = (line.len() - trimmed.len()) / 2;
        let level = trimmed.chars().take_while(|c| *c == '#').count();

        match trimmed {
            "" => self.end_paragraph(),
            _ if (1..=6).contains(&level) && trimmed[level..].starts_with(' ') => {
                self.push(Block::Heading { level, text: inlines(trimmed[level..].trim().trim_end_matches('#').trim_end()) });
            }
            _ if is_rule(trimmed) => self.push(Block::Rule),
            _ if trimmed.starts_with('>') => self.push(Block::Quote(inlines(trimmed[1..].trim()))),
            _ if trimmed.starts_with('|') => self.push(Block::Table(table_row(trimmed).into_iter().collect())),
            _ => match list_item(trimmed) {
                Some((marker, text)) => self.push(Block::Item { depth, marker, text: inlines(text) }),
                None => {
                    self.paragraph.extend((!self.paragraph.is_empty()).then_some(' '));
                    self.paragraph.push_str(trimmed);
                }
            },
        }
    }
}

/// Reads Markdown into the blocks of its rendered view.
pub fn parse(source: &str) -> Vec<Block> {
    let mut reader = Reader::default();

    for line in source.lines() {
        let fence = line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~");

        match (fence, reader.code.take()) {
            (true, Some(code)) => reader.push(Block::Code(code)),
            (true, None) => {
                reader.end_paragraph();
                reader.code = Some(Vec::new());
            }
            (false, Some(mut code)) => {
                code.push(line.to_string());
                reader.code = Some(code);
            }
            (false, None) => reader.line(line),
        }
    }

    // A block of code that the file ends in.
    if let Some(code) = reader.code.take() {
        reader.push(Block::Code(code));
    }

    reader.end_paragraph();
    reader.blocks.retain(|block| !matches!(block, Block::Table(rows) if rows.is_empty()));
    reader.blocks
}

/// Whether `path` is a Markdown file.
pub(crate) fn is_markdown(path: &str) -> bool {
    matches!(aide_workspace::extension_of(path).as_str(), "md" | "markdown" | "mdown")
}

impl Ide {
    /// The active document, when it is a Markdown file.
    fn active_markdown(&self) -> Option<DocId> {
        let tab = self.editors.tabs.get(self.editors.active?)?;
        let path = self.editors.document(self.editors.active?)?.path.as_deref()?;
        is_markdown(path).then_some(tab.doc)
    }

    /// Whether the active tab is a Markdown file, which has the button
    /// that switches between its text and its rendered view.
    pub(crate) fn has_markdown_view(&self) -> bool {
        self.active_markdown().is_some()
    }

    /// The document whose rendered view is on screen in place of its text.
    pub(crate) fn markdown_previewed(&self) -> Option<DocId> {
        self.active_markdown().filter(|doc| self.editors.previews.shown.contains(doc) && !self.editors_covered())
    }

    /// Switches the active Markdown file between text and rendered view.
    pub fn toggle_markdown_preview(&mut self) -> Result<bool, String> {
        let doc = self.active_markdown().ok_or("the active file is not a Markdown file")?;
        let shown = !self.editors.previews.shown.remove(&doc) && self.editors.previews.shown.insert(doc);
        self.dismiss_assist();
        self.set_status(if shown { "Rendered view (Escape or the Source button returns to the text)" } else { "Showing the text" });
        self.request_redraw();
        Ok(shown)
    }

    /// Scrolls the rendered view by `pixels`.
    pub(crate) fn scroll_markdown(&mut self, pixels: f32) {
        if let Some(doc) = self.markdown_previewed() {
            let scroll = self.editors.previews.scroll.entry(doc).or_default();
            *scroll = (*scroll + pixels).clamp(0.0, self.editors.previews.max_scroll.get());
            self.request_redraw();
        }
    }

    /// Keys of the rendered view, which has no caret: they scroll it,
    /// and Escape returns to the text. Typing does nothing there.
    pub(crate) fn markdown_key(&mut self, press: &aide_ui::KeyPress) -> bool {
        use aide_ui::Key;

        if self.markdown_previewed().is_none() || self.focus != crate::ide::Focus::Editor {
            return false;
        }

        let (line, page) = (40.0, self.geometry.editor_area.h * 0.9);

        match press.key {
            Key::Escape => drop(self.toggle_markdown_preview()),
            Key::Up => self.scroll_markdown(-line),
            Key::Down => self.scroll_markdown(line),
            Key::PageUp => self.scroll_markdown(-page),
            Key::PageDown | Key::Space => self.scroll_markdown(page),
            Key::Home => self.scroll_markdown(f32::MIN),
            Key::End => self.scroll_markdown(f32::MAX),
            // Shortcuts still work; plain typing has nowhere to go.
            _ => return !press.modifiers.is_command() && !matches!(press.key, Key::F(_)),
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_markdown_file_switches_to_its_rendered_view_and_back() {
        use crate::services::test_services;
        use aide_ui::{Key, KeyPress, Modifiers};
        use aide_workspace::MemoryFs;
        let text = format!("# Guide\n\nSome **bold** text.\n\n{}", "- item\n".repeat(200));
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/README.md", &text).with_file("/w/a.rs", "fn a() {}\n")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.rs").unwrap();
        assert!(!ide.has_markdown_view() && ide.toggle_markdown_preview().is_err());
        ide.open_file("/w/README.md").unwrap();
        ide.paint();
        let has = |ide: &Ide, role: &str, label: &str| ide.scene.nodes.iter().any(|node| node.role == role && node.label == label);
        assert!(has(&ide, "button", "Preview") && has(&ide, "editor", "/w/README.md"));

        assert_eq!(ide.run_command("markdown.toggle_preview", serde_json::Value::Null).unwrap(), serde_json::json!({ "rendered": true }));
        ide.paint();
        assert!(has(&ide, "button", "Source") && !has(&ide, "editor", "/w/README.md"));
        assert!(ide.scene.texts.iter().any(|text| text.font == aide_ui::Font::UiBold && text.spans[0].text.starts_with("Guide")));
        let key = |key: Key| KeyPress { key, modifiers: Modifiers::NONE, text: None };
        ide.handle_input(aide_ui::InputEvent::Key(key(Key::PageDown)));
        ide.handle_input(aide_ui::InputEvent::Key(KeyPress { text: Some("x".into()), ..key(Key::Char('x')) }));
        let doc = ide.markdown_previewed().unwrap();
        assert!(ide.editors.previews.scroll[&doc] > 0.0, "keys scroll the view");
        assert_eq!(ide.editors.active_document().unwrap().rope().to_string(), text, "typing leaves the file alone");
        ide.handle_input(aide_ui::InputEvent::Key(key(Key::End)));
        assert_eq!(ide.editors.previews.scroll[&doc], ide.editors.previews.max_scroll.get());

        ide.handle_input(aide_ui::InputEvent::Key(key(Key::Escape)));
        assert!(ide.markdown_previewed().is_none() && ide.has_markdown_view());
    }

    fn runs(text: &str) -> Vec<(String, Style)> {
        inlines(text).into_iter().map(|run| (run.text, run.style)).collect()
    }

    #[test]
    fn text_is_split_into_styled_runs() {
        let expected = [
            ("A ".to_string(), Style::Plain),
            ("bold".to_string(), Style::Bold),
            (" and ".to_string(), Style::Plain),
            ("slanted".to_string(), Style::Italic),
            (" word, ".to_string(), Style::Plain),
            ("code_here".to_string(), Style::Code),
            (", a ".to_string(), Style::Plain),
            ("link".to_string(), Style::Link),
            (" and snake_case_name * alone.".to_string(), Style::Plain),
        ];
        assert_eq!(runs("A **bold** and *slanted* word, `code_here`, a [link](http://x) and snake_case_name * alone."), expected);
        assert_eq!(
            runs("![logo](a.png) __b__"),
            [("[image: logo]".to_string(), Style::Italic), (" ".to_string(), Style::Plain), ("b".to_string(), Style::Bold)]
        );
        assert_eq!(runs("a ** b [x] `open"), [("a ** b [x] `open".to_string(), Style::Plain)]);
    }

    #[test]
    fn lines_become_blocks() {
        let source = "# Title #\n\nOne\ntwo.\n\n- a\n  - [x] done\n1. first\n\n> said\n> twice\n\n---\n```rust\nfn a() {}\n\n# not a heading\n```\n| A | B |\n|---|:-:|\n| 1 | 2 |\n\n#hashtag";
        let plain = |text: &str| vec![Inline { text: text.to_string(), style: Style::Plain }];
        let expected = vec![
            Block::Heading { level: 1, text: plain("Title") },
            Block::Paragraph(plain("One two.")),
            Block::Item { depth: 0, marker: "\u{2022}".into(), text: plain("a") },
            Block::Item { depth: 1, marker: "[x]".into(), text: plain("done") },
            Block::Item { depth: 0, marker: "1.".into(), text: plain("first") },
            Block::Quote([plain("said"), plain(" "), plain("twice")].concat()),
            Block::Rule,
            Block::Code(vec!["fn a() {}".into(), String::new(), "# not a heading".into()]),
            Block::Table(vec![vec!["A".into(), "B".into()], vec!["1".into(), "2".into()]]),
            Block::Paragraph(plain("#hashtag")),
        ];
        assert_eq!(parse(source), expected);
        assert_eq!(parse("```\nopen to the end"), [Block::Code(vec!["open to the end".into()])]);
    }
}
