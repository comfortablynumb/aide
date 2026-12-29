//! Puts the blocks of a Markdown file into lines of a given width. Done
//! again only when the text, the width or the size of an image changed.

use super::links::{file_of, slug};
use super::shots::Shots;
use super::{Block, Inline, Leads, Style};
use aide_ui::{Font, TextMeasurer};
use std::ops::Range;

const BODY: f32 = 14.0;
const CODE: f32 = 13.0;
const INDENT: f32 = 22.0;
pub(crate) const CELL_PAD: f32 = 10.0;
const MAX_CELL: f32 = 320.0;
/// Room under an image.
const PICTURE_GAP: f32 = 8.0;

/// An image in a line: its file, and the size it is drawn in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shown {
    pub path: String,
    pub width: f32,
    pub height: f32,
}

/// A piece of one visual line.
#[derive(Debug)]
pub(crate) struct Piece {
    pub x: f32,
    pub text: String,
    pub font: Font,
    pub size: f32,
    pub style: Style,
    /// The number of the link it belongs to.
    pub link: Option<usize>,
    pub picture: Option<Shown>,
}

/// What is drawn behind or beside a visual line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Deco {
    None,
    Rule,
    /// The line under a first or second level heading.
    Underline,
    CodeBack,
    QuoteBar,
    /// A table row: the x of its column edges; the header is shaded.
    Row {
        edges: Vec<f32>,
        header: bool,
    },
}

/// How a line follows the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lead {
    /// It goes on with the same paragraph.
    Wrapped,
    /// The next entry, row or line of code.
    Next,
    /// Another block.
    Block,
}

impl Lead {
    /// What stands between the two lines in a text.
    pub fn gap(self) -> &'static str {
        match self {
            Lead::Wrapped => "",
            Lead::Next => "\n",
            Lead::Block => "\n\n",
        }
    }
}

/// One visual line of the view, `y` from the top of the document.
#[derive(Debug)]
pub(crate) struct Line {
    pub y: f32,
    pub height: f32,
    pub pieces: Vec<Piece>,
    pub deco: Deco,
    pub lead: Lead,
}

/// A whole file laid out.
#[derive(Debug, Default)]
pub(crate) struct Laid {
    pub lines: Vec<Line>,
    pub height: f32,
    /// What the links lead to.
    pub links: Vec<String>,
    /// The images, and from where to where each is drawn.
    pub pictures: Vec<(String, Range<f32>)>,
    /// The line of the file each block begins in, and where it is.
    blocks: Vec<(usize, f32)>,
    headings: Vec<(String, f32)>,
}

impl Laid {
    /// Where the heading with this name is.
    pub fn heading(&self, name: &str) -> Option<f32> {
        self.headings.iter().find(|(known, _)| known == name).map(|(_, y)| *y)
    }

    /// Where a line of the file is in the view.
    pub fn y_of(&self, line: f32) -> f32 {
        between(&self.blocks, line, |(line, y)| (*line as f32, *y))
    }

    /// The line of the file that is at `y`.
    pub fn line_at(&self, y: f32) -> f32 {
        between(&self.blocks, y, |(line, y)| (*y, *line as f32))
    }
}

/// What belongs to `at` on the way from one block to the next; `pair`
/// gives where a block is and what belongs to it.
fn between(blocks: &[(usize, f32)], at: f32, pair: impl Fn(&(usize, f32)) -> (f32, f32)) -> f32 {
    let next = blocks.partition_point(|block| pair(block).0 <= at);
    let Some((from, value)) = next.checked_sub(1).map(|index| pair(&blocks[index])) else {
        return 0.0;
    };
    let Some((to, end)) = blocks.get(next).map(&pair) else {
        return value;
    };
    value + (end - value) * (at - from) / (to - from).max(f32::EPSILON)
}

/// What a file is laid out with.
pub(super) struct Page<'a> {
    pub measurer: &'a dyn TextMeasurer,
    pub shots: &'a Shots,
    pub width: f32,
    /// The file and the project it is in, where images are looked for.
    pub path: &'a str,
    pub root: Option<&'a str>,
}

/// How the text of a block is set.
#[derive(Clone)]
struct Setting {
    size: f32,
    heading: bool,
    deco: Deco,
}

impl Setting {
    fn body(deco: Deco) -> Self {
        Self { size: BODY, heading: false, deco }
    }
}

/// The line being filled.
struct Filling {
    left: f32,
    x: f32,
    pieces: Vec<Piece>,
    setting: Setting,
    /// How the line after this one follows it.
    lead: Lead,
}

struct Layout<'a> {
    page: &'a Page<'a>,
    after_item: bool,
    y: f32,
    /// How the next line follows the one before.
    lead: Lead,
    laid: Laid,
}

fn font_of(style: Style, heading: bool) -> Font {
    match style {
        Style::Code => Font::Mono,
        Style::Bold => Font::UiBold,
        Style::Italic => Font::UiItalic,
        Style::Plain | Style::Link if heading => Font::UiBold,
        Style::Plain | Style::Link => Font::Ui,
    }
}

fn heading_size(level: usize) -> f32 {
    match level {
        1 => 26.0,
        2 => 21.0,
        3 => 17.0,
        _ => 15.0,
    }
}

fn plain_piece(x: f32, text: String, (font, size): (Font, f32)) -> Piece {
    Piece { x, text, font, size, style: Style::Plain, link: None, picture: None }
}

/// Lays a file out: its blocks with the lines they begin in.
pub(super) fn lay_out(blocks: &[(usize, Block)], page: &Page) -> Laid {
    let mut layout = Layout { page, after_item: false, y: 0.0, lead: Lead::Block, laid: Laid::default() };

    for (line, block) in blocks {
        layout.laid.blocks.push((*line, layout.y));
        layout.block(block);
    }

    layout.laid.height = layout.y;
    layout.laid
}

impl Layout<'_> {
    fn width_of(&self, text: &str, font: Font, size: f32) -> f32 {
        self.page.measurer.text_width(text, font, size)
    }

    fn add(&mut self, pieces: Vec<Piece>, height: f32, deco: Deco) {
        let tallest = pieces.iter().filter_map(|piece| piece.picture.as_ref()).map(|shown| shown.height + PICTURE_GAP).fold(height, f32::max);
        let drawn = pieces.iter().filter_map(|piece| piece.picture.as_ref()).map(|shown| (shown.path.clone(), self.y..self.y + tallest));
        self.laid.pictures.extend(drawn);
        self.laid.lines.push(Line { y: self.y, height: tallest, pieces, deco, lead: self.lead });
        self.lead = Lead::Next;
        self.y += tallest;
    }

    /// Notes where a run leads to; gives the number of the link.
    fn link_of(&mut self, run: &Inline) -> Option<usize> {
        let target = run.leads.target()?;
        self.laid.links.push(target.to_string());
        Some(self.laid.links.len() - 1)
    }

    /// The image of a run, as large as it fits. One that was not read yet
    /// has no size, so its description stands there.
    fn picture_of(&mut self, run: &Inline, room: f32) -> Option<Shown> {
        let Leads::Picture { source, width: asked, .. } = &run.leads else {
            return None;
        };
        let path = file_of(source, self.page.path, self.page.root)?;
        let Some((width, height)) = self.page.shots.size(&path) else {
            // Its place decides when it is read.
            self.laid.pictures.push((path, self.y..self.y));
            return None;
        };
        // As wide as the text asks, or as the image is.
        let wanted = asked.map_or(width as f32, |asked| asked as f32);
        let scale = wanted.min(room) / width as f32;
        Some(Shown { path, width: (width as f32 * scale).round(), height: (height as f32 * scale).round() })
    }

    /// Wraps `text` between `left` and the right edge, word by word.
    fn wrap(&mut self, text: &[Inline], left: f32, setting: Setting) {
        let mut line = Filling { left, x: left, pieces: Vec::new(), setting, lead: self.lead };

        for run in text {
            let link = self.link_of(run);

            match self.picture_of(run, self.page.width - left) {
                Some(shown) => {
                    self.make_room(&mut line, shown.width);
                    let (x, width) = (line.x, shown.width);
                    line.pieces.push(Piece { link, picture: Some(shown), ..plain_piece(x, String::new(), (Font::Ui, BODY)) });
                    line.x += width;
                }
                None => self.words(run, link, &mut line),
            }
        }

        self.end_line(&mut line);
    }

    fn words(&mut self, run: &Inline, link: Option<usize>, line: &mut Filling) {
        let size = line.setting.size - if run.style == Style::Code { 1.0 } else { 0.0 };
        let font = font_of(run.style, line.setting.heading);

        for word in run.text.split_inclusive(' ') {
            let bare = word.trim_end();
            let needed = self.width_of(bare, font, size);
            self.make_room(line, needed);
            let width = if bare.len() == word.len() { needed } else { self.width_of(word, font, size) };
            line.pieces.push(Piece { style: run.style, link, ..plain_piece(line.x, word.to_string(), (font, size)) });
            line.x += width;
        }
    }

    /// Begins another line when `width` does not fit into this one.
    fn make_room(&mut self, line: &mut Filling, width: f32) {
        if line.x + width > self.page.width && line.x > line.left {
            self.end_line(line);
        }
    }

    fn end_line(&mut self, line: &mut Filling) {
        self.lead = std::mem::replace(&mut line.lead, Lead::Wrapped);
        self.add(std::mem::take(&mut line.pieces), (line.setting.size * 1.55).round(), line.setting.deco.clone());
        line.x = line.left;
    }

    /// The pieces of a table cell from `x` on, on one line, and their
    /// width; the cells of the header are bold.
    fn cell(&mut self, text: &str, x: f32, header: bool) -> (Vec<Piece>, f32) {
        let mut pieces = Vec::new();
        let mut width = 0.0;

        for run in super::inlines(text) {
            let (font, size) = (font_of(run.style, header), if run.style == Style::Code { BODY - 1.0 } else { BODY });
            let run_width = self.width_of(&run.text, font, size);
            let link = self.link_of(&run);
            pieces.push(Piece { style: run.style, link, ..plain_piece(x + width, run.text, (font, size)) });
            width += run_width;
        }

        (pieces, width)
    }

    fn table(&mut self, rows: &[Vec<String>]) {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0.0_f32; columns];
        let mut cells: Vec<Vec<Vec<Piece>>> = Vec::new();

        for (index, row) in rows.iter().enumerate() {
            let laid: Vec<(Vec<Piece>, f32)> = row.iter().map(|cell| self.cell(cell, 0.0, index == 0)).collect();
            laid.iter().zip(&mut widths).for_each(|((_, width), widest)| *widest = widest.max(width.min(MAX_CELL)));
            cells.push(laid.into_iter().map(|(pieces, _)| pieces).collect());
        }

        let mut edges = vec![0.0];

        for width in &widths {
            edges.push(edges[edges.len() - 1] + width + CELL_PAD * 2.0);
        }

        for (index, row) in cells.into_iter().enumerate() {
            let moved = |(column, pieces): (usize, Vec<Piece>)| {
                let left = edges[column] + CELL_PAD;
                pieces.into_iter().map(move |piece| Piece { x: piece.x + left, ..piece })
            };
            let pieces = row.into_iter().enumerate().flat_map(moved).collect();
            self.add(pieces, 30.0, Deco::Row { edges: edges.clone(), header: index == 0 });
        }
    }

    /// Notes the name of a heading; the second of the same name gets a
    /// number.
    fn name_heading(&mut self, text: &[Inline]) {
        let name = slug(&text.iter().map(|run| run.text.as_str()).collect::<String>());
        let same =
            |known: &str| known.strip_prefix(&name).is_some_and(|rest| rest.is_empty() || rest.strip_prefix('-').is_some_and(|n| n.parse::<usize>().is_ok()));
        let count = self.laid.headings.iter().filter(|(known, _)| same(known)).count();
        self.laid.headings.push((if count == 0 { name } else { format!("{name}-{count}") }, self.y));
    }

    fn block(&mut self, block: &Block) {
        let item = matches!(block, Block::Item { .. });
        // What follows a list stands as far away as after a paragraph.
        self.y += if self.after_item && !item { 8.0 } else { 0.0 };
        self.lead = if self.after_item && item { Lead::Next } else { Lead::Block };
        self.after_item = item;

        match block {
            Block::Heading { level, text } => {
                self.y += if self.laid.lines.is_empty() { 0.0 } else { 10.0 };
                self.name_heading(text);
                self.wrap(text, 0.0, Setting { size: heading_size(*level), heading: true, deco: Deco::None });

                if *level <= 2 {
                    self.add(Vec::new(), 8.0, Deco::Underline);
                }
            }
            Block::Paragraph(text) => self.wrap(text, 0.0, Setting::body(Deco::None)),
            Block::Item { depth, marker, text } => {
                let left = INDENT * (*depth as f32 + 1.0);
                let before = self.laid.lines.len();
                self.wrap(text, left + 6.0, Setting::body(Deco::None));
                let x = left - self.width_of(marker, Font::Ui, BODY) - 2.0;
                self.laid.lines[before].pieces.insert(0, plain_piece(x.max(0.0), format!("{marker} "), (Font::Ui, BODY)));
                // Entries of a list stand closer than paragraphs.
                self.y -= 8.0;
            }
            Block::Quote(text) => self.wrap(text, 16.0, Setting::body(Deco::QuoteBar)),
            Block::Rule => self.add(Vec::new(), 12.0, Deco::Rule),
            Block::Code(code) => {
                for text in code {
                    self.add(vec![plain_piece(12.0, text.replace('\t', "    "), (Font::Mono, CODE))], 20.0, Deco::CodeBack);
                }
            }
            Block::Table(rows) => self.table(rows),
        }

        self.y += 12.0;
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse_lines;
    use super::*;
    use aide_ui::FixedMeasurer;

    fn laid(source: &str) -> Laid {
        let page = Page { measurer: &FixedMeasurer, shots: &Shots::default(), width: 400.0, path: "/w/a.md", root: Some("/w") };
        lay_out(&parse_lines(source), &page)
    }

    #[test]
    fn lines_of_the_file_and_of_the_view_find_each_other() {
        let laid = laid("# One\n\ntext\n\n\n# One\n\nlast");
        assert_eq!(laid.blocks.iter().map(|(line, _)| *line).collect::<Vec<_>>(), [0, 2, 5, 7]);
        let second = laid.y_of(5.0);
        assert!(second > laid.y_of(2.0) && laid.y_of(99.0) == laid.y_of(7.0));
        assert!((laid.line_at(second) - 5.0).abs() < 0.01 && (laid.line_at(laid.y_of(3.0)) - 3.0).abs() < 0.01);
        assert_eq!((laid.heading("one"), laid.heading("two")), (Some(0.0), None));
        assert!(laid.heading("one-1").is_some_and(|y| y >= second), "the second one of a name has a number");
    }

    #[test]
    fn an_image_asks_for_its_file_and_every_link_is_known() {
        let laid = laid("[a](b.md) ![pic](img/x.png)\n\n| [c](d) |\n|---|\n");
        assert_eq!(laid.links, ["b.md", "img/x.png", "d"]);
        assert_eq!(laid.pictures.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>(), ["/w/img/x.png"]);
    }
}
