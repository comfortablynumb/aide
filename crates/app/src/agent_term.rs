//! A coding agent's own program (Claude Code, Codex, ...) run in a
//! terminal inside the Agent tab, so that everything its interface
//! offers can be used.

use crate::ide::{Focus, Ide};
use aide_process::{CommandSpec, PtySize, SharedPty};
use aide_term::{encode_key, encode_paste, Screen};
use aide_ui::{Key, KeyPress, Rect};
use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};

/// The size of the terminal before the page was laid out.
const FIRST_SIZE: (usize, usize) = (30, 100);
/// While the program writes and the files are in view, open files are
/// read again from disk this often: the agent changes them itself.
const RELOAD_EVERY_MS: u64 = 1500;
/// Room left around the terminal.
const INSET: f32 = 8.0;

pub(crate) enum TermEvent {
    Output(Vec<u8>),
    Exited(Option<i32>),
}

/// A program running in the terminal of the Agent tab.
pub struct TermSession {
    pty: SharedPty,
    input: Option<Box<dyn Write + Send>>,
    pub screen: Screen,
    /// Lines the view is scrolled back into the history.
    pub scroll: usize,
    /// The text selected with the mouse.
    pub(crate) selection: Option<crate::term_select::TermSelection>,
    /// Set when the program has ended: its exit code, if it has one.
    pub exited: Option<Option<i32>>,
    /// The agent's name.
    pub name: String,
}

impl TermSession {
    /// Sends bytes to the program, as if typed.
    fn write(&mut self, bytes: &[u8]) {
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

    /// Gives the terminal a new size, if it changed.
    fn resize(&mut self, rows: usize, cols: usize) {
        if self.screen.size() != (rows, cols) {
            self.screen.resize(rows, cols);
            self.pty.resize(PtySize { rows: rows as u16, cols: cols as u16 });
            self.scroll = self.scroll.min(self.screen.history_len());
        }
    }

    /// What the header says about the program.
    pub fn status(&self) -> String {
        match self.exited {
            None => "running in a terminal".to_string(),
            Some(Some(code)) => format!("ended (exit code {code}) \u{2014} Enter starts it again"),
            Some(None) => "ended \u{2014} Enter starts it again".to_string(),
        }
    }
}

/// The terminal of the Agent tab and the channel its program reports on.
pub struct TermState {
    pub session: Option<TermSession>,
    /// The program wrote something since the open files were last read
    /// from disk: it may have changed them.
    files_stale: bool,
    reloaded_ms: u64,
    generation: u64,
    inbox: Receiver<(u64, TermEvent)>,
    outbox: Sender<(u64, TermEvent)>,
}

impl Default for TermState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self { session: None, files_stale: false, reloaded_ms: 0, generation: 0, inbox, outbox }
    }
}

impl TermState {
    /// A program is running in the terminal.
    pub fn is_running(&self) -> bool {
        self.session.as_ref().is_some_and(|session| session.exited.is_none())
    }
}

/// Lines and columns of text that fit in `area`.
fn size_of(area: Rect, line: f32, cell: f32) -> (usize, usize) {
    if area.w <= 0.0 || area.h <= 0.0 {
        return FIRST_SIZE;
    }

    (((area.h / line).floor() as usize).max(2), ((area.w / cell).floor() as usize).max(10))
}

/// Where the terminal is drawn in the page, under its header.
pub(crate) fn terminal_rect(area: Rect, header: Rect) -> Rect {
    let top = header.bottom() + INSET;
    Rect::new(area.x + INSET, top, (area.w - 2.0 * INSET).max(0.0), (area.bottom() - top - INSET).max(0.0))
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

impl Ide {
    /// Starts `command` in the terminal of the Agent tab.
    pub(crate) fn start_agent_terminal(&mut self, command: &[String]) -> Result<(), String> {
        let Some((program, args)) = command.split_first() else {
            return Err("the agent's command is empty".to_string());
        };
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("open a folder before starting the agent")?;
        let found = self.services.processes.find_program(program).unwrap_or_else(|| program.clone());
        let spec = CommandSpec::new(&found).args(args.iter().cloned()).cwd(root);
        let (rows, cols) = size_of(self.agent.page.rects.term, self.metrics.line, self.metrics.cell);
        let size = PtySize { rows: rows as u16, cols: cols as u16 };
        let pty = self.services.processes.spawn_pty(&spec, size).map_err(|error| format!("could not start the agent: {error}"))?;
        let mut screen = Screen::new(rows, cols);
        let (text, background) = (self.theme.text, self.theme.editor_bg);
        screen.set_colors((text.r, text.g, text.b), (background.r, background.g, background.b));
        let term = &mut self.agent.term;
        term.generation += 1;
        let session =
            TermSession { input: pty.take_input(), screen, scroll: 0, selection: None, exited: None, name: crate::agents::name_of(command), pty: pty.clone() };
        term.session = Some(session);
        self.watch_agent_terminal(pty);
        self.request_redraw();
        Ok(())
    }

    /// Reports what the program writes and its end, each from a worker
    /// of its own: on Windows the output only ends after the wait.
    fn watch_agent_terminal(&mut self, pty: SharedPty) {
        let term = &self.agent.term;
        let (generation, waker) = (term.generation, self.waker.clone());
        let reporter = |outbox: Sender<(u64, TermEvent)>, waker: std::sync::Arc<dyn Fn() + Send + Sync>| {
            move |event| {
                let _ = outbox.send((generation, event));
                waker();
            }
        };
        let (on_output, on_exit) = (reporter(term.outbox.clone(), waker.clone()), reporter(term.outbox.clone(), waker));

        if let Some(output) = pty.take_output() {
            self.services.background.spawn(Box::new(move || pump(output, on_output)));
        }

        self.services.background.spawn(Box::new(move || on_exit(TermEvent::Exited(pty.wait()))));
    }

    /// Stops the program in the terminal and takes the terminal away.
    pub(crate) fn stop_agent_terminal(&mut self) {
        if let Some(session) = self.agent.term.session.take() {
            session.pty.kill();
            self.agent.term.generation += 1;
            self.set_status(format!("{} stopped", session.name));
            self.request_redraw();
        }
    }

    /// Takes what the program wrote since the last frame.
    pub(crate) fn drain_agent_terminal(&mut self) {
        let term = &mut self.agent.term;
        let events: Vec<TermEvent> = term.inbox.try_iter().filter(|(generation, _)| *generation == term.generation).map(|(_, event)| event).collect();

        if let Some(session) = term.session.as_mut().filter(|_| !events.is_empty()) {
            for event in events {
                match event {
                    TermEvent::Output(bytes) => session.feed(&bytes),
                    TermEvent::Exited(code) => session.exited = Some(code),
                }
            }

            term.files_stale = true;
            self.request_redraw();
        }

        self.reload_files_the_agent_changed();
    }

    /// The agent in the terminal edits files on disk itself: once the
    /// files are in view again, unmodified open ones show what is there.
    fn reload_files_the_agent_changed(&mut self) {
        let now = self.services.clock.now_ms();
        let term = &mut self.agent.term;

        if term.files_stale && !self.agent.page.shown && now.saturating_sub(term.reloaded_ms) >= RELOAD_EVERY_MS {
            (term.files_stale, term.reloaded_ms) = (false, now);
            self.reload_clean_tabs();
        }
    }

    /// Fits the terminal to the page.
    pub(crate) fn layout_agent_terminal(&mut self) {
        let (line, cell) = (self.metrics.line, self.metrics.cell);
        let area = self.agent.page.rects.term;

        if let Some(session) = self.agent.term.session.as_mut() {
            let (rows, cols) = size_of(area, line, cell);
            session.resize(rows, cols);
        }
    }

    /// Scrolls the terminal through its history; false without one.
    pub(crate) fn scroll_agent_terminal(&mut self, delta: isize) -> bool {
        let Some(session) = self.agent.term.session.as_mut() else {
            return false;
        };
        let back = (session.scroll as isize - delta).clamp(0, session.screen.history_len() as isize);
        session.scroll = back as usize;
        self.request_redraw();
        true
    }

    /// Types `text` into the terminal, as a paste when the program
    /// tells pastes from typing.
    pub fn agent_terminal_paste(&mut self, text: &str) -> Result<(), String> {
        let session = self.agent.term.session.as_mut().filter(|session| session.exited.is_none()).ok_or("no agent is running in a terminal")?;
        let bytes = encode_paste(text, session.screen.modes());
        session.write(&bytes);
        session.scroll = 0;
        Ok(())
    }

    /// Sends `text` to the program exactly as given: control characters
    /// and escape sequences included.
    pub fn agent_terminal_send(&mut self, text: &str) -> Result<(), String> {
        let session = self.agent.term.session.as_mut().filter(|session| session.exited.is_none()).ok_or("no agent is running in a terminal")?;
        session.write(text.as_bytes());
        session.scroll = 0;
        Ok(())
    }

    /// Keys of the Agent tab while it shows a terminal. Everything goes
    /// to the program, but: pasting (Ctrl+Shift+V, Shift+Insert, Cmd+V),
    /// and the IDE's own shortcuts with Ctrl+Shift, Cmd or a function key.
    pub(crate) fn agent_terminal_key(&mut self, press: &KeyPress) -> bool {
        if self.terminal_copy_key(press) {
            return true;
        }

        let modifiers = press.modifiers;
        let letter_v = matches!(press.key, Key::Char('v' | 'V'));
        let paste = (letter_v && (modifiers.meta || modifiers.ctrl && modifiers.shift)) || (press.key == Key::Insert && modifiers.shift);
        let Some(session) = self.agent.term.session.as_mut().filter(|_| self.focus == Focus::Panel("agent".into())) else {
            return false;
        };

        if session.exited.is_some() {
            return press.key == Key::Enter && !modifiers.is_command() && self.restart_agent().is_ok();
        }

        if paste {
            let text = self.services.clipboard.get().unwrap_or_default();
            let _ = self.agent_terminal_paste(&text);
        } else if modifiers.meta || modifiers.ctrl && modifiers.shift || matches!(press.key, Key::F(_)) {
            return false;
        } else if let Some(bytes) = encode_key(press, session.screen.modes()) {
            session.write(&bytes);
            (session.scroll, session.selection) = (0, None);
        }

        self.request_redraw();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockPty, MockRun};
    use aide_ui::Modifiers;
    use aide_workspace::MemoryFs;
    use std::sync::Arc;

    const DRAWN: &str = "\x1b[?2004h\x1b[1;32mClaude Code\x1b[0m\r\n> \x1b[6n";

    type Ptys = Arc<std::sync::Mutex<Vec<Arc<MockPty>>>>;

    fn ide() -> (Ide, Ptys) {
        let host = MockProcessHost::new().installed("claude").installed("npx").on("/usr/bin/claude", MockRun::ok(DRAWN));
        let ptys = host.ptys.clone();
        let mut ide = Ide::new(test_services_with(MemoryFs::new().with_file("/w/a.rs", "fn a() {}\n"), host));
        ide.open_folder("/w").unwrap();
        (ide, ptys)
    }

    fn pty(ptys: &Ptys) -> Arc<MockPty> {
        ptys.lock().unwrap().last().unwrap().clone()
    }

    fn press(ide: &mut Ide, key: Key, modifiers: Modifiers, text: Option<&str>) -> bool {
        ide.agent_key(&KeyPress { key, modifiers, text: text.map(str::to_string) })
    }

    #[test]
    fn an_agent_chosen_for_the_terminal_runs_its_own_program_there() {
        let (mut ide, host) = ide();
        let titles: Vec<String> = ide.agent_choices().iter().map(|choice| choice.title()).collect();
        assert_eq!(titles, ["Claude \u{2014} terminal", "Claude \u{2014} ACP"]);
        ide.select_agent("claude-terminal").unwrap();
        assert_eq!(host.lock().unwrap().len(), 1);
        assert!(ide.agent.is_running() && ide.agent.page.shown && ide.agent.transcript.is_empty());
        let saved = ide.services.fs.read_to_string("/user/settings.toml").unwrap();
        assert!(saved.contains("terminal = true") && saved.contains("\"claude\""), "{saved}");
        assert_eq!((ide.agent_name().as_str(), ide.agent_run().unwrap().terminal), ("Claude", true));
    }

    #[test]
    fn keys_go_to_the_program_and_its_questions_are_answered() {
        let (mut ide, host) = ide();
        ide.select_agent("claude-terminal").unwrap();
        assert!(press(&mut ide, Key::Char('h'), Modifiers::NONE, Some("h")));
        assert!(press(&mut ide, Key::Char('c'), Modifiers::CTRL, None));
        assert!(press(&mut ide, Key::Escape, Modifiers::NONE, None), "Escape belongs to the program");
        assert!(press(&mut ide, Key::Enter, Modifiers::NONE, None));
        assert!(!press(&mut ide, Key::Char('p'), Modifiers { ctrl: true, shift: true, ..Modifiers::NONE }, None), "the IDE keeps its shortcuts");
        assert!(!press(&mut ide, Key::F(5), Modifiers::NONE, None));
        assert_eq!(pty(&host).typed(), "h\x03\x1b\r");
        assert!(ide.agent.input.is_empty(), "nothing is typed into the message field of the conversation");
        let session = ide.agent.term.session.as_mut().unwrap();
        session.feed(DRAWN.as_bytes());
        assert_eq!(session.screen.text()[..2], ["Claude Code", ">"]);
        assert_eq!(pty(&host).typed(), "h\x03\x1b\r\x1b[2;3R", "the cursor position it asked for");
        ide.services.clipboard.set("two\nlines");
        assert!(press(&mut ide, Key::Char('V'), Modifiers { ctrl: true, shift: true, ..Modifiers::NONE }, None));
        assert!(pty(&host).typed().ends_with("\x1b[200~two\rlines\x1b[201~"));
    }

    #[test]
    fn the_program_ending_leaves_its_last_screen_until_enter_starts_it_again() {
        let (mut ide, host) = ide();
        ide.select_agent("claude-terminal").unwrap();
        ide.drain_agent_terminal();
        let session = ide.agent.term.session.as_ref().unwrap();
        assert_eq!((session.screen.text()[0].as_str(), session.exited), ("Claude Code", Some(Some(0))));
        assert!(!ide.agent.is_running() && session.status().starts_with("ended (exit code 0)"));
        assert!(!press(&mut ide, Key::Char('x'), Modifiers::NONE, Some("x")), "nothing to type into");
        assert!(press(&mut ide, Key::Enter, Modifiers::NONE, None));
        assert_eq!(host.lock().unwrap().len(), 2);
        assert!(ide.agent.is_running());
        ide.stop_agent();
        assert!(pty(&host).was_killed() && ide.agent.term.session.is_none());
    }

    #[test]
    fn files_the_agent_changed_are_read_again_when_they_are_back_in_view() {
        let (mut ide, _) = ide();
        ide.open_file("/w/a.rs").unwrap();
        ide.select_agent("claude-terminal").unwrap();
        ide.services.fs.write("/w/a.rs", b"fn changed() {}\n").unwrap();
        ide.drain_agent_terminal();
        assert_eq!(ide.editors.active_document().unwrap().buffer().text(), "fn a() {}\n", "not while the terminal covers the files");
        ide.hide_agent_page();
        ide.drain_agent_terminal();
        let document = ide.editors.active_document().unwrap();
        assert_eq!((document.buffer().text().as_str(), document.buffer().is_dirty()), ("fn changed() {}\n", false));
    }

    #[test]
    fn the_terminal_follows_the_size_of_the_page_and_scrolls_its_history() {
        let (mut ide, host) = ide();
        ide.select_agent("claude-terminal").unwrap();
        let (line, cell) = (ide.metrics.line, ide.metrics.cell);
        ide.layout_agent(Rect::new(0.0, 0.0, 80.0 * cell + 2.0 * INSET, crate::agent_page::HEADER + 10.0 * line + 2.0 * INSET));
        assert_eq!(ide.agent.term.session.as_ref().unwrap().screen.size(), (10, 80));
        assert_eq!(*pty(&host).sizes.lock().unwrap().last().unwrap(), PtySize { rows: 10, cols: 80 });
        let session = ide.agent.term.session.as_mut().unwrap();
        session.feed("line\r\n".repeat(25).as_bytes());
        assert_eq!(session.screen.history_len(), 16);
        assert!(ide.scroll_agent_terminal(-3));
        assert_eq!(ide.agent.term.session.as_ref().unwrap().scroll, 3);
        ide.scroll_agent_terminal(-100);
        assert_eq!(ide.agent.term.session.as_ref().unwrap().scroll, 16);
        ide.agent_terminal_send("x").unwrap();
        assert_eq!(ide.agent.term.session.as_ref().unwrap().scroll, 0, "typing returns to the end");
    }
}
