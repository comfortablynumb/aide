//! Markdown as blocks to draw (the rendered view of a `.md` file), and
//! which files show that view instead of their text.

pub(crate) mod layout;
mod links;
mod select;
mod shots;
mod view;

pub use view::{MarkdownView, Previews};
pub(crate) use view::{MARGIN, MAX_WIDTH};

/// How a run of text inside a block is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Plain,
    Bold,
    Italic,
    Code,
    Link,
}

/// Where a run leads when it is clicked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Leads {
    #[default]
    Nowhere,
    Link(String),
    /// An image, which can be a link too.
    Picture {
        source: String,
        link: Option<String>,
        /// The width the text asks for.
        width: Option<u32>,
    },
}

impl Leads {
    /// What a click opens; an image that is no link opens itself.
    pub fn target(&self) -> Option<&str> {
        match self {
            Leads::Nowhere => None,
            Leads::Link(target) => Some(target),
            Leads::Picture { source, link, .. } => Some(link.as_ref().unwrap_or(source)),
        }
    }
}

/// A run of text with one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub style: Style,
    pub leads: Leads,
}

impl Inline {
    fn new(text: impl Into<String>, style: Style) -> Self {
        Self { text: text.into(), style, leads: Leads::Nowhere }
    }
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

/// The end of the run that `mark` opens at the start of `text`: the
/// index of its closing mark.
fn closing(text: &str, mark: &str) -> Option<usize> {
    text[mark.len()..].find(mark).filter(|length| *length > 0).map(|length| length + mark.len())
}

/// `[label](target)` at the start of `text`: the label, the target
/// without its title, and how many bytes the whole link takes.
fn link(text: &str) -> Option<(&str, &str, usize)> {
    let close = text.find("](")?;
    let end = close + text[close..].find(')')?;
    let target = text[close + 2..end].split_whitespace().next().unwrap_or_default();
    (text.starts_with('[') && !text[1..close].contains('[')).then(|| (&text[1..close], target.trim_matches(['<', '>']), end + 1))
}

/// `![label](source)`, or such an image as a link: `[![label](source)](target)`.
fn picture(text: &str) -> Option<(Inline, usize)> {
    let linked = text.starts_with("[![");
    let start = if linked { 2 } else { 1 };
    let (label, source, length) = link(&text[start..])?;
    let mut end = start + length;
    let mut target = None;

    if linked {
        let rest = text[end..].strip_prefix("](")?;
        let close = rest.find(')')?;
        target = rest[..close].split_whitespace().next().map(str::to_string);
        end += close + 3;
    }

    let leads = Leads::Picture { source: source.to_string(), link: target, width: None };
    Some((Inline { leads, ..Inline::new(format!("[image: {label}]"), Style::Italic) }, end))
}

/// The value of an attribute in an HTML tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let rest = tag.split_once(&format!(" {name}="))?.1;
    let quote = rest.chars().next().filter(|quote| matches!(quote, '"' | '\''))?;
    rest[1..].split(quote).next()
}

/// `<img src="logo.png" alt="Logo" width="96">`, which files use for the
/// size that Markdown has no way to give.
fn image_tag(text: &str) -> Option<(Inline, usize)> {
    let end = text.find('>')? + 1;
    let tag = &text[..end];
    let width = attribute(tag, "width").and_then(|width| width.trim_end_matches("px").parse().ok()).filter(|width| *width > 0);
    let leads = Leads::Picture { source: attribute(tag, "src")?.to_string(), link: None, width };
    Some((Inline { leads, ..Inline::new(format!("[image: {}]", attribute(tag, "alt").unwrap_or_default()), Style::Italic) }, end))
}

/// An address written as it is, or between `<` and `>`.
fn address(text: &str) -> Option<(Inline, usize)> {
    let bare = text.strip_prefix('<').unwrap_or(text);
    let framed = bare.len() < text.len();

    if !(bare.starts_with("https://") || bare.starts_with("http://")) {
        return None;
    }

    let end = bare.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '|' | '"' | '`')).unwrap_or(bare.len());

    if framed && !bare[end..].starts_with('>') {
        return None;
    }

    // A full stop or a bracket after an address is not part of it.
    let shown = if framed { &bare[..end] } else { bare[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '*', '_', '\'']) };
    let run = Inline { leads: Leads::Link(shown.to_string()), ..Inline::new(shown, Style::Link) };
    Some((run, shown.len() + if framed { 2 } else { 0 }))
}

/// The styled run that starts `text`, when a mark opens one, and its
/// length in bytes.
fn styled_run(text: &str) -> Option<(Inline, usize)> {
    let run = |mark: &str, style: Style| closing(text, mark).map(|end| (Inline::new(&text[mark.len()..end], style), end + mark.len()));

    match text.chars().next()? {
        '`' => run("`", Style::Code),
        '*' if text.starts_with("**") => run("**", Style::Bold),
        '_' if text.starts_with("__") => run("__", Style::Bold),
        '*' | '_' if !text[1..].starts_with(' ') => run(&text[..1], Style::Italic),
        '!' if text.starts_with("![") => picture(text),
        '[' if text.starts_with("[![") => picture(text),
        '[' => link(text).map(|(label, target, length)| (Inline { leads: Leads::Link(target.to_string()), ..Inline::new(label, Style::Link) }, length)),
        '<' if text.starts_with("<img ") => image_tag(text),
        '<' | 'h' => address(text),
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
        // An underscore inside a word (`snake_case`) is a letter, and no
        // address begins there.
        let inside_word = text[at..].starts_with(['_', 'h']) && text[..at].chars().next_back().is_some_and(char::is_alphanumeric);

        if let Some((run, length)) = styled_run(&text[at..]).filter(|_| !inside_word) {
            runs.extend((!plain.is_empty()).then(|| Inline::new(std::mem::take(&mut plain), Style::Plain)));
            runs.push(run);
            at += length;
            continue;
        }

        let c = text[at..].chars().next().unwrap_or(' ');
        plain.push(c);
        at += c.len_utf8();
    }

    runs.extend((!plain.is_empty()).then(|| Inline::new(plain, Style::Plain)));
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
    /// The blocks, each with the line it begins in.
    blocks: Vec<(usize, Block)>,
    /// The line being read, and the one the open block began in.
    at: usize,
    began: usize,
    paragraph: String,
    code: Option<Vec<String>>,
}

impl Reader {
    fn end_paragraph(&mut self) {
        if !self.paragraph.is_empty() {
            let text = std::mem::take(&mut self.paragraph);
            self.blocks.push((self.began, Block::Paragraph(inlines(&text))));
        }
    }

    fn push(&mut self, block: Block) {
        self.end_paragraph();
        let line = if matches!(block, Block::Code(_)) { self.began } else { self.at };

        match (self.blocks.last_mut().map(|(_, block)| block), block) {
            (Some(Block::Table(rows)), Block::Table(more)) => rows.extend(more),
            (Some(Block::Quote(text)), Block::Quote(more)) => {
                text.push(Inline::new(" ", Style::Plain));
                text.extend(more);
            }
            (_, block) => self.blocks.push((line, block)),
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
                    self.began = if self.paragraph.is_empty() { self.at } else { self.began };
                    self.paragraph.extend((!self.paragraph.is_empty()).then_some(' '));
                    self.paragraph.push_str(trimmed);
                }
            },
        }
    }
}

/// Reads Markdown into the blocks of its rendered view.
#[cfg(test)]
fn parse(source: &str) -> Vec<Block> {
    parse_lines(source).into_iter().map(|(_, block)| block).collect()
}

/// Reads Markdown into the blocks of its rendered view, each with the
/// line of the file it begins in.
fn parse_lines(source: &str) -> Vec<(usize, Block)> {
    let mut reader = Reader::default();

    for (at, line) in source.lines().enumerate() {
        reader.at = at;
        let fence = line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~");

        match (fence, reader.code.take()) {
            (true, Some(code)) => reader.push(Block::Code(code)),
            (true, None) => {
                reader.end_paragraph();
                reader.began = at;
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
    reader.blocks.retain(|(_, block)| !matches!(block, Block::Table(rows) if rows.is_empty()));
    reader.blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ide::Ide;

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
    fn links_and_images_know_where_they_lead() {
        let leads =
            |text: &str| inlines(text).into_iter().filter_map(|run| run.leads.target().map(|target| (run.text, target.to_string()))).collect::<Vec<_>>();
        let pair = |text: &str, target: &str| (text.to_string(), target.to_string());
        assert_eq!(leads("[a](b.md \"Title\") ![c](d.png)"), [pair("a", "b.md"), pair("[image: c]", "d.png")]);
        assert_eq!(leads("[![CI](ci.png)](https://x.y/z) after"), [pair("[image: CI]", "https://x.y/z")]);
        assert_eq!(
            leads("See https://a.b/c_d, <http://e.f> or (https://g.h/)."),
            [pair("https://a.b/c_d", "https://a.b/c_d"), pair("http://e.f", "http://e.f"), pair("https://g.h/", "https://g.h/")]
        );
        assert_eq!(leads("a <b> [![x](y)] xhttps://z here"), [pair("[image: x]", "y")]);
        assert_eq!(parse_lines("a\nb\n\n```\nc\n```\nd").into_iter().map(|(line, _)| line).collect::<Vec<_>>(), [0, 3, 6]);
    }

    #[test]
    fn an_image_tag_is_an_image() {
        let logo = Leads::Picture { source: "a.png".into(), link: None, width: Some(96) };
        let text = r#"<img src="a.png" alt='Logo' width="96"> x"#;
        assert_eq!(inlines(text)[0], Inline { leads: logo, ..Inline::new("[image: Logo]", Style::Italic) });
        assert_eq!(inlines("<img alt='none'>").len(), 1);
    }

    #[test]
    fn lines_become_blocks() {
        let source = "# Title #\n\nOne\ntwo.\n\n- a\n  - [x] done\n1. first\n\n> said\n> twice\n\n---\n```rust\nfn a() {}\n\n# not a heading\n```\n| A | B |\n|---|:-:|\n| 1 | 2 |\n\n#hashtag";
        let plain = |text: &str| vec![Inline::new(text, Style::Plain)];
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
