//! The rendered view of a Markdown file: headings, paragraphs, lists,
//! quotes, code and tables, wrapped to the width of the editor area.

use super::painter::Painter;
use crate::ide::Ide;
use crate::markdown::{parse, Block, Inline, Style};
use crate::target::Target;
use aide_ui::{Color, DrawTextSpec, Font, Point, Rect};

const MARGIN: f32 = 28.0;
/// The text is kept to a width that reads well.
const MAX_WIDTH: f32 = 860.0;
const BODY: f32 = 14.0;
const CODE: f32 = 13.0;
const INDENT: f32 = 22.0;
const CELL_PAD: f32 = 10.0;
const MAX_CELL: f32 = 320.0;

/// A piece of one visual line.
struct Piece {
    x: f32,
    text: String,
    font: Font,
    size: f32,
    style: Style,
}

/// What is drawn behind or beside a visual line.
#[derive(Clone, PartialEq)]
enum Deco {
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

/// One visual line of the view, `y` from the top of the document.
struct Line {
    y: f32,
    height: f32,
    pieces: Vec<Piece>,
    deco: Deco,
}

/// Where lines are added while the blocks are laid out.
struct Layout<'a, 'b> {
    painter: &'a Painter<'b>,
    width: f32,
    y: f32,
    lines: Vec<Line>,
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

impl Layout<'_, '_> {
    fn width_of(&self, text: &str, font: Font, size: f32) -> f32 {
        self.painter.measurer.text_width(text, font, size)
    }

    fn add(&mut self, pieces: Vec<Piece>, height: f32, deco: Deco) {
        self.lines.push(Line { y: self.y, height, pieces, deco });
        self.y += height;
    }

    /// Wraps `text` between `left` and the right edge, word by word;
    /// `heading` gives the size and makes plain text bold.
    fn wrap(&mut self, text: &[Inline], left: f32, (size, heading, deco): (f32, bool, Deco)) {
        let height = (size * 1.55).round();
        let mut pieces: Vec<Piece> = Vec::new();
        let mut x = left;

        for run in text {
            let (font, size) = (font_of(run.style, heading), if run.style == Style::Code { size - 1.0 } else { size });

            for word in run.text.split_inclusive(' ') {
                let width = self.width_of(word, font, size);

                if x + self.width_of(word.trim_end(), font, size) > self.width && x > left {
                    self.add(std::mem::take(&mut pieces), height, deco.clone());
                    x = left;
                }

                pieces.push(Piece { x, text: word.to_string(), font, size, style: run.style });
                x += width;
            }
        }

        self.add(pieces, height, deco);
    }

    /// The pieces of a table cell from `x` on, on one line, and their
    /// width; the cells of the header are bold.
    fn cell(&self, text: &str, x: f32, header: bool) -> (Vec<Piece>, f32) {
        let mut pieces = Vec::new();
        let mut width = 0.0;

        for run in crate::markdown::inlines(text) {
            let (font, size) = (font_of(run.style, header), if run.style == Style::Code { BODY - 1.0 } else { BODY });
            let run_width = self.width_of(&run.text, font, size);
            pieces.push(Piece { x: x + width, text: run.text, font, size, style: run.style });
            width += run_width;
        }

        (pieces, width)
    }

    fn table(&mut self, rows: &[Vec<String>]) {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let cell_width =
            |column: usize| rows.iter().enumerate().filter_map(|(index, row)| Some(self.cell(row.get(column)?, 0.0, index == 0).1)).fold(0.0, f32::max);
        let widths: Vec<f32> = (0..columns).map(|column| cell_width(column).min(MAX_CELL) + CELL_PAD * 2.0).collect();
        let mut edges = vec![0.0];

        for width in &widths {
            edges.push(edges[edges.len() - 1] + width);
        }

        for (index, row) in rows.iter().enumerate() {
            let pieces = row.iter().enumerate().flat_map(|(column, cell)| self.cell(cell, edges[column] + CELL_PAD, index == 0).0).collect();
            self.add(pieces, 30.0, Deco::Row { edges: edges.clone(), header: index == 0 });
        }
    }

    fn block(&mut self, block: &Block) {
        match block {
            Block::Heading { level, text } => {
                self.y += if self.lines.is_empty() { 0.0 } else { 10.0 };
                self.wrap(text, 0.0, (heading_size(*level), true, Deco::None));

                if *level <= 2 {
                    self.add(Vec::new(), 8.0, Deco::Underline);
                }
            }
            Block::Paragraph(text) => self.wrap(text, 0.0, (BODY, false, Deco::None)),
            Block::Item { depth, marker, text } => {
                let left = INDENT * (*depth as f32 + 1.0);
                let before = self.lines.len();
                self.wrap(text, left + 6.0, (BODY, false, Deco::None));
                let x = left - self.width_of(marker, Font::Ui, BODY) - 2.0;
                self.lines[before].pieces.insert(0, Piece { x: x.max(0.0), text: marker.clone(), font: Font::Ui, size: BODY, style: Style::Plain });
                // Entries of a list stand closer than paragraphs.
                self.y -= 8.0;
            }
            Block::Quote(text) => self.wrap(text, 16.0, (BODY, false, Deco::QuoteBar)),
            Block::Rule => self.add(Vec::new(), 12.0, Deco::Rule),
            Block::Code(code) => {
                for text in code {
                    let piece = Piece { x: 12.0, text: text.replace('\t', "    "), font: Font::Mono, size: CODE, style: Style::Plain };
                    self.add(vec![piece], 20.0, Deco::CodeBack);
                }
            }
            Block::Table(rows) => self.table(rows),
        }

        self.y += 12.0;
    }
}

fn piece_color(painter: &Painter, style: Style, quoted: bool) -> Color {
    match style {
        Style::Link => painter.theme.accent,
        Style::Code => painter.theme.syntax_color("string"),
        _ if quoted => painter.theme.text_dim,
        _ => painter.theme.text,
    }
}

/// What stands behind a line: `at` is its top left corner on screen.
fn paint_deco(painter: &mut Painter, line: &Line, at: Point, (width, clip): (f32, Rect)) {
    let row = Rect::new(at.x, at.y, width, line.height).intersect(&clip);

    match &line.deco {
        Deco::None => {}
        Deco::Rule | Deco::Underline => {
            let y = at.y + if line.deco == Deco::Rule { (line.height / 2.0).floor() } else { 1.0 };
            painter.fill(Rect::new(at.x, y, width, 1.0).intersect(&clip), painter.theme.separator);
        }
        Deco::CodeBack => painter.fill(row, painter.theme.toolbar_bg),
        Deco::QuoteBar => painter.fill(Rect::new(at.x, at.y, 3.0, line.height).intersect(&clip), painter.theme.accent),
        Deco::Row { edges, header } => {
            let table = Rect::new(at.x, at.y, edges.last().copied().unwrap_or(0.0), line.height).intersect(&clip);

            if *header {
                painter.fill(table, painter.theme.toolbar_bg);
            }

            painter.fill(Rect::new(table.x, at.y + line.height - 1.0, table.w, 1.0).intersect(&clip), painter.theme.separator);

            for edge in edges {
                painter.fill(Rect::new(at.x + edge, at.y, 1.0, line.height).intersect(&clip), painter.theme.separator);
            }
        }
    }
}

fn paint_line(painter: &mut Painter, line: &Line, at: Point, clip: Rect) {
    let quoted = line.deco == Deco::QuoteBar;
    let cell_clip = |piece: &Piece| match &line.deco {
        Deco::Row { edges, .. } => {
            let right = edges.iter().find(|edge| **edge > piece.x).copied().unwrap_or(f32::MAX);
            Rect::new(at.x + piece.x, at.y, right - piece.x - CELL_PAD, line.height).intersect(&clip)
        }
        _ => clip,
    };

    for (index, piece) in line.pieces.iter().enumerate() {
        let color = piece_color(painter, piece.style, quoted);
        let origin = Point::new(at.x + piece.x, at.y + painter.metrics.center(line.height, piece.size));
        painter.scene.label(DrawTextSpec { origin, clip: cell_clip(piece), font: piece.font, size: piece.size }, &piece.text, color);

        if piece.style == Style::Link {
            // The line runs on under the space before the link's next word.
            let goes_on = line.pieces.get(index + 1).is_some_and(|next| next.style == Style::Link);
            let text = if goes_on { piece.text.as_str() } else { piece.text.trim_end() };
            let width = painter.measurer.text_width(text, piece.font, piece.size);
            painter.fill(Rect::new(at.x + piece.x, at.y + line.height - 4.0, width, 1.0).intersect(&clip), color);
        }
    }
}

/// The button at the top right of a Markdown file that switches between
/// its text and its rendered view.
pub(super) fn paint_switch(ide: &Ide, painter: &mut Painter, area: Rect) {
    if !ide.has_markdown_view() {
        return;
    }

    let label = if ide.markdown_previewed().is_some() { "Source" } else { "Preview" };
    let width = painter.ui_width(label) + 20.0;
    let button = Rect::new(area.right() - width - super::editor::SCROLLBAR_WIDTH - 8.0, area.y + 6.0, width, 24.0);
    painter.fill(button.inset(-1.0), painter.theme.separator);
    painter.fill(button, painter.theme.toolbar_bg);
    painter.ui_text_centered(button, label, painter.theme.text);
    painter.widget(button, Target::Command("markdown.toggle_preview".into()), "button", label);
}

/// Paints the rendered view of `source` in `area`, scrolled by what the
/// document was scrolled to.
pub(super) fn paint(ide: &Ide, painter: &mut Painter, area: Rect, (doc, source): (crate::tabs::DocId, &str)) {
    let width = (area.w - MARGIN * 2.0).clamp(120.0, MAX_WIDTH);
    let mut layout = Layout { painter, width, y: 0.0, lines: Vec::new() };

    for block in parse(source) {
        layout.block(&block);
    }

    let (lines, height) = (layout.lines, layout.y + MARGIN);
    let max_scroll = (height - area.h + MARGIN).max(0.0);
    ide.editors.previews.max_scroll.set(max_scroll);
    let scroll = ide.editors.previews.scroll.get(&doc).copied().unwrap_or(0.0).min(max_scroll);
    let left = area.x + MARGIN;
    painter.scene.hit(area, Target::MarkdownView);
    painter.scene.node("markdown-view", &format!("{} lines", lines.len()), area);

    for line in &lines {
        let at = Point::new(left, area.y + MARGIN + line.y - scroll);

        if at.y + line.height < area.y || at.y > area.bottom() {
            continue;
        }

        paint_deco(painter, line, at, (width, area));
        paint_line(painter, line, at, area);
    }
}
