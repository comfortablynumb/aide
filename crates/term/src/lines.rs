//! The screen of a program that writes line by line, as its lines: rows a
//! long line was wrapped over are one line again, and every line knows
//! where the colour of its text changes.

use crate::cell::{Cell, Color};

/// A line over more rows than this is handed on in pieces.
pub(crate) const MAX_JOINED: usize = 64;

/// A line a program wrote.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    pub text: String,
    /// Where the colour changes: the byte of the text and the colour from
    /// there on. Empty for a line in the terminal's own colour.
    pub colors: Vec<(usize, Color)>,
}

/// What is on the screen now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shown {
    pub lines: Vec<Line>,
    /// The line among them and the column of the cursor, when it is shown.
    pub cursor: Option<(usize, usize)>,
}

impl Line {
    fn push_row(&mut self, row: &[Cell]) {
        for cell in row.iter().filter(|cell| !cell.is_spacer()) {
            let color = self.colors.last().map_or(Color::Default, |(_, color)| *color);

            if cell.ch != ' ' && cell.style.fg != color {
                self.colors.push((self.text.len(), cell.style.fg));
            }

            self.text.push(cell.ch);
        }
    }

    /// Without the blanks at its end: thousands of lines are kept.
    fn ended(mut self) -> Self {
        self.text.truncate(self.text.trim_end().len());
        self.text.shrink_to_fit();
        self.colors.shrink_to_fit();
        self
    }
}

/// Whether a line goes on in the next row.
pub fn goes_on(row: &[Cell]) -> bool {
    row.last().is_some_and(|cell| cell.wraps)
}

/// Makes lines of rows, and finds the cursor in them: its row among the
/// rows, and its column there.
pub(crate) fn join<'a>(rows: impl Iterator<Item = &'a [Cell]>, cursor: Option<(usize, usize)>) -> Shown {
    let mut shown = Shown::default();
    let mut line: Option<Line> = None;
    let mut cells = 0;

    for (index, row) in rows.enumerate() {
        if let Some((_, column)) = cursor.filter(|(row, _)| *row == index) {
            shown.cursor = Some((shown.lines.len(), cells + column));
        }

        let current = line.get_or_insert_default();
        current.push_row(row);
        cells += row.len();

        if !goes_on(row) {
            shown.lines.extend(line.take().map(Line::ended));
            cells = 0;
        }
    }

    shown.lines.extend(line.map(Line::ended));
    shown
}

#[cfg(test)]
mod tests {
    use crate::cell::Color;
    use crate::screen::Screen;

    fn screen(rows: usize, cols: usize, written: &str) -> Screen {
        let mut screen = Screen::new(rows, cols);
        screen.feed(written.as_bytes());
        screen
    }

    fn finished(screen: &mut Screen) -> Vec<String> {
        screen.take_finished().into_iter().map(|line| line.text).collect()
    }

    fn shown(screen: &Screen) -> Vec<String> {
        screen.shown().lines.into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn a_line_wrapped_over_rows_is_one_line_again() {
        let mut screen = screen(3, 4, "abcdefghij\r\nkl\r\n");
        assert_eq!((finished(&mut screen), shown(&screen)), (vec![], vec!["abcdefghij".to_string(), "kl".into(), String::new()]), "its end is on the screen");
        screen.feed(b"m");
        assert_eq!(screen.shown().cursor, Some((2, 1)));
        screen.feed(b"\r\nn\r\n");
        assert_eq!((finished(&mut screen), shown(&screen)), (vec!["abcdefghij".to_string(), "kl".into()], vec!["m".to_string(), "n".into(), String::new()]));
        assert!(finished(&mut screen).is_empty(), "each line is handed over once");
    }

    #[test]
    fn a_prompt_shows_where_the_cursor_waits_and_a_rewritten_line_shows_once() {
        let mut screen = screen(5, 20, "10%\r50%\r100%\r\nName: ");
        assert_eq!((shown(&screen), screen.shown().cursor), (vec!["100%".to_string(), "Name:".into()], Some((1, 6))), "behind the blank");
        screen.feed(b"\x1b[?25l");
        assert_eq!(screen.shown().cursor, None);
        screen.feed(b"\x1b[2J\x1b[Hmenu\x1b[?25h");
        assert_eq!((shown(&screen), screen.shown().cursor), (vec!["menu".to_string()], Some((0, 4))), "a cleared screen is cleared");
    }

    #[test]
    fn a_line_without_an_end_is_handed_over_in_pieces() {
        let mut screen = Screen::new(2, 10);
        let pieces: Vec<String> = (0..20)
            .flat_map(|_| {
                screen.feed("x".repeat(100).as_bytes());
                finished(&mut screen)
            })
            .collect();
        assert!(
            pieces.len() >= 2 && pieces.iter().all(|piece| piece.len() >= 600 && piece.len() <= 800),
            "{:?}",
            pieces.iter().map(String::len).collect::<Vec<_>>()
        );
    }

    #[test]
    fn lines_say_where_their_colour_changes() {
        let mut screen = screen(1, 40, "\x1b[31mred\x1b[0m and \x1b[32mgr\u{4e2d}en\r\n\x1b[0mplain\r\n");
        let lines = screen.take_finished();
        assert_eq!(lines[0].text, "red and gr\u{4e2d}en");
        assert_eq!(lines[0].colors, [(0, Color::Indexed(1)), (4, Color::Default), (8, Color::Indexed(2))]);
        assert!(lines[1].colors.is_empty());
    }

    #[test]
    fn the_alternate_screen_is_shown_while_a_program_draws_on_it() {
        let mut screen = screen(3, 10, "a\r\nb\x1b[?1049h\x1b[2;3Hfull");
        assert_eq!((shown(&screen), finished(&mut screen).len()), (vec![String::new(), "  full".into()], 0));
        screen.feed(b"\x1b[?1049l");
        assert_eq!(shown(&screen), ["a", "b"]);
    }
}
