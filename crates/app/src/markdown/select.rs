//! Selecting text of the rendered view with the mouse, and copying it as
//! it reads: a wrapped paragraph is one line again, and the cells of a
//! table are divided by tabs.

use super::layout::{Deco, Laid, Lead, Line, Piece};
use crate::ide::{Focus, Ide};
use crate::place_selection::{Place, PlaceSelection};
use crate::target::Target;
use crate::text_field::is_word;
use aide_ui::{Point, TextMeasurer};
use std::ops::Range;

/// How far the view moves when the mouse is dragged past its edge.
const EDGE_STEP: f32 = 24.0;

impl Piece {
    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn cut(&self, chars: Range<usize>) -> String {
        self.text.chars().skip(chars.start).take(chars.len()).collect()
    }

    /// Where the character `chars` begins, from the start of the piece.
    fn width_to(&self, chars: usize, measurer: &dyn TextMeasurer) -> f32 {
        measurer.text_width(&self.cut(0..chars), self.font, self.size)
    }

    /// The gap between two characters that is nearest to `x`.
    fn gap_at(&self, x: f32, measurer: &dyn TextMeasurer) -> usize {
        let gaps: Vec<usize> = (1..=self.len()).collect();
        let before = gaps.partition_point(|gap| self.width_to(*gap, measurer) <= x);
        let near_next = before < gaps.len() && x * 2.0 > self.width_to(before, measurer) + self.width_to(before + 1, measurer);
        before + usize::from(near_next)
    }
}

impl Line {
    fn len(&self) -> usize {
        self.pieces.iter().map(Piece::len).sum()
    }

    /// The pieces, each with the column its text begins at.
    fn placed(&self) -> impl Iterator<Item = (usize, &Piece)> {
        self.pieces.iter().scan(0, |next, piece| {
            let start = *next;
            *next += piece.len();
            Some((start, piece))
        })
    }

    /// The column nearest to `x`.
    fn column_at(&self, x: f32, measurer: &dyn TextMeasurer) -> usize {
        let under = self.placed().take_while(|(_, piece)| piece.x <= x).last();
        under.map_or(0, |(start, piece)| start + piece.gap_at(x - piece.x, measurer))
    }

    /// From where to where the characters `columns` are drawn.
    pub(crate) fn span(&self, columns: &Range<usize>, measurer: &dyn TextMeasurer) -> Option<(f32, f32)> {
        let inside = |(start, piece): &(usize, &Piece)| *start < columns.end && start + piece.len() > columns.start;
        let (first, last) = (self.placed().find(inside)?, self.placed().filter(inside).last()?);
        let x = |(start, piece): (usize, &Piece), column: usize| piece.x + piece.width_to(column.saturating_sub(start).min(piece.len()), measurer);
        Some((x(first, columns.start), x(last, columns.end)))
    }

    /// The text of `columns`, with a tab for every cell of a table that
    /// is passed.
    fn text_in(&self, columns: Range<usize>) -> String {
        let mut text = String::new();
        let mut cell = None;

        for (start, piece) in self.placed() {
            let (from, to) = (columns.start.max(start), columns.end.min(start + piece.len()));

            if from >= to {
                continue;
            }

            let own = self.cell_of(piece);
            let passed = own - cell.replace(own).unwrap_or(own);
            text.push_str(&"\t".repeat(passed));
            text.push_str(&piece.cut(from - start..to - start));
        }

        text
    }

    /// The number of the cell of a table that a piece is in.
    fn cell_of(&self, piece: &Piece) -> usize {
        match &self.deco {
            Deco::Row { edges, .. } => edges.partition_point(|edge| *edge <= piece.x),
            _ => 0,
        }
    }

    /// The word around `column`, or the one character there.
    fn word_at(&self, column: usize) -> Range<usize> {
        let chars: Vec<char> = self.pieces.iter().flat_map(|piece| piece.text.chars()).collect();
        let at = column.min(chars.len());
        let start = chars[..at].iter().rposition(|c| !is_word(*c)).map_or(0, |before| before + 1);
        let end = chars[at..].iter().position(|c| !is_word(*c)).map_or(chars.len(), |steps| at + steps);

        if start == end {
            at..(at + 1).min(chars.len())
        } else {
            start..end
        }
    }
}

impl Laid {
    /// The place nearest to a point of the view.
    fn place_at(&self, at: Point, measurer: &dyn TextMeasurer) -> Option<Place> {
        let index = self.lines.partition_point(|line| line.y + line.height <= at.y);

        Some(match self.lines.get(index) {
            _ if at.y < 0.0 => (0, 0),
            Some(line) => (index, line.column_at(at.x, measurer)),
            None => self.end()?,
        })
    }

    fn end(&self) -> Option<Place> {
        self.lines.last().map(|line| (self.lines.len() - 1, line.len()))
    }

    /// The paragraph, entry or line of code that `line` is a part of.
    fn paragraph_at(&self, line: usize) -> (Place, Place) {
        let wrapped = |index: usize| self.lines[index].lead == Lead::Wrapped;
        let first = (0..=line).rev().find(|index| !wrapped(*index)).unwrap_or(0);
        let last = (line + 1..self.lines.len()).find(|index| !wrapped(*index)).unwrap_or(self.lines.len()) - 1;
        ((first, 0), (last, self.lines[last].len()))
    }

    /// The selected text as it reads.
    fn selected_text(&self, selection: &PlaceSelection) -> Option<String> {
        let (start, end) = selection.ordered();
        let mut text: Option<String> = None;

        for (index, line) in self.lines.iter().enumerate().take(end.0 + 1).skip(start.0).filter(|(_, line)| !line.pieces.is_empty()) {
            let part = line.text_in(selection.columns(index, line.len()));

            match &mut text {
                Some(text) => text.extend([line.lead.gap(), &part]),
                None => text = Some(part),
            }
        }

        text.filter(|text| !text.is_empty())
    }
}

impl Ide {
    fn markdown_place(&self, position: Point) -> Option<Place> {
        let (area, laid) = self.geometry.markdown.zip(self.editors.previews.laid.as_ref())?;
        let at = Point::new(position.x - area.x - super::MARGIN, position.y - area.y - super::MARGIN + self.markdown_scroll());
        laid.place_at(at, self.measurer.as_ref())
    }

    /// A press on the rendered view starts a selection: two clicks select
    /// a word, three a paragraph, and Shift extends what is selected. A
    /// link is followed when the button goes up in the same place.
    pub(crate) fn press_markdown(&mut self, (target, clicks): (Option<Target>, u8), position: Point, extends: bool) {
        self.focus = Focus::Editor;
        self.editors.previews.pressed_link = match target {
            Some(Target::MarkdownLink(index)) if clicks == 1 && !extends => Some(index),
            _ => None,
        };
        let place = self.markdown_place(position);
        let Some((place, laid)) = place.zip(self.editors.previews.laid.as_ref()) else {
            return;
        };
        let before = self.editors.previews.selection.filter(|_| extends);
        let (anchor, head) = match (clicks, before) {
            (_, Some(before)) => (before.anchor, place),
            (2, _) => {
                let word = laid.lines[place.0].word_at(place.1);
                ((place.0, word.start), (place.0, word.end))
            }
            (3.., _) => laid.paragraph_at(place.0),
            _ => (place, place),
        };
        self.editors.previews.selection = Some(PlaceSelection { anchor, head });
        self.input.dragging = Some(Target::MarkdownView);
    }

    pub(crate) fn release_markdown(&mut self) {
        let link = self.editors.previews.pressed_link.take();

        if let Some(index) = link.filter(|_| !self.has_markdown_selection()) {
            self.click_markdown_link(index);
        }
    }

    pub(crate) fn drag_markdown(&mut self, position: Point) {
        let Some(area) = self.geometry.markdown else {
            return;
        };

        // Past an edge the view follows.
        if position.y < area.y {
            self.scroll_markdown(-EDGE_STEP);
        } else if position.y > area.bottom() {
            self.scroll_markdown(EDGE_STEP);
        }

        if let Some((place, selection)) = self.markdown_place(position).zip(self.editors.previews.selection.as_mut()) {
            selection.head = place;
        }
    }

    pub(crate) fn has_markdown_selection(&self) -> bool {
        self.editors.previews.selection.is_some_and(|selection| !selection.is_empty())
    }

    pub fn select_all_markdown(&mut self) -> Result<(), String> {
        let end = self.editors.previews.laid.as_ref().and_then(Laid::end).ok_or("no rendered view is shown")?;
        self.editors.previews.selection = Some(PlaceSelection { anchor: (0, 0), head: end });
        self.request_redraw();
        Ok(())
    }

    /// Copies what is selected in the rendered view.
    pub fn copy_markdown(&mut self) -> Result<(), String> {
        let previews = &self.editors.previews;
        let selected = previews.laid.as_ref().zip(previews.selection.as_ref()).and_then(|(laid, selection)| laid.selected_text(selection));
        let text = selected.ok_or("nothing is selected in the rendered view")?;
        self.services.clipboard.set(&text);
        self.set_status("Copied");
        Ok(())
    }

    /// Copy and Select All act on the rendered view when it is alone, or
    /// was clicked last beside its text. True when the command is done.
    pub(crate) fn markdown_command(&mut self, command: &str) -> bool {
        let alone = self.markdown_previewed().is_some();

        if self.focus != Focus::Editor || !(alone || self.editors.previews.selection.is_some()) {
            return false;
        }

        let done = match command {
            "editor.copy" if alone || self.has_markdown_selection() => self.copy_markdown(),
            "editor.select_all" => self.select_all_markdown(),
            _ => {
                // Beside the view, the text is worked with again.
                if !alone && command.starts_with("editor.") {
                    self.editors.previews.selection = None;
                }

                return false;
            }
        };
        self.status_of(done);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::MarkdownView;
    use crate::services::test_services;
    use aide_ui::{InputEvent, Key, KeyPress, Modifiers, MouseButton};
    use aide_workspace::MemoryFs;

    const TEXT: &str =
        "# The title\n\nSome **bold words** and a [link](b.md).\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```\nfn x() {\n\n    y\n```\n\nEnd";

    fn ide(text: &str, view: MarkdownView) -> Ide {
        let mut ide = Ide::new(test_services(MemoryFs::new().with_file("/w/a.md", text).with_file("/w/b.md", "other")));
        ide.open_folder("/w").unwrap();
        ide.open_file("/w/a.md").unwrap();
        ide.show_markdown(view).unwrap();
        ide.paint();
        ide
    }

    fn press(ide: &mut Ide, key: Key, modifiers: Modifiers) {
        ide.handle_input(InputEvent::Key(KeyPress { key, modifiers, text: None }));
    }

    fn copied(ide: &mut Ide) -> Option<String> {
        ide.services.clipboard.set("");
        press(ide, Key::Char('c'), Modifiers { ctrl: true, ..Modifiers::NONE });
        ide.services.clipboard.get().filter(|text| !text.is_empty())
    }

    /// The middle of the letter number `letter` of the piece `text`.
    fn letter(ide: &Ide, text: &str, letter: usize) -> Point {
        let (area, laid) = (ide.geometry.markdown.unwrap(), ide.editors.previews.laid.as_ref().unwrap());
        let find = |line: &Line| line.pieces.iter().find(|piece| piece.text.trim() == text).map(|piece| (piece.x, piece.font, piece.size, line.y));
        let (x, font, size, y) = laid.lines.iter().find_map(find).unwrap_or_else(|| panic!("no piece {text}"));
        let width = |count: usize| ide.measurer.text_width(&text[..count], font, size);
        let margin = crate::markdown::MARGIN;
        Point::new(area.x + margin + x + (width(letter) * 0.6 + width(letter + 1) * 0.4), area.y + margin + y + 6.0 - ide.markdown_scroll())
    }

    fn down(ide: &mut Ide, position: Point, clicks: u8) {
        ide.handle_input(InputEvent::MouseDown { position, button: MouseButton::Left, clicks, modifiers: Modifiers::NONE });
    }

    fn up(ide: &mut Ide, position: Point) {
        ide.handle_input(InputEvent::MouseUp { position, button: MouseButton::Left });
    }

    #[test]
    fn everything_is_copied_as_it_reads() {
        let mut ide = ide(TEXT, MarkdownView::Rendered);
        press(&mut ide, Key::Char('a'), Modifiers { ctrl: true, ..Modifiers::NONE });
        let expected = "The title\n\nSome bold words and a link.\n\n\u{2022} one\n\u{2022} two\n\na\tb\n1\t2\n\nfn x() {\n\n    y\n\nEnd";
        assert_eq!(copied(&mut ide).as_deref(), Some(expected));
        ide.paint();
        assert!(ide.scene.rects.iter().any(|rect| rect.color == ide.theme.selection));
        press(&mut ide, Key::Escape, Modifiers::NONE);
        assert!(!ide.has_markdown_selection() && ide.markdown_view() == MarkdownView::Rendered, "the first Escape lets go of the selection");
        assert_eq!(copied(&mut ide), None);
        press(&mut ide, Key::Escape, Modifiers::NONE);
        assert_eq!(ide.markdown_view(), MarkdownView::Text);
    }

    #[test]
    fn dragging_selects_from_letter_to_letter_in_both_directions() {
        let mut ide = ide(TEXT, MarkdownView::Rendered);
        let (from, to) = (letter(&ide, "words", 2), letter(&ide, "Some", 1));
        down(&mut ide, from, 1);
        ide.handle_input(InputEvent::MouseMove { position: to });
        up(&mut ide, to);
        assert_eq!(copied(&mut ide).as_deref(), Some("ome bold wo"));
        ide.handle_input(InputEvent::MouseMove { position: from });
        assert_eq!(copied(&mut ide).as_deref(), Some("ome bold wo"), "the button is up");
    }

    #[test]
    fn two_clicks_select_a_word_and_three_a_wrapped_paragraph() {
        let long = "word ".repeat(80);
        let mut ide = ide(&format!("first\n\n{long}\n\nlast"), MarkdownView::Rendered);
        let at = letter(&ide, "word", 1);
        down(&mut ide, at, 2);
        up(&mut ide, at);
        assert_eq!(copied(&mut ide).as_deref(), Some("word"));
        assert!(ide.editors.previews.laid.as_ref().unwrap().lines.iter().any(|line| line.lead == Lead::Wrapped));
        down(&mut ide, at, 3);
        up(&mut ide, at);
        assert_eq!(copied(&mut ide).unwrap().trim_end(), long.trim_end(), "one line again");
    }

    #[test]
    fn a_link_opens_with_a_click_and_is_selected_by_dragging() {
        let mut ide = ide(TEXT, MarkdownView::Rendered);
        let (from, to) = (letter(&ide, "link", 0), letter(&ide, "link", 3));
        down(&mut ide, from, 1);
        ide.handle_input(InputEvent::MouseMove { position: to });
        up(&mut ide, to);
        assert_eq!(copied(&mut ide).as_deref(), Some("lin"));
        assert_eq!(ide.editors.tabs.len(), 1);
        down(&mut ide, from, 1);
        up(&mut ide, from);
        assert_eq!(ide.editors.active_document().unwrap().path.as_deref(), Some("/w/b.md"));
    }

    #[test]
    fn beside_the_text_keys_act_on_what_was_clicked_last() {
        let mut ide = ide(TEXT, MarkdownView::Both);
        let at = letter(&ide, "bold", 1);
        down(&mut ide, at, 2);
        up(&mut ide, at);
        assert_eq!(copied(&mut ide).as_deref(), Some("bold"));
        press(&mut ide, Key::Down, Modifiers::NONE);
        assert_eq!(copied(&mut ide).as_deref(), Some("\n"), "the caret moved in the text: its line is copied");
        press(&mut ide, Key::Char('a'), Modifiers { ctrl: true, ..Modifiers::NONE });
        assert_eq!(copied(&mut ide).as_deref(), Some(TEXT));
    }

    #[test]
    fn past_the_edge_the_view_follows_the_mouse() {
        let mut ide = ide(&"line\n\n".repeat(300), MarkdownView::Rendered);
        let area = ide.geometry.markdown.unwrap();
        down(&mut ide, Point::new(area.x + 40.0, area.y + 60.0), 1);
        ide.handle_input(InputEvent::MouseMove { position: Point::new(area.x + 40.0, area.bottom() + 5.0) });
        assert!(ide.markdown_scroll() > 0.0 && ide.has_markdown_selection());
    }
}
