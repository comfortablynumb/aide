//! The terminal of a program, shown as lines in a tool window: what a run
//! started in the Run window, what is debugged in the Debug window. What
//! has scrolled off its screen is output like any other. The lines still
//! on the screen stand behind it and are replaced whenever the program
//! writes, so that a question is seen, and answered where it ends. A
//! program that takes the whole screen is drawn as in a terminal.

use crate::ide::Ide;
use crate::run::Message;
use crate::term_session::{is_paste, size_of, TermPlace, TermSession};
use aide_process::PtySize;
use aide_runner::{Action, InTerminal, RunConfig};
use aide_term::{encode_key, Color, Line, Shown};
use aide_ui::{Key, KeyPress, Rect};
use std::collections::{BTreeMap, VecDeque};

/// Bytes taken at a time: fewer line ends than the terminal keeps lines.
const PIECE: usize = 4096;
/// The screen has at least this many lines, however low the window is: a
/// menu that is drawn again is then replaced as a whole.
const ROWS: u16 = 30;
/// Messages that are kept in place among the lines on the screen.
const NOTES: usize = 300;
const INSET: f32 = 12.0;
const INTERRUPT: u8 = 3;
/// Exit codes of programs that Ctrl+C ended: Windows, and a shell's.
const INTERRUPTED: [Option<i32>; 3] = [None, Some(-1_073_741_510), Some(130)];

/// The colours a program gave its lines; those in one colour, the text's
/// own, take no room here.
#[derive(Default)]
struct LineColors {
    /// Lines taken off the start of the output.
    dropped: usize,
    of: BTreeMap<usize, Box<[(usize, Color)]>>,
}

impl LineColors {
    fn set(&mut self, line: usize, colors: Vec<(usize, Color)>) {
        if !colors.is_empty() {
            self.of.insert(self.dropped + line, colors.into());
        }
    }

    fn get(&self, line: usize) -> &[(usize, Color)] {
        self.of.get(&(self.dropped + line)).map_or(&[], |colors| colors)
    }

    fn truncate(&mut self, lines: usize) {
        self.of.split_off(&(self.dropped + lines));
    }

    fn drop_first(&mut self, lines: usize) {
        self.dropped += lines;
        self.of = self.of.split_off(&self.dropped);
    }
}

/// A message that is not the program's, and the line of the program it
/// came before.
struct Note {
    before: usize,
    text: String,
}

#[derive(Default)]
pub(crate) struct Console {
    /// The terminal, while the program runs.
    pub(crate) session: Option<TermSession>,
    /// Where it is drawn, once its window was shown.
    pub(crate) area: Rect,
    /// Lines at the end of the output that may still change: those on the
    /// screen, and the messages between them.
    live: usize,
    /// Lines of the program that have scrolled off the screen.
    finished: usize,
    notes: VecDeque<Note>,
    colors: LineColors,
    /// The row of the output and the column the program writes at.
    pub(crate) cursor: Option<(usize, usize)>,
    /// The screen changed since its lines were put behind the output.
    stale: bool,
    /// Ctrl+C was sent to the program.
    interrupted: bool,
    /// Lines at the start of the terminal that are not the program's.
    foreign: usize,
}

impl Console {
    /// Forgets the program and the colours of its output.
    pub(crate) fn clear(&mut self) {
        *self = Self { area: self.area, ..Self::default() };
    }

    /// Takes the terminal of a program that was started; its first
    /// `foreign` lines are somebody else's.
    pub(crate) fn open(&mut self, session: TermSession, foreign: usize) {
        (self.session, self.foreign) = (Some(session), foreign);
    }

    pub(crate) fn colors_of(&self, line: usize) -> &[(usize, Color)] {
        self.colors.get(line)
    }

    /// The first lines of an output that grew too long were dropped.
    pub(crate) fn lines_dropped(&mut self, count: usize) {
        self.colors.drop_first(count);
    }

    /// Writes bytes to the program as if they were typed.
    pub(crate) fn type_in(&mut self, bytes: &[u8]) {
        if let Some(session) = self.session.as_mut() {
            session.write(bytes);
            self.interrupted |= bytes == [INTERRUPT];
        }
    }

    /// Types lines of text: the end of a line is the Enter key. False
    /// when no program runs here.
    pub(crate) fn send_text(&mut self, text: &str) -> bool {
        self.type_in(text.replace("\r\n", "\n").replace('\n', "\r").as_bytes());
        self.session.is_some()
    }

    /// The terminal of a program that takes the whole screen.
    pub(crate) fn full_screen(&self) -> Option<&TermSession> {
        self.session.as_ref().filter(|session| session.screen.is_alternate())
    }

    /// A program that fills the screen gets one of the size of the window.
    /// Others keep theirs: lines on a screen that gets narrower are cut.
    pub(crate) fn lay_out(&mut self, body: Rect, (line, cell): (f32, f32)) {
        self.area = Rect::new(body.x + INSET, body.y, (body.w - 2.0 * INSET).max(0.0), body.h);

        if let Some(session) = self.session.as_mut().filter(|session| session.screen.is_alternate()) {
            session.fit(self.area, line, cell);
        }
    }

    /// The lines on the screen that the program wrote.
    fn screen(&self) -> Option<Shown> {
        let mut shown = self.session.as_ref()?.screen.shown();
        let foreign = self.foreign.min(shown.lines.len());
        shown.lines.drain(..foreign);
        shown.cursor = shown.cursor.and_then(|(line, column)| Some((line.checked_sub(foreign)?, column)));
        Some(shown)
    }

    /// The line the program writes now, counted from its start.
    fn current_line(&self) -> usize {
        let on_screen = self.screen().map_or(0, |shown| shown.cursor.map_or(shown.lines.len(), |(line, _)| line));
        self.finished + on_screen
    }
}

/// Output that goes on in the terminal of a program.
pub(crate) trait Transcript {
    fn terminal(&mut self) -> &mut Console;
    fn line_count(&self) -> usize;
    /// Adds a line the program wrote.
    fn push_line(&mut self, text: String);
    /// What is added from now on may be taken back.
    fn mark(&mut self) {}
    /// Takes the last lines off, with what was recognised in them.
    fn take_back(&mut self, count: usize);

    /// Adds the lines of the program that follow those that are finished,
    /// with the messages between them. Returns how many of these there were.
    fn add_lines(&mut self, lines: Vec<Line>) -> usize {
        let (first, mut said) = (self.terminal().finished, 0);

        for (index, line) in lines.into_iter().enumerate() {
            said = self.add_notes(said, first + index);
            self.push_line(line.text);
            let row = self.line_count() - 1;
            self.terminal().colors.set(row, line.colors);
        }

        said
    }

    /// Adds the messages from number `said` on that came before `line`.
    fn add_notes(&mut self, mut said: usize, line: usize) -> usize {
        while let Some(text) = self.terminal().notes.get(said).filter(|note| note.before <= line).map(|note| note.text.clone()) {
            self.push_line(text);
            said += 1;
        }

        said
    }

    /// Adds a message where the program is writing: before the line it
    /// has not finished.
    fn say(&mut self, text: &str) {
        if self.terminal().session.is_none() {
            return text.lines().for_each(|line| self.push_line(line.to_string()));
        }

        let before = self.terminal().current_line();
        self.take_screen_back();
        let notes = &mut self.terminal().notes;
        notes.extend(text.lines().map(|line| Note { before, text: line.to_string() }));
        let old: Vec<Note> = notes.drain(..notes.len().saturating_sub(NOTES)).collect();
        old.into_iter().for_each(|note| self.push_line(note.text));
        self.show_screen();
    }

    /// Takes a part of what the program wrote to its terminal; false when
    /// nothing is left.
    fn take_written(&mut self) -> bool {
        let bytes = self.terminal().session.as_ref().map(|session| session.take_written(PIECE)).unwrap_or_default();
        self.written(&bytes);
        !bytes.is_empty()
    }

    /// Puts bytes the program wrote on its screen; lines that scroll off
    /// it are output for good.
    fn written(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }

        self.take_screen_back();
        let console = self.terminal();
        let Some(session) = console.session.as_mut() else {
            return;
        };
        session.feed(bytes);
        let finished = session.screen.take_finished();
        let foreign = console.foreign.min(finished.len());
        console.foreign -= foreign;
        let lines: Vec<Line> = finished.into_iter().skip(foreign).collect();
        let count = lines.len();
        let said = self.add_lines(lines);
        let console = self.terminal();
        console.notes.drain(..said);
        console.finished += count;
    }

    /// Takes the lines of the screen off the end of the output: others
    /// come before them.
    fn take_screen_back(&mut self) {
        let console = self.terminal();

        if console.stale || console.session.is_none() {
            return;
        }

        let live = std::mem::take(&mut console.live);
        console.stale = true;
        self.take_back(live);
        let left = self.line_count();
        self.terminal().colors.truncate(left);
    }

    /// Puts the lines on the screen of the program behind its output.
    fn show_screen(&mut self) {
        let console = self.terminal();

        if let Some(shown) = console.screen().filter(|_| console.stale) {
            self.put_screen(shown);
        }
    }

    fn put_screen(&mut self, shown: Shown) {
        self.mark();
        let live = shown.lines.len() + self.terminal().notes.len();
        let said = self.add_lines(shown.lines);
        self.add_notes(said, usize::MAX);
        let first = self.line_count().saturating_sub(live);
        let console = self.terminal();
        let between = |line: usize| console.notes.iter().filter(|note| note.before <= console.finished + line).count();
        console.cursor = shown.cursor.map(|(line, column)| (first + line + between(line), column));
        (console.live, console.stale) = (live, false);
    }

    /// The program has ended: what is on its screen is its last output.
    /// Returns whether Ctrl+C was what ended it.
    fn close_terminal(&mut self, code: Option<i32>) -> bool {
        while self.take_written() {}

        self.take_screen_back();

        if let Some(mut shown) = self.terminal().screen() {
            // The line the cursor was left on.
            shown.lines.pop_if(|line| line.text.is_empty());
            self.put_screen(shown);
        }

        let console = self.terminal();
        (console.live, console.cursor) = (0, None);
        console.session.take().is_some() && console.interrupted && INTERRUPTED.contains(&code)
    }
}

/// Whether a key is for a program that reads lines. The function keys,
/// Escape, the pages and the other shortcuts stay with the IDE.
fn is_typing(press: &KeyPress) -> bool {
    let modifiers = press.modifiers;
    let held = modifiers.ctrl || modifiers.alt || modifiers.meta;

    match press.key {
        // AltGr types characters too.
        Key::Char(_) | Key::Space if press.text.as_ref().is_some_and(|text| !text.is_empty()) => true,
        // Interrupt, and the end of the input.
        Key::Char('c' | 'd' | 'z') => modifiers.ctrl && !modifiers.shift && !modifiers.alt,
        Key::Char(_) | Key::Space => !held,
        Key::Up | Key::Down => !held && !modifiers.shift,
        Key::Enter | Key::Tab | Key::Backspace | Key::Delete | Key::Left | Key::Right | Key::Home | Key::End => !held,
        _ => false,
    }
}

fn is_ctrl(press: &KeyPress, letter: char) -> bool {
    press.key == Key::Char(letter) && press.modifiers.ctrl && !press.modifiers.alt && !press.modifiers.shift
}

impl Ide {
    /// Whether programs get a terminal, or plain pipes.
    pub(crate) fn wants_terminal(&self) -> bool {
        self.settings.project.run.terminal.or(self.settings.user.run.terminal).unwrap_or(true)
    }

    /// The terminal for the program of a configuration. Builds and tests
    /// are read as lines, and programs too when the settings say so.
    pub(crate) fn run_terminal(&self, config: &RunConfig) -> Option<InTerminal> {
        if config.action != Action::Run || !self.wants_terminal() {
            return None;
        }

        let size = self.program_size(&self.run.console);
        let (outbox, generation) = (self.run.outbox.clone(), self.run.generation);
        Some(InTerminal { size, opened: Box::new(move |pty, written| drop(outbox.send(Message::Opened(generation, (pty, size), written)))) })
    }

    /// The size of the terminal a program gets: as wide as its window or,
    /// before that was shown, as a tool window may be.
    pub(crate) fn program_size(&self, console: &Console) -> PtySize {
        let area = match console.area.w > 0.0 {
            true => console.area,
            false => Rect::new(0.0, 0.0, (self.size.x - 2.0 * INSET).max(0.0), f32::from(ROWS) * self.metrics.line),
        };
        let (rows, cols) = size_of(area, self.metrics.line, self.metrics.cell);
        PtySize { rows: (rows as u16).max(ROWS), cols: cols as u16 }
    }

    /// The place of the program that gets the keys, if one runs in the
    /// window that has the keyboard.
    fn typing_place(&self) -> Option<TermPlace> {
        [TermPlace::Run, TermPlace::Debug].into_iter().find(|place| self.term_focused(*place) && self.term(*place).is_some())
    }

    fn console_at(&mut self, place: TermPlace) -> &mut Console {
        match place {
            TermPlace::Debug => &mut self.debug.terminal,
            _ => &mut self.run.console,
        }
    }

    /// Keys while the Run or the Debug window has the keyboard and the
    /// program in it runs in a terminal; false for those of the IDE.
    pub(crate) fn console_key(&mut self, press: &KeyPress) -> bool {
        let Some(place) = self.typing_place() else {
            return false;
        };

        if self.term(place).is_some_and(|session| session.screen.is_alternate()) {
            return self.term_key(place, press);
        }

        let has_rows = place == TermPlace::Run && self.panels.get("run").is_some_and(|state| state.anchor.is_some());

        if has_rows && self.panel_copy_key("run", press) {
            return true;
        }

        if is_paste(press) || is_ctrl(press, 'v') {
            let text = self.services.clipboard.get().unwrap_or_default();
            let _ = self.paste_term(place, &text);
        } else if !is_typing(press) {
            return false;
        } else if let Some(bytes) = self.term(place).and_then(|session| encode_key(press, session.screen.modes())) {
            self.console_at(place).type_in(&bytes);
        }

        self.show_answer(place);
        true
    }

    /// Shows the end of the output, where what was typed appears.
    fn show_answer(&mut self, place: TermPlace) {
        match place {
            TermPlace::Debug => self.debug.ui.console_detached = false,
            _ => {
                self.drop_panel_selection("run");
                self.panels.entry("run".into()).or_default().detached = false;
            }
        }

        self.request_redraw();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ide::Focus;
    use crate::run::tests::{ide, run_to_end};
    use crate::run::ExitInfo;
    use aide_process::{MockProcessHost, MockPty, MockRun};
    use aide_runner::Stream;
    use aide_ui::{InputEvent, Modifiers};
    use std::sync::{Arc, Mutex};

    const APP: &str = "/w/target/debug/app";

    type Ptys = Arc<Mutex<Vec<Arc<MockPty>>>>;

    /// A project whose program writes `written` and then runs on.
    fn started(written: &str) -> (Ide, Ptys) {
        let host = MockProcessHost::new().on("cargo build", MockRun::ok("")).on(APP, MockRun { lasts: true, ..MockRun::ok(written) });
        let ptys = host.ptys.clone();
        let mut ide = ide(host);
        ide.run_command("run.run", serde_json::Value::Null).unwrap();
        until(&mut ide, |ide| ide.run.console.cursor.is_some());
        ide.focus = Focus::Panel("run".into());
        (ide, ptys)
    }

    /// Waits for what the workers of a program bring about.
    pub(crate) fn until(ide: &mut Ide, done: impl Fn(&Ide) -> bool) {
        for _ in 0..2000 {
            ide.tick();

            if done(ide) {
                return;
            }

            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        panic!("it did not happen");
    }

    fn lines(ide: &Ide) -> Vec<&str> {
        ide.run.output.iter().filter(|line| line.stream != Stream::Info).map(|line| line.text.as_str()).collect()
    }

    fn press(ide: &mut Ide, key: Key, modifiers: Modifiers) {
        ide.handle_input(InputEvent::Key(KeyPress { key, modifiers, text: None }));
    }

    fn typed(ptys: &Ptys) -> String {
        ptys.lock().unwrap()[0].typed()
    }

    #[test]
    fn a_question_is_shown_and_answered_where_it_ends() {
        let (mut ide, ptys) = started("Hello\nNumber: ");
        assert_eq!((lines(&ide), ide.run.console.cursor.map(|(_, column)| column)), (vec!["Hello", "Number:"], Some(8)));

        for key in [Key::Char('4'), Key::Char('2'), Key::Backspace, Key::Enter] {
            press(&mut ide, key, Modifiers::NONE);
        }

        press(&mut ide, Key::Char('d'), Modifiers::CTRL);
        assert_eq!(typed(&ptys), "42\x7f\r\x04");
        ide.run.written(b"42\r\nTwice: 84\r\n");
        ide.run.show_screen();
        assert_eq!(lines(&ide), ["Hello", "Number: 42", "Twice: 84", ""], "what it writes now goes on in the same line");
        assert!(ide.run.send_input("7\n") && typed(&ptys).ends_with("7\r"), "a tool presses Enter as well");
    }

    #[test]
    fn shortcuts_stay_with_the_ide_and_ctrl_c_ends_the_program() {
        let (mut ide, ptys) = started("waiting");
        press(&mut ide, Key::Escape, Modifiers::NONE);
        assert_eq!((typed(&ptys).as_str(), ide.focus == Focus::Editor), ("", true));
        ide.focus = Focus::Panel("run".into());
        let rows = ide.panels.entry("run".into()).or_default();
        (rows.anchor, rows.selected) = (Some(1), Some(2));
        press(&mut ide, Key::Char('c'), Modifiers::CTRL);
        assert_eq!((typed(&ptys).as_str(), ide.services.clipboard.get().unwrap().lines().count()), ("", 2), "selected rows are copied");
        press(&mut ide, Key::Char('c'), Modifiers::CTRL);
        assert_eq!(typed(&ptys), "\x03");
        press(&mut ide, Key::Char('v'), Modifiers::CTRL);
        assert!(typed(&ptys).ends_with("waiting"), "what was copied is pasted");
        assert!(ide.run.close_terminal(Some(130)), "it ended because of Ctrl+C");
    }

    #[test]
    fn output_that_is_drawn_again_is_shown_once_with_its_places_and_colours() {
        let (mut ide, _) = started("10%\r");
        ide.run.written(b"50%\r100%\r\n\x1b[31mpanic\x1b[0m at src/main.rs:3:5\r\n");
        ide.run.show_screen();
        let problems = ide.run.problems.len();
        assert_eq!(lines(&ide)[..2], ["100%", "panic at src/main.rs:3:5"]);
        let row = ide.run.output.iter().position(|line| line.text.starts_with("panic")).unwrap();
        assert_eq!(ide.run.console.colors_of(row), [(0, Color::Indexed(1)), (6, Color::Default)]);

        for number in 0..40 {
            ide.run.written(format!("line {number}\r\n").as_bytes());
            ide.run.show_screen();
        }

        assert_eq!((lines(&ide).len(), lines(&ide)[2], lines(&ide)[41], ide.run.problems.len()), (43, "line 0", "line 39", problems));
        assert_eq!(ide.run.console.colors_of(row).len(), 2, "the line has scrolled off the screen, with its colours");
    }

    #[test]
    fn the_last_output_stays_when_the_program_ends() {
        let host =
            MockProcessHost::new().on("cargo build", MockRun::ok("")).on(APP, MockRun { stderr: "bye\n".into(), status: 3, ..MockRun::ok("one\ntwo\n") });
        let mut ide = ide(host);
        ide.run_command("run.run", serde_json::Value::Null).unwrap();
        run_to_end(&mut ide);
        assert_eq!((lines(&ide), ide.run.last_exit), (vec!["one", "two", "bye"], Some(ExitInfo { code: Some(3), stopped: false })));
        assert!(ide.run.console.session.is_none() && !ide.run.send_input("x"));
    }

    #[test]
    fn a_program_can_be_read_through_pipes_when_the_settings_say_so() {
        let host = MockProcessHost::new().on("cargo build", MockRun::ok("")).on(APP, MockRun::ok("one\n"));
        let ptys = host.ptys.clone();
        let mut ide = ide(host);
        ide.settings.project.run.terminal = Some(false);
        ide.run_command("run.run", serde_json::Value::Null).unwrap();
        run_to_end(&mut ide);
        assert_eq!((lines(&ide), ptys.lock().unwrap().len()), (vec!["one"], 0));
    }

    #[test]
    fn a_program_that_takes_the_screen_gets_the_size_of_the_window_and_all_keys() {
        let (mut ide, ptys) = started("\x1b[?1049hmenu");
        let (line, cell) = (ide.metrics.line, ide.metrics.cell);
        ide.run.console.lay_out(Rect::new(0.0, 0.0, 60.0 * cell + 2.0 * INSET, 12.0 * line), (line, cell));
        assert_eq!(ptys.lock().unwrap()[0].sizes.lock().unwrap().last(), Some(&PtySize { rows: 12, cols: 60 }));
        press(&mut ide, Key::Escape, Modifiers::NONE);
        press(&mut ide, Key::PageDown, Modifiers::NONE);
        assert_eq!(typed(&ptys), "\x1b\x1b[6~");
    }
}
