//! A program running in a terminal inside the window: its screen, what
//! is typed into it and what it writes. The Agent tab shows one, the
//! Terminal tool window one per tab.

use crate::ide::{Focus, Ide};
use crate::place_selection::PlaceSelection;
use aide_process::{CommandSpec, PtySize, SharedPty};
use aide_term::{encode_key, encode_paste, Screen};
use aide_ui::{Key, KeyPress, Modifiers, Rect};
use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// The size of a terminal before it was laid out.
const FIRST_SIZE: (usize, usize) = (30, 100);

/// Where a terminal is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TermPlace {
    /// Over the editor area, in the Agent tab.
    Agent,
    /// In the active tab of the Terminal tool window.
    Shell,
}

impl TermPlace {
    /// The tool window that has the keyboard when the terminal does.
    pub(crate) fn window(self) -> &'static str {
        match self {
            TermPlace::Agent => "agent",
            TermPlace::Shell => "terminal",
        }
    }
}

enum TermEvent {
    Output(Vec<u8>),
    Exited(Option<i32>),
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
    inbox: Receiver<TermEvent>,
}

impl TermSession {
    /// Sends bytes to the program, as if typed.
    pub(crate) fn write(&mut self, bytes: &[u8]) {
        if let Some(input) = self.input.as_mut().filter(|_| self.exited.is_none()) {
            let _ = input.write_all(bytes).and_then(|()| input.flush());
        }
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
        let events: Vec<TermEvent> = self.inbox.try_iter().collect();
        let any = !events.is_empty();

        for event in events {
            match event {
                TermEvent::Output(bytes) => self.feed(&bytes),
                TermEvent::Exited(code) => self.exited = Some(code),
            }
        }

        any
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
fn size_of(area: Rect, line: f32, cell: f32) -> (usize, usize) {
    if area.w <= 0.0 || area.h <= 0.0 {
        return FIRST_SIZE;
    }

    (((area.h / line).floor() as usize).max(2), ((area.w / cell).floor() as usize).max(10))
}

/// Reads what the program writes until its terminal closes.
fn pump(mut output: Box<dyn Read + Send>, report: impl Fn(TermEvent)) {
    let mut buffer = [0u8; 8192];

    while let Ok(count) = output.read(&mut buffer) {
        if count == 0 {
            break;
        }

        report(TermEvent::Output(buffer[..count].to_vec()));
    }
}

fn is_paste(press: &KeyPress) -> bool {
    let modifiers = press.modifiers;
    let letter_v = matches!(press.key, Key::Char('v' | 'V'));
    (letter_v && (modifiers.meta || modifiers.ctrl && modifiers.shift)) || (press.key == Key::Insert && modifiers.shift)
}

/// Keys that stay shortcuts of the IDE while a terminal has the
/// keyboard. Programs in the Terminal tool window (`htop`, `mc`) get the
/// function keys pressed alone.
fn is_shortcut(press: &KeyPress, place: TermPlace) -> bool {
    let modifiers = press.modifiers;
    let held = modifiers.ctrl || modifiers.alt || modifiers.shift;
    let of_place = match press.key {
        Key::F(_) => place == TermPlace::Agent || held,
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
        }
    }

    pub(crate) fn term_mut(&mut self, place: TermPlace) -> Option<&mut TermSession> {
        match place {
            TermPlace::Agent => self.agent.term.session.as_mut(),
            TermPlace::Shell => self.terminal.tabs.active_mut(),
        }
    }

    /// Where the terminal is drawn.
    pub(crate) fn term_rect(&self, place: TermPlace) -> Rect {
        match place {
            TermPlace::Agent => self.agent.page.rects.term,
            TermPlace::Shell => self.terminal.tabs.area,
        }
    }

    pub(crate) fn term_focused(&self, place: TermPlace) -> bool {
        self.focus == Focus::Panel(place.window().into())
    }

    /// Starts a program in a terminal of the size it will have.
    pub(crate) fn spawn_term(&self, spec: &CommandSpec, place: TermPlace) -> Result<TermSession, String> {
        let (rows, cols) = size_of(self.term_rect(place), self.metrics.line, self.metrics.cell);
        let size = PtySize { rows: rows as u16, cols: cols as u16 };
        let pty = self.services.processes.spawn_pty(spec, size).map_err(|error| error.to_string())?;
        let mut screen = Screen::new(rows, cols);
        let (text, background) = (self.theme.text, self.theme.editor_bg);
        screen.set_colors((text.r, text.g, text.b), (background.r, background.g, background.b));
        let (outbox, inbox) = channel();
        self.watch_term(pty.clone(), outbox);
        let (input, started_ms) = (pty.take_input(), self.services.clock.now_ms());
        Ok(TermSession { input, screen, scroll: 0, selection: None, exited: None, name: String::new(), started_ms, inbox, pty })
    }

    /// Reports what the program writes and its end, each from a worker
    /// of its own: on Windows the output only ends after the wait.
    fn watch_term(&self, pty: SharedPty, outbox: Sender<TermEvent>) {
        let reporter = |outbox: Sender<TermEvent>, waker: Arc<dyn Fn() + Send + Sync>| {
            move |event| {
                let _ = outbox.send(event);
                waker();
            }
        };
        let (on_output, on_exit) = (reporter(outbox.clone(), self.waker.clone()), reporter(outbox, self.waker.clone()));

        if let Some(output) = pty.take_output() {
            self.services.background.spawn(Box::new(move || pump(output, on_output)));
        }

        self.services.background.spawn(Box::new(move || on_exit(TermEvent::Exited(pty.wait()))));
    }

    /// Scrolls a terminal through its history; false without one.
    pub(crate) fn scroll_term(&mut self, place: TermPlace, delta: isize) -> bool {
        let Some(session) = self.term_mut(place) else {
            return false;
        };

        if place == TermPlace::Shell && session.screen.is_alternate() {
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
        };
        self.term_mut(place).filter(|session| session.is_running()).ok_or_else(|| nothing.to_string())
    }

    /// Types `text` into a terminal, as a paste when the program tells
    /// pastes from typing.
    pub fn paste_term(&mut self, place: TermPlace, text: &str) -> Result<(), String> {
        let session = self.running_term(place)?;
        let bytes = encode_paste(text, session.screen.modes());
        session.write(&bytes);
        session.scroll = 0;
        Ok(())
    }

    /// Sends `text` to the program exactly as given: control characters
    /// and escape sequences included.
    pub fn send_term(&mut self, place: TermPlace, text: &str) -> Result<(), String> {
        let session = self.running_term(place)?;
        session.write(text.as_bytes());
        session.scroll = 0;
        Ok(())
    }

    /// Keys while a terminal has the keyboard. Everything goes to the
    /// program, but: copying a selection, pasting (Ctrl+Shift+V,
    /// Shift+Insert, Cmd+V), and the IDE's own shortcuts.
    pub(crate) fn term_key(&mut self, place: TermPlace, press: &KeyPress) -> bool {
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
                session.write(&bytes);
                (session.scroll, session.selection) = (0, None);
            }
        }

        self.request_redraw();
        true
    }
}
