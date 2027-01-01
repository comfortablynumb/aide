//! A coding agent's own program (Claude Code, Codex, ...) run in a
//! terminal inside the Agent tab, so that everything its interface
//! offers can be used.

use crate::ide::Ide;
use crate::term_session::{TermPlace, TermSession};
use aide_process::CommandSpec;
use aide_ui::{Key, KeyPress, Rect};

/// While the program writes and the files are in view, open files are
/// read again from disk this often: the agent changes them itself.
const RELOAD_EVERY_MS: u64 = 1500;
/// Room left around the terminal.
const INSET: f32 = 8.0;

/// The terminal of the Agent tab.
#[derive(Default)]
pub struct TermState {
    pub session: Option<TermSession>,
    /// The program wrote something since the open files were last read
    /// from disk: it may have changed them.
    files_stale: bool,
    reloaded_ms: u64,
    /// A question for a program that does not take text yet.
    pub(crate) waiting: Option<String>,
    /// When the program wrote last.
    pub(crate) wrote_ms: u64,
    /// Notices that the program stopped working.
    pub(crate) watch: crate::news::Watch,
}

impl TermState {
    /// A program is running in the terminal.
    pub fn is_running(&self) -> bool {
        self.session.as_ref().is_some_and(TermSession::is_running)
    }
}

/// Where the terminal is drawn in the page, under its header.
pub(crate) fn terminal_rect(area: Rect, header: Rect) -> Rect {
    let top = header.bottom() + INSET;
    Rect::new(area.x + INSET, top, (area.w - 2.0 * INSET).max(0.0), (area.bottom() - top - INSET).max(0.0))
}

impl Ide {
    /// Starts `command` in the terminal of the Agent tab.
    pub(crate) fn start_agent_terminal(&mut self, command: &[String]) -> Result<(), String> {
        let Some((program, args)) = command.split_first() else {
            return Err("the agent's command is empty".to_string());
        };
        let root = self.agent_home().ok_or("open a folder before starting the agent")?;
        let found = self.services.processes.find_program(program).unwrap_or_else(|| program.clone());
        let spec = CommandSpec::new(&found).args(args.iter().cloned()).cwd(root);
        let mut session = self.spawn_term(&spec, TermPlace::Agent).map_err(|error| format!("could not start the agent: {error}"))?;
        session.name = crate::agents::name_of(command);
        self.agent.term.session = Some(session);
        (self.agent.term.wrote_ms, self.agent.term.watch) = (self.services.clock.now_ms(), Default::default());
        // A message that was not sent yet goes to the program.
        self.agent.term.waiting = Some(self.agent.input.take()).filter(|message| !message.trim().is_empty());
        self.request_redraw();
        Ok(())
    }

    /// Stops the program in the terminal and takes the terminal away.
    pub(crate) fn stop_agent_terminal(&mut self) {
        if let Some(question) = self.agent.term.waiting.take() {
            self.agent.input = question.into();
        }

        if let Some(session) = self.agent.term.session.take() {
            session.kill();
            self.set_status(format!("{} stopped", session.name));
            self.request_redraw();
        }
    }

    /// Takes what the program wrote since the last frame.
    pub(crate) fn drain_agent_terminal(&mut self) {
        let wrote = self.agent.term.session.as_mut().is_some_and(TermSession::drain);

        if wrote {
            self.agent.term.files_stale = true;
            self.agent.term.wrote_ms = self.services.clock.now_ms();
            self.agent.changes.look_later(self.agent.term.wrote_ms);
            self.request_redraw();
        }

        if let Err(error) = self.give_waiting_question(true) {
            self.set_status(error);
        }

        self.watch_agent_terminal(wrote);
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
            session.fit(area, line, cell);
        }
    }

    /// Keys of the Agent tab while it shows a terminal.
    pub(crate) fn agent_terminal_key(&mut self, press: &KeyPress) -> bool {
        let focused = self.term_focused(TermPlace::Agent);

        match self.agent.term.session.as_ref().filter(|_| focused).map(TermSession::is_running) {
            None => false,
            Some(true) => self.term_key(TermPlace::Agent, press),
            Some(false) if self.term_copy_key(TermPlace::Agent, press) => true,
            Some(false) => press.key == Key::Enter && !press.modifiers.is_command() && self.restart_agent().is_ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockPty, MockRun, PtySize};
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
        assert!(ide.scroll_term(TermPlace::Agent, -3));
        assert_eq!(ide.agent.term.session.as_ref().unwrap().scroll, 3);
        ide.scroll_term(TermPlace::Agent, -100);
        assert_eq!(ide.agent.term.session.as_ref().unwrap().scroll, 16);
        ide.send_term(TermPlace::Agent, "x").unwrap();
        assert_eq!(ide.agent.term.session.as_ref().unwrap().scroll, 0, "typing returns to the end");
    }
}
