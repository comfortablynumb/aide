//! A terminal screen: what a program run in a pseudo-terminal has
//! written, as cells to draw. It understands the control sequences that
//! command line programs with a full-screen interface use: cursor
//! movement, colours, erasing, scrolling regions, the alternate screen
//! and the questions programs ask the terminal.

use crate::call::message_of;
use crate::cell::{char_width, Cell, Color, Style};
use crate::grid::{Erase, Grid};
use crate::lines::{goes_on, join, Line, Shown, MAX_JOINED};
use std::collections::VecDeque;
use vte::{Params, Perform};

/// Lines kept of what scrolled off the top of the main screen.
const HISTORY: usize = 5000;

/// What the program asked the terminal to do with the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modes {
    /// Arrow keys are sent as `ESC O A` instead of `ESC [ A`.
    pub app_cursor: bool,
    /// Pasted text is sent between marks.
    pub bracketed_paste: bool,
}

/// Everything but the parser, which is fed apart from it.
struct State {
    main: Grid,
    alt: Grid,
    on_alt: bool,
    style: Style,
    saved_style: Style,
    history: VecDeque<Vec<Cell>>,
    modes: Modes,
    cursor_shown: bool,
    autowrap: bool,
    title: String,
    /// The program called its user, with this message.
    call: Option<String>,
    /// What the terminal answers the program, to be written to it.
    replies: Vec<u8>,
    /// The terminal's own text and background colours, told to programs
    /// that ask.
    colors: [(u8, u8, u8); 2],
}

pub struct Screen {
    parser: vte::Parser,
    state: State,
}

/// The first value of the `index`-th parameter, or `default` when it is
/// missing or zero.
fn param(params: &Params, index: usize, default: usize) -> usize {
    let value = params.iter().nth(index).and_then(|values| values.first().copied()).unwrap_or(0);

    match value {
        0 => default,
        value => value as usize,
    }
}

/// The colour after `38` or `48`: `5;n`, `2;r;g;b`, given as values of
/// their own or as sub-values (`38:2::r:g:b`). Returns the colour and
/// how many values it took.
fn extended_color(values: &[u16]) -> Option<(Color, usize)> {
    let byte = |value: &u16| *value as u8;

    match values {
        [5, index, ..] => Some((Color::Indexed(byte(index)), 2)),
        [2, r, g, b] | [2, _, r, g, b] => Some((Color::Rgb(byte(r), byte(g), byte(b)), values.len())),
        [2, r, g, b, ..] => Some((Color::Rgb(byte(r), byte(g), byte(b)), 4)),
        _ => None,
    }
}

impl State {
    fn grid(&mut self) -> &mut Grid {
        if self.on_alt {
            &mut self.alt
        } else {
            &mut self.main
        }
    }

    fn blank(&self) -> Cell {
        Cell::erased(self.style)
    }

    /// Lines that scrolled off the main screen become history.
    fn keep(&mut self, gone: Vec<Vec<Cell>>) {
        if self.on_alt {
            return;
        }

        self.history.extend(gone.into_iter().map(trimmed));

        while self.history.len() > HISTORY {
            self.history.pop_front();
        }
    }

    fn line_feed(&mut self) {
        let blank = self.blank();
        let gone = self.grid().line_feed(blank);
        self.keep(gone);
    }

    /// Shows the alternate screen, cleared, or returns to the main one.
    fn use_alt(&mut self, on: bool) {
        if on && !self.on_alt {
            self.alt = Grid::new(self.main.rows(), self.main.cols);
        }

        self.on_alt = on;
    }

    /// `CSI ? n h` and `CSI ? n l`: turns a mode of the terminal on or off.
    fn set_private_mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.modes.app_cursor = on,
            7 => self.autowrap = on,
            25 => self.cursor_shown = on,
            47 | 1047 => self.use_alt(on),
            1049 => {
                if on {
                    self.main.save_cursor();
                }

                self.use_alt(on);

                if !on {
                    self.main.restore_cursor();
                }
            }
            2004 => self.modes.bracketed_paste = on,
            // Mouse reports, focus reports, synchronized updates: not
            // sent or not needed.
            _ => {}
        }
    }

    /// One attribute of `CSI ... m`; `rest` are the values after it.
    /// Returns how many of them it used.
    fn set_attribute(&mut self, values: &[u16], rest: &[u16]) -> usize {
        let style = &mut self.style;
        let code = values[0];
        let extended = |own: &[u16], rest: &[u16]| if own.len() > 1 { extended_color(&own[1..]).map(|(color, _)| (color, 0)) } else { extended_color(rest) };

        match code {
            0 => *style = Style::default(),
            1 => style.bold = true,
            2 => style.dim = true,
            3 => style.italic = true,
            4 => style.underline = values.get(1) != Some(&0),
            7 => style.inverse = true,
            22 => (style.bold, style.dim) = (false, false),
            23 => style.italic = false,
            24 => style.underline = false,
            27 => style.inverse = false,
            30..=37 => style.fg = Color::Indexed((code - 30) as u8),
            39 => style.fg = Color::Default,
            40..=47 => style.bg = Color::Indexed((code - 40) as u8),
            49 => style.bg = Color::Default,
            90..=97 => style.fg = Color::Indexed((code - 90 + 8) as u8),
            100..=107 => style.bg = Color::Indexed((code - 100 + 8) as u8),
            38 | 48 => {
                let Some((color, used)) = extended(values, rest) else {
                    return rest.len();
                };
                *(if code == 38 { &mut style.fg } else { &mut style.bg }) = color;
                return used;
            }
            _ => {}
        }

        0
    }

    /// `CSI ... m`: how the text that follows is drawn.
    fn set_attributes(&mut self, params: &Params) {
        let groups: Vec<&[u16]> = params.iter().collect();
        let firsts: Vec<u16> = groups.iter().map(|group| group[0]).collect();
        let mut index = 0;

        while index < groups.len() {
            index += 1 + self.set_attribute(groups[index], &firsts[index + 1..]);
        }
    }

    /// The sequences that move the cursor. False when `action` is not one.
    fn move_cursor(&mut self, action: char, params: &Params) -> bool {
        let count = param(params, 0, 1) as isize;
        let grid = self.grid();

        match action {
            'A' => grid.move_by(-count, 0),
            'B' | 'e' => grid.move_by(count, 0),
            'C' | 'a' => grid.move_by(0, count),
            'D' => grid.move_by(0, -count),
            'E' => {
                grid.move_by(count, 0);
                grid.move_to(grid.row, 0);
            }
            'F' => {
                grid.move_by(-count, 0);
                grid.move_to(grid.row, 0);
            }
            'G' | '`' => grid.move_to(grid.row, count as usize - 1),
            'd' => grid.move_to(count as usize - 1, grid.col),
            'H' | 'f' => grid.move_to(count as usize - 1, param(params, 1, 1) - 1),
            's' => grid.save_cursor(),
            'u' => grid.restore_cursor(),
            _ => return false,
        }

        true
    }

    /// The sequences that erase, insert, delete and scroll.
    fn edit(&mut self, action: char, params: &Params) {
        let count = param(params, 0, 1);
        let part = Erase::from_param(param(params, 0, 0) as u16);
        let blank = self.blank();

        match (action, part) {
            ('J', Some(part)) => self.grid().erase_display(part, blank),
            ('K', Some(part)) => self.grid().erase_line(part, blank),
            ('L', _) => self.grid().insert_lines(count, blank),
            ('M', _) => self.grid().delete_lines(count, blank),
            ('@', _) => self.grid().insert_chars(count, blank),
            ('P', _) => self.grid().delete_chars(count, blank),
            ('X', _) => self.grid().erase_chars(count, blank),
            ('S', _) => {
                let gone = self.grid().scroll_up(count, blank);
                self.keep(gone);
            }
            ('T', _) => self.grid().scroll_down(count, blank),
            ('r', _) => {
                let bottom = param(params, 1, self.grid().rows());
                self.grid().set_region(count - 1, bottom - 1);
            }
            _ => {}
        }
    }

    /// The questions a program asks: where the cursor is, what kind of
    /// terminal this is.
    fn answer(&mut self, action: char, params: &Params, private: Option<u8>) {
        let reply = match (action, param(params, 0, 0), private) {
            ('n', 5, None) => "\x1b[0n".to_string(),
            ('n', 6, None) => format!("\x1b[{};{}R", self.grid().row + 1, self.grid().col + 1),
            ('c', 0, None) => "\x1b[?62;22c".to_string(),
            ('c', 0, Some(b'>')) => "\x1b[>0;10;1c".to_string(),
            _ => return,
        };
        self.replies.extend(reply.bytes());
    }

    /// `OSC 10 ; ?` and `OSC 11 ; ?`: the terminal's colours, which
    /// programs ask for to choose a light or a dark look.
    fn answer_color(&mut self, code: &[u8]) {
        let color = match code {
            b"10" => self.colors[0],
            b"11" => self.colors[1],
            _ => return,
        };
        let (r, g, b) = color;
        let code = String::from_utf8_lossy(code);
        let reply = format!("\x1b]{code};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}\x1b\\");
        self.replies.extend(reply.bytes());
    }

    fn reset(&mut self) {
        let (rows, cols) = (self.main.rows(), self.main.cols);
        (self.main, self.alt, self.on_alt) = (Grid::new(rows, cols), Grid::new(rows, cols), false);
        (self.style, self.modes, self.cursor_shown, self.autowrap) = (Style::default(), Modes::default(), true, true);
    }
}

impl Perform for State {
    fn print(&mut self, c: char) {
        let width = char_width(c);

        // A mark that combines with the character before it has no
        // cell of its own.
        if width == 0 {
            return;
        }

        let (cell, wrap) = (Cell::new(c, self.style), self.autowrap);
        let gone = self.grid().put(cell, width, wrap);
        self.keep(gone);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => {
                self.call.get_or_insert_default();
            }
            0x08 => self.grid().move_by(0, -1),
            b'\t' => self.grid().tab(),
            b'\n' | 0x0b | 0x0c => self.line_feed(),
            b'\r' => {
                let row = self.grid().row;
                self.grid().move_to(row, 0);
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], _ignore: bool, action: char) {
        let private = intermediates.first().copied();

        match (action, private) {
            ('h' | 'l', Some(b'?')) => {
                for mode in params.iter().filter_map(|values| values.first().copied()) {
                    self.set_private_mode(mode, action == 'h');
                }
            }
            ('n' | 'c', _) => self.answer(action, params, private),
            // Sequences with a mark are settings this terminal has not.
            (_, Some(_)) => {}
            ('m', None) => self.set_attributes(params),
            (_, None) => {
                if !self.move_cursor(action, params) {
                    self.edit(action, params);
                }
            }
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        if !intermediates.is_empty() {
            return;
        }

        match byte {
            b'7' => {
                self.saved_style = self.style;
                self.grid().save_cursor();
            }
            b'8' => {
                self.style = self.saved_style;
                self.grid().restore_cursor();
            }
            b'D' => self.line_feed(),
            b'E' => {
                self.line_feed();
                let row = self.grid().row;
                self.grid().move_to(row, 0);
            }
            b'M' => {
                let blank = self.blank();
                self.grid().reverse_index(blank);
            }
            b'c' => self.reset(),
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        match params {
            [b"0" | b"2", title, ..] => self.title = String::from_utf8_lossy(title).into_owned(),
            [code, b"?", ..] => self.answer_color(code),
            _ => self.call = message_of(params).or(self.call.take()),
        }
    }
}

/// A line for the history without the blanks at its end: most lines are
/// far shorter than the screen is wide, and thousands are kept.
fn trimmed(mut line: Vec<Cell>) -> Vec<Cell> {
    let used = line.iter().rposition(|cell| *cell != Cell::BLANK).map_or(0, |last| last + 1);
    line.truncate(used);
    line.shrink_to_fit();
    line
}

impl Screen {
    pub fn new(rows: usize, cols: usize) -> Self {
        let state = State {
            main: Grid::new(rows, cols),
            alt: Grid::new(rows, cols),
            on_alt: false,
            style: Style::default(),
            saved_style: Style::default(),
            history: VecDeque::new(),
            modes: Modes::default(),
            cursor_shown: true,
            autowrap: true,
            title: String::new(),
            call: None,
            replies: Vec::new(),
            colors: [(0xbc, 0xbe, 0xc4), (0x1e, 0x1f, 0x22)],
        };
        Self { parser: vte::Parser::new(), state }
    }

    /// Takes what the program wrote. Returns what the terminal answers
    /// it (to questions such as "where is the cursor"), to be written
    /// back to the program.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.parser.advance(&mut self.state, bytes);
        std::mem::take(&mut self.state.replies)
    }

    /// The terminal's own text and background colours, which programs
    /// may ask for.
    pub fn set_colors(&mut self, text: (u8, u8, u8), background: (u8, u8, u8)) {
        self.state.colors = [text, background];
    }

    pub fn resize(&mut self, rows: usize, cols: usize) {
        let gone = self.state.main.resize(rows, cols);
        self.state.keep(gone);
        self.state.alt.resize(rows, cols);
    }

    /// Lines and columns.
    pub fn size(&self) -> (usize, usize) {
        (self.grid().rows(), self.grid().cols)
    }

    fn grid(&self) -> &Grid {
        if self.state.on_alt {
            &self.state.alt
        } else {
            &self.state.main
        }
    }

    /// How many lines can be scrolled back to. The alternate screen,
    /// which full-screen programs draw on, has no history.
    pub fn history_len(&self) -> usize {
        if self.state.on_alt {
            0
        } else {
            self.state.history.len()
        }
    }

    /// The `row`-th line shown when the view is `back` lines up in the
    /// history. Lines of the history end with their text.
    pub fn line(&self, row: usize, back: usize) -> &[Cell] {
        let back = back.min(self.history_len());
        let history = &self.state.history;

        match row < back {
            true => &history[history.len() - back + row],
            false => &self.grid().lines[(row - back).min(self.grid().rows() - 1)],
        }
    }

    /// Line and column of the cursor, when the program shows it.
    pub fn cursor(&self) -> Option<(usize, usize)> {
        self.state.cursor_shown.then(|| (self.grid().row, self.grid().col))
    }

    pub fn modes(&self) -> Modes {
        self.state.modes
    }

    /// The title the program gave the terminal.
    pub fn title(&self) -> &str {
        &self.state.title
    }

    /// Whether the program called its user since this was asked last, and
    /// what it said: nothing when it only rang the bell.
    pub fn take_call(&mut self) -> Option<String> {
        self.state.call.take()
    }

    /// Whether the program draws on the alternate screen.
    pub fn is_alternate(&self) -> bool {
        self.state.on_alt
    }

    /// Takes the lines that have scrolled off the main screen out of the
    /// history. A line that ends on the screen stays until it is off it.
    pub fn take_finished(&mut self) -> Vec<Line> {
        let history = &mut self.state.history;
        let open = history.iter().rev().take(MAX_JOINED).take_while(|row| goes_on(row)).count();
        let open = if open == MAX_JOINED { 0 } else { open };
        let rows: Vec<Vec<Cell>> = history.drain(..history.len() - open).collect();
        join(rows.iter().map(Vec::as_slice), None).lines
    }

    /// The lines on the screen down to the last one with text or the
    /// cursor, the first with what has scrolled off of it.
    pub fn shown(&self) -> Shown {
        let (grid, cursor) = (self.grid(), self.cursor());
        let written = grid.lines.iter().rposition(|row| row.iter().any(|cell| cell.ch != ' ')).map_or(0, |last| last + 1);
        let rows = written.max(cursor.map_or(0, |(row, _)| row + 1));
        let above = self.history_len();
        let history = self.state.history.iter().take(above).map(Vec::as_slice);
        join(history.chain(grid.lines[..rows].iter().map(Vec::as_slice)), cursor.map(|(row, column)| (above + row, column)))
    }

    /// The text on screen, a line each, without the spaces at their end.
    pub fn text(&self) -> Vec<String> {
        let line = |cells: &Vec<Cell>| cells.iter().filter(|cell| !cell.is_spacer()).map(|cell| cell.ch).collect::<String>().trim_end().to_string();
        self.grid().lines.iter().map(line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(rows: usize, cols: usize, written: &str) -> Screen {
        let mut screen = Screen::new(rows, cols);
        screen.feed(written.as_bytes());
        screen
    }

    #[test]
    fn text_goes_where_the_cursor_is_sent() {
        let screen = screen(4, 20, "one\r\ntwo\x1b[4;3Hfour\x1b[1;10Hend\x1b[2Aup?\x1b[H\x1b[2B\x1b[5Cx");
        assert_eq!(screen.text(), ["one      endup?", "two", "     x", "  four"]);
        assert_eq!(screen.cursor(), Some((2, 6)));
    }

    #[test]
    fn colours_and_styles_stay_with_the_cells() {
        let screen = screen(2, 30, "\x1b[1;31mE\x1b[0m \x1b[38;5;208mo\x1b[48;2;1;2;3mb\x1b[38:2::9:8:7mc\x1b[39;49;3;4md\x1b[7m\x1b[22;23;24me");
        let cells = screen.line(0, 0);
        assert_eq!((cells[0].style.fg, cells[0].style.bold), (Color::Indexed(1), true));
        assert_eq!(cells[1].style, Style::default());
        assert_eq!(cells[2].style.fg, Color::Indexed(208));
        assert_eq!((cells[3].style.fg, cells[3].style.bg), (Color::Indexed(208), Color::Rgb(1, 2, 3)));
        assert_eq!(cells[4].style.fg, Color::Rgb(9, 8, 7));
        assert_eq!((cells[5].style.fg, cells[5].style.bg, cells[5].style.italic, cells[5].style.underline), (Color::Default, Color::Default, true, true));
        assert_eq!((cells[6].style.inverse, cells[6].style.italic), (true, false));
    }

    #[test]
    fn lines_that_scroll_off_are_kept_and_shown_when_scrolled_back() {
        let mut screen = screen(2, 10, "a\r\nb\r\nc\r\nd");
        assert_eq!((screen.text(), screen.history_len()), (vec!["c".to_string(), "d".to_string()], 2));
        let shown = |screen: &Screen, row: usize, back: usize| screen.line(row, back)[0].ch;
        assert_eq!((shown(&screen, 0, 2), shown(&screen, 1, 2), shown(&screen, 0, 1), shown(&screen, 1, 1)), ('a', 'b', 'b', 'c'));
        assert_eq!(shown(&screen, 0, 99), 'a', "no further back than there is");
        screen.feed(b"\x1b[?1049h");
        assert_eq!((screen.history_len(), screen.is_alternate(), screen.text()[0].as_str()), (0, true, ""));
        screen.feed(b"full\x1b[?1049l");
        assert_eq!((screen.text()[1].as_str(), screen.cursor(), screen.history_len()), ("d", Some((1, 1)), 2), "the main screen is back as it was");
    }

    #[test]
    fn the_terminal_answers_what_programs_ask() {
        let mut screen = Screen::new(5, 20);
        screen.set_colors((200, 201, 202), (16, 17, 18));
        assert_eq!(screen.feed(b"\x1b[3;7H\x1b[6n"), b"\x1b[3;7R");
        assert_eq!(screen.feed(b"\x1b[c"), b"\x1b[?62;22c");
        assert_eq!(screen.feed(b"\x1b]11;?\x07"), b"\x1b]11;rgb:1010/1111/1212\x1b\\");
        assert_eq!(screen.feed(b"\x1b]10;?\x1b\\"), b"\x1b]10;rgb:c8c8/c9c9/caca\x1b\\");
        assert!(screen.feed(b"\x1b[?u\x1b[>q\x1b[?2026h\x1b[?1004h").is_empty(), "what it does not know it leaves unanswered");
        assert_eq!(screen.feed(b"\x1b]0;Claude\x07\x1b[?25l\x1b[?1h\x1b[?2004h"), b"");
        assert_eq!((screen.title(), screen.cursor()), ("Claude", None));
        assert_eq!(screen.modes(), Modes { app_cursor: true, bracketed_paste: true });
    }

    #[test]
    fn lines_of_the_history_keep_only_what_was_written() {
        let screen = screen(1, 200, "ab\r\n\r\n\x1b[41m \x1b[0m\r\nend");
        let kept: Vec<usize> = (1..=3).rev().map(|back| screen.line(0, back).len()).collect();
        assert_eq!(kept, [2, 0, 1], "a coloured blank is something written");
        assert!(screen.state.history.iter().all(|line| line.capacity() == line.len()));
    }

    #[test]
    fn wide_characters_take_two_cells_and_marks_none() {
        let screen = screen(1, 10, "a\u{4e2d}b\u{0301}c");
        let cells = screen.line(0, 0);
        assert_eq!((cells[1].ch, cells[2].is_spacer(), cells[3].ch, cells[4].ch), ('\u{4e2d}', true, 'b', 'c'));
        assert_eq!(screen.text()[0], "a\u{4e2d}bc");
    }

    #[test]
    fn a_full_screen_program_redraws_inside_a_region() {
        let mut screen = screen(4, 12, "title\r\n1\r\n2\r\nstatus\x1b[2;3r\x1b[3;1H\n3");
        assert_eq!(screen.text(), ["title", "2", "3", "status"]);
        assert_eq!(screen.history_len(), 0);
        screen.feed(b"\x1b[r\x1b[2;1H\x1b[M\x1b[1;1H\x1b[2K\x1b[4;1H\x1b[1P");
        assert_eq!(screen.text(), ["", "3", "status", ""]);
        screen.resize(3, 6);
        assert_eq!((screen.size(), screen.text()[1].as_str(), screen.history_len()), ((3, 6), "status", 1), "the line above went to the history");
    }
}
