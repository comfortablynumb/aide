//! A program running in a terminal inside the window: its screen, what
//! is typed into it and what it writes. The Agent tab shows one, the
//! Terminal tool window one per tab.

use crate::ide::{Focus, Ide};
use crate::place_selection::PlaceSelection;
use aide_process::{byte_queue, read_to_queue, wait_heard, ByteReceiver, ByteSender, CommandSpec, PtySize, SharedPty};
use aide_term::{encode_key, encode_paste, Screen};
use aide_ui::{Key, KeyPress, Modifiers, Rect};
use std::io::Write;
use std::sync::mpsc::{channel, Receiver, Sender};

/// The size of a terminal before it was laid out.
pub(crate) const FIRST_SIZE: (usize, usize) = (30, 100);

/// Where a terminal is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermPlace {
    /// Over the editor area, in the Agent tab.
    Agent,
    /// In the active tab of the Terminal tool window.
    Shell,
    /// In the Run tool window: the program of the run.
    Run,
    /// In the console of the Debug tool window: the program debugged.
    Debug,
}

impl TermPlace {
    /// The tool window that has the keyboard when the terminal does.
    pub(crate) fn window(self) -> &'static str {
        match self {
            TermPlace::Agent => "agent",
            TermPlace::Shell => "terminal",
            TermPlace::Run => "run",
            TermPlace::Debug => "debug",
        }
    }
}

/// A program running in a terminal.
pub struct TermSession {
    pty: SharedPty,
    input: Option<Box<dyn Write + Send>>,
    pub screen: Screen,
    /// Lines the view is scrolled back into the history.
    pub scroll: usize,
    /// The text selected with the mouse.
    pub(crate) selection: Option<PlaceSelection>,
    /// Set when the program has ended: its exit code, if it has one.
    pub exited: Option<Option<i32>>,
    /// The name of the program or the agent.
    pub name: String,
    pub started_ms: u64,
    /// When something was last typed to it.
    pub(crate) typed_ms: u64,
    /// A line was sent to it that nobody took note of yet.
    pub(crate) sent_line: bool,
    /// What the program wrote and was not taken yet.
    written: ByteReceiver,
    /// The exit code, when the program has ended.
    ended: Receiver<Option<i32>>,
}

impl TermSession {
    /// Sends bytes to the program, as if typed.
    pub(crate) fn write(&mut self, bytes: &[u8]) {
        if let Some(input) = self.input.as_mut().filter(|_| self.exited.is_none()) {
            let _ = input.write_all(bytes).and_then(|()| input.flush());
        }
    }

    /// Sends what the user typed or pasted; the view goes to the end.
    fn type_in(&mut self, bytes: &[u8], now: u64) {
        self.write(bytes);
        (self.scroll, self.typed_ms) = (0, now);
        self.sent_line |= bytes.ends_with(b"\r");
    }

    /// Takes what the program wrote and answers what it asked.
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        let reply = self.screen.feed(bytes);

        if !reply.is_empty() {
            self.write(&reply);
        }
    }

    /// Takes what was reported since the last time; false for nothing.
    pub(crate) fn drain(&mut self) -> bool {
        let running = self.is_running();
        // Looked at first: the last output was written before the end.
        let ended = self.notice_end().is_some();
        let written = self.take_written(usize::MAX);
        self.feed(&written);
        (running && ended) || !written.is_empty()
    }

    /// The exit code once the program has ended, if it has one.
    pub(crate) fn notice_end(&mut self) -> Option<Option<i32>> {
        self.exited = self.ended.try_recv().ok().or(self.exited);
        self.exited
    }

    /// What the program wrote since it was last taken, `most` bytes of it.
    pub(crate) fn take_written(&self, most: usize) -> Vec<u8> {
        self.written.take(most)
    }

    /// Gives the terminal the size of `area`, if that changed; `line`
    /// and `cell` are the sizes of a line and of a character.
    pub(crate) fn fit(&mut self, area: Rect, line: f32, cell: f32) {
        let (rows, cols) = size_of(area, line, cell);

        if self.screen.size() != (rows, cols) {
            self.screen.resize(rows, cols);
            self.pty.resize(PtySize { rows: rows as u16, cols: cols as u16 });
            self.scroll = self.scroll.min(self.screen.history_len());
        }
    }

    pub(crate) fn kill(&self) {
        self.pty.kill();
    }

    /// Lets a program run that was started held.
    pub(crate) fn release(&self) {
        self.pty.release();
    }

    pub fn is_running(&self) -> bool {
        self.exited.is_none()
    }

    /// Whether the program has ended, and how to go on.
    pub fn status(&self) -> String {
        match self.exited {
            None => "running in a terminal".to_string(),
            Some(Some(code)) => format!("ended (exit code {code}) \u{2014} Enter starts it again"),
            Some(None) => "ended \u{2014} Enter starts it again".to_string(),
        }
    }

    /// The wheel over a program that fills the screen, such as a pager:
    /// there is no history to go through, so it gets the arrow keys.
    fn send_arrows(&mut self, delta: isize) {
        let key = if delta < 0 { Key::Up } else { Key::Down };
        let press = KeyPress { key, modifiers: Modifiers::NONE, text: None };

        if let Some(bytes) = encode_key(&press, self.screen.modes()) {
            self.write(&bytes.repeat(delta.unsigned_abs()));
        }
    }
}

/// Lines and columns of text that fit in `area`.
pub(crate) fn size_of(area: Rect, line: f32, cell: f32) -> (usize, usize) {
    if area.w <= 0.0 || area.h <= 0.0 {
        return FIRST_SIZE;
    }

    (((area.h / line).floor() as usize).max(2), ((area.w / cell).floor() as usize).max(10))
}

pub(crate) fn is_paste(press: &KeyPress) -> bool {
    let modifiers = press.modifiers;
    let letter_v = matches!(press.key, Key::Char('v' | 'V'));
    (letter_v && (modifiers.meta || modifiers.ctrl && modifiers.shift)) || (press.key == Key::Insert && modifiers.shift)
}

/// Keys that stay shortcuts of the IDE while a terminal has the
/// keyboard. Programs in the tool windows (`htop`, `mc`) get the function
/// keys pressed alone, but those of the debugger go on working.
fn is_shortcut(press: &KeyPress, place: TermPlace) -> bool {
    let modifiers = press.modifiers;
    let held = modifiers.ctrl || modifiers.alt || modifiers.shift;
    let of_place = match press.key {
        Key::F(_) => matches!(place, TermPlace::Agent | TermPlace::Debug) || held,
        Key::Char('0'..='9') => place == TermPlace::Shell && modifiers.alt && !modifiers.ctrl,
        // Shows and hides the terminal in the VS Code preset.
        Key::Char('`') => place == TermPlace::Shell && modifiers.ctrl,
        _ => false,
    };
    of_place || modifiers.meta || modifiers.ctrl && modifiers.shift
}

impl Ide {
    pub(crate) fn term(&self, place: TermPlace) -> Option<&TermSession> {
        match place {
            TermPlace::Agent => self.agent.term.session.as_ref(),
            TermPlace::Shell => self.terminal.tabs.active(),
            TermPlace::Run => self.run.console.session.as_ref(),
            TermPlace::Debug => self.debug.terminal.session.as_ref(),
        }
    }

    pub(crate) fn term_mut(&mut self, place: TermPlace) -> Option<&mut TermSession> {
        match place {
            TermPlace::Agent => self.agent.term.session.as_mut(),
            TermPlace::Shell => self.terminal.tabs.active_mut(),
            TermPlace::Run => self.run.console.session.as_mut(),
            TermPlace::Debug => self.debug.terminal.session.as_mut(),
        }
    }

    /// Where the terminal is drawn.
    pub(crate) fn term_rect(&self, place: TermPlace) -> Rect {
        match place {
            TermPlace::Agent => self.agent.page.rects.term,
            TermPlace::Shell => self.terminal.tabs.area,
            TermPlace::Run => self.run.console.area,
            TermPlace::Debug => self.debug.terminal.area,
        }
    }

    pub(crate) fn term_focused(&self, place: TermPlace) -> bool {
        let shown = place != TermPlace::Debug || self.debug.ui.view == crate::debug::DebugView::Console;
        shown && self.focus == Focus::Panel(place.window().into())
    }

    /// Starts a program in a terminal of the size it will have.
    pub(crate) fn spawn_term(&self, spec: &CommandSpec, place: TermPlace) -> Result<TermSession, String> {
        let (rows, cols) = size_of(self.term_rect(place), self.metrics.line, self.metrics.cell);
        let size = PtySize { rows: rows as u16, cols: cols as u16 };
        let pty = self.services.processes.spawn_pty(spec, size).map_err(|error| error.to_string())?;
        Ok(self.term_on(pty, size))
    }

    /// Follows a program that was started in `pty`.
    pub(crate) fn term_on(&self, pty: SharedPty, size: PtySize) -> TermSession {
        let ((writer, written), (outbox, ended)) = (byte_queue(), channel());
        self.watch_term(pty.clone(), writer, outbox);
        TermSession { ended, ..self.term_over(pty, size, written) }
    }

    /// The screen of a program that runs in `pty`. Who reads what it
    /// writes into the queue also has to notice its end.
    pub(crate) fn term_over(&self, pty: SharedPty, size: PtySize, written: ByteReceiver) -> TermSession {
        let mut screen = Screen::new(size.rows.into(), size.cols.into());
        let (text, background) = (self.theme.text, self.theme.editor_bg);
        screen.set_colors((text.r, text.g, text.b), (background.r, background.g, background.b));
        let (input, started_ms, ended) = (pty.take_input(), self.services.clock.now_ms(), channel().1);
        let (name, typed_ms, sent_line) = (String::new(), 0, false);
        TermSession { input, screen, scroll: 0, selection: None, exited: None, name, started_ms, typed_ms, sent_line, written, ended, pty }
    }

    /// Passes on what the program writes and its end, each from a worker
    /// of its own: on Windows the output only ends after the wait.
    fn watch_term(&self, pty: SharedPty, writer: ByteSender, outbox: Sender<Option<i32>>) {
        let (reading, read) = channel();

        if let Some(output) = pty.take_output() {
            let waker = self.waker.clone();
            self.services.background.spawn(Box::new(move || {
                read_to_queue(output, &writer, || waker());
                drop(reading);
            }));
        }

        let waker = self.waker.clone();
        self.services.background.spawn(Box::new(move || {
            let _ = outbox.send(wait_heard(pty.as_ref(), &read));
            waker();
        }));
    }

    /// Scrolls a terminal through its history; false without one.
    pub(crate) fn scroll_term(&mut self, place: TermPlace, delta: isize) -> bool {
        let Some(session) = self.term_mut(place) else {
            return false;
        };

        if place != TermPlace::Agent && session.screen.is_alternate() {
            session.send_arrows(delta);
        } else {
            let back = (session.scroll as isize - delta).clamp(0, session.screen.history_len() as isize);
            session.scroll = back as usize;
        }

        self.request_redraw();
        true
    }

    fn running_term(&mut self, place: TermPlace) -> Result<&mut TermSession, String> {
        let nothing = match place {
            TermPlace::Agent => "no agent is running in a terminal",
            TermPlace::Shell => "no terminal tab is open",
            TermPlace::Run => "no program is running",
            TermPlace::Debug => "no program is debugged in a terminal",
        };
        self.term_mut(place).filter(|session| session.is_running()).ok_or_else(|| nothing.to_string())
    }

    /// Types `text` into a terminal, as a paste when the program tells
    /// pastes from typing.
    pub fn paste_term(&mut self, place: TermPlace, text: &str) -> Result<(), String> {
        let now = self.services.clock.now_ms();
        let session = self.running_term(place)?;
        session.type_in(&encode_paste(text, session.screen.modes()), now);
        Ok(())
    }

    /// Sends `text` to the program exactly as given: control characters
    /// and escape sequences included.
    pub fn send_term(&mut self, place: TermPlace, text: &str) -> Result<(), String> {
        let now = self.services.clock.now_ms();
        self.running_term(place)?.type_in(text.as_bytes(), now);
        Ok(())
    }

    /// Keys while a terminal has the keyboard. Everything goes to the
    /// program, but: copying a selection, pasting (Ctrl+Shift+V,
    /// Shift+Insert, Cmd+V), and the IDE's own shortcuts.
    pub(crate) fn term_key(&mut self, place: TermPlace, press: &KeyPress) -> bool {
        let now = self.services.clock.now_ms();

        if self.term_copy_key(place, press) {
            return true;
        }

        if is_paste(press) {
            let text = self.services.clipboard.get().unwrap_or_default();
            let _ = self.paste_term(place, &text);
        } else if is_shortcut(press, place) {
            return false;
        } else if let Some(session) = self.term_mut(place) {
            if let Some(bytes) = encode_key(press, session.screen.modes()) {
                session.type_in(&bytes, now);
                session.selection = None;
            }
        }

        self.request_redraw();
        true
    }
}
