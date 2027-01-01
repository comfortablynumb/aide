//! The tabs of the Terminal tool window: a shell in a terminal of its
//! own in each. The first tab, Commands, is the line-based shell that
//! agents and installers run commands in; it shows once it was used.

use crate::ide::{Focus, Ide};
use crate::term_session::{TermPlace, TermSession};
use aide_process::CommandSpec;
use aide_ui::Rect;

/// Height of the row with the tabs.
pub(crate) const TABS: f32 = 26.0;
const INSET: f32 = 6.0;
/// A shell that ends sooner than this has a problem to tell: its tab
/// stays. Others close with their shell.
const SHORT_LIFE_MS: u64 = 2000;
/// The state of git is read again this long after the last output.
const QUIET_MS: u64 = 1000;

/// The shells of the Terminal tool window.
#[derive(Default)]
pub struct ShellTabs {
    pub sessions: Vec<TermSession>,
    /// The tab in view; `None` is Commands.
    pub current: Option<usize>,
    /// Where the terminal is drawn; set when the window is laid out.
    pub area: Rect,
    /// When a shell last wrote something that may have changed files.
    wrote_ms: Option<u64>,
}

impl ShellTabs {
    pub fn active(&self) -> Option<&TermSession> {
        self.sessions.get(self.current?)
    }

    pub fn active_mut(&mut self) -> Option<&mut TermSession> {
        self.sessions.get_mut(self.current?)
    }

    /// Takes a tab away; the one beside it comes into view.
    fn remove(&mut self, index: usize) -> Option<TermSession> {
        if index >= self.sessions.len() {
            return None;
        }

        let session = self.sessions.remove(index);
        let last = self.sessions.len().checked_sub(1);
        self.current = match self.current {
            Some(current) if current > index => Some(current - 1),
            Some(current) => last.map(|last| current.min(last)),
            None => None,
        };
        Some(session)
    }

    /// The titles of the tabs: shells of the same name are numbered.
    pub fn titles(&self) -> Vec<String> {
        let numbered = |(index, session): (usize, &TermSession)| {
            let earlier = self.sessions[..index].iter().filter(|other| other.name == session.name).count();

            if earlier == 0 {
                session.name.clone()
            } else {
                format!("{} ({})", session.name, earlier + 1)
            }
        };
        self.sessions.iter().enumerate().map(numbered).collect()
    }
}

/// The shell for the keyboard when the settings name none.
fn default_program(find: impl Fn(&str) -> bool, shell: Option<String>) -> Vec<String> {
    if cfg!(windows) {
        let name = if find("pwsh") { "pwsh" } else { "powershell" };
        return vec![name.to_string(), "-NoLogo".to_string()];
    }

    let shell = shell.filter(|shell| !shell.is_empty()).unwrap_or_else(|| "sh".to_string());

    match cfg!(target_os = "macos") {
        // Terminals on macOS start login shells.
        true => vec![shell, "-l".to_string()],
        false => vec![shell],
    }
}

/// `pwsh` of `C:/Program Files/PowerShell/7/pwsh.exe`.
fn name_of(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    name.strip_suffix(".exe").unwrap_or(name).to_string()
}

/// Where the terminal is in the body of the tool window.
pub(crate) fn terminal_area(mut body: Rect) -> Rect {
    body.take_top(TABS);
    Rect::new(body.x + INSET, body.y + 2.0, (body.w - 2.0 * INSET).max(0.0), (body.h - 4.0).max(0.0))
}

impl Ide {
    /// Opens a tab with a shell in `folder`, or in the open folder.
    pub fn open_shell(&mut self, folder: Option<String>) -> Result<(), String> {
        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone());
        let folder = folder.or(root).ok_or("open a folder before starting a terminal")?;
        let configured = self.settings.project.terminal.program.clone().or_else(|| self.settings.user.terminal.program.clone());
        let installed = |name: &str| self.services.processes.find_program(name).is_some();
        let command = configured.unwrap_or_else(|| default_program(installed, self.services.system.env("SHELL")));
        let [program, args @ ..] = command.as_slice() else {
            return Err("`program` under [terminal] is empty".to_string());
        };
        self.start_in_tab(program, args, folder)
    }

    /// Shows the window and starts a program in a new tab of it.
    fn start_in_tab(&mut self, program: &str, args: &[String], folder: String) -> Result<(), String> {
        self.dock.show("terminal");
        self.lay_out();
        let found = self.services.processes.find_program(program).unwrap_or_else(|| program.to_string());
        let spec = CommandSpec::new(&found).args(args.iter().cloned()).cwd(folder);
        let mut session = self.spawn_term(&spec, TermPlace::Shell).map_err(|error| format!("could not start {program}: {error}"))?;
        session.name = name_of(program);
        let tabs = &mut self.terminal.tabs;
        tabs.sessions.push(session);
        tabs.current = Some(tabs.sessions.len() - 1);
        self.request_redraw();
        Ok(())
    }

    /// Opens a tab and gives it the keyboard.
    pub fn new_shell_tab(&mut self, folder: Option<String>) -> Result<(), String> {
        self.open_shell(folder)?;
        self.focus = Focus::Panel("terminal".to_string());
        Ok(())
    }

    /// Runs a program that asks the user things in a tab of its own, which
    /// goes as that of a shell does.
    pub(crate) fn open_program_tab(&mut self, program: &str, args: &[&str]) -> Result<(), String> {
        let folder = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("no folder is open")?;
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        self.start_in_tab(program, &args, folder)?;
        self.focus = Focus::Panel("terminal".to_string());
        Ok(())
    }

    /// Starts the first shell when the Terminal tool window is shown,
    /// unless a command is being run there.
    pub(crate) fn ensure_shell(&mut self) {
        if !self.dock.is_visible("terminal") || !self.terminal.tabs.sessions.is_empty() || self.terminal.is_busy() {
            return;
        }

        if let Err(error) = self.open_shell(None) {
            self.set_status(error);
        }
    }

    pub(crate) fn select_shell_tab(&mut self, tab: Option<usize>) {
        self.terminal.tabs.current = tab.filter(|index| *index < self.terminal.tabs.sessions.len());
        self.focus = Focus::Panel("terminal".to_string());
        self.request_redraw();
    }

    /// Goes to the next or previous tab.
    pub(crate) fn cycle_shell_tab(&mut self, delta: isize) {
        let count = self.terminal.tabs.sessions.len() as isize;

        if count > 0 {
            let current = self.terminal.tabs.current.map_or(-delta.min(0), |index| index as isize + delta);
            self.select_shell_tab(Some(current.rem_euclid(count) as usize));
        }
    }

    /// Ends a shell with everything it runs. Without a tab left the
    /// window is hidden.
    pub(crate) fn close_shell_tab(&mut self, index: usize) {
        if let Some(session) = self.terminal.tabs.remove(index) {
            session.kill();
            self.leave_without_shells();
        }
    }

    fn leave_without_shells(&mut self) {
        let tabs = &self.terminal.tabs;

        if tabs.sessions.is_empty() && self.terminal.lines.is_empty() && self.dock.is_visible("terminal") {
            self.dock.toggle("terminal");

            if self.term_focused(TermPlace::Shell) {
                self.focus = self.main_focus();
            }
        }

        self.request_redraw();
    }

    pub(crate) fn stop_shells(&mut self) {
        self.terminal.tabs.sessions.iter().for_each(TermSession::kill);
        self.terminal.tabs.sessions.clear();
        self.terminal.tabs.current = None;
    }

    /// Takes what the shells wrote and closes the tabs of those that ended.
    pub(crate) fn drain_shells(&mut self) {
        let now = self.services.clock.now_ms();
        let tabs = &mut self.terminal.tabs;
        let wrote = tabs.sessions.iter_mut().fold(false, |any, session| session.drain() | any);

        if wrote {
            tabs.wrote_ms = Some(now);
            self.take_shell_calls();
            self.close_ended_shells(now);
            self.request_redraw();
        } else if tabs.wrote_ms.is_some_and(|wrote| now.saturating_sub(wrote) >= QUIET_MS) {
            // The command may have been git, or have written files.
            tabs.wrote_ms = None;
            self.vcs_refresh();
        }
    }

    fn close_ended_shells(&mut self, now: u64) {
        let tabs = &mut self.terminal.tabs;
        let before = tabs.sessions.len();

        for index in (0..before).rev() {
            let session = &tabs.sessions[index];

            if !session.is_running() && now.saturating_sub(session.started_ms) >= SHORT_LIFE_MS {
                tabs.remove(index);
            }
        }

        if tabs.sessions.len() < before {
            self.leave_without_shells();
        }
    }

    /// Fits the shell in view to the body of the tool window.
    pub(crate) fn layout_shell(&mut self, body: Rect) {
        let (line, cell) = (self.metrics.line, self.metrics.cell);
        let tabs = &mut self.terminal.tabs;
        tabs.area = terminal_area(body);
        let area = tabs.area;

        if let Some(session) = tabs.active_mut() {
            session.fit(area, line, cell);
        }
    }

    /// Keys while a shell has the keyboard; false when the Commands tab
    /// is in view or the key is a shortcut of the IDE.
    pub(crate) fn shell_key(&mut self, press: &aide_ui::KeyPress) -> bool {
        let Some(running) = self.terminal.tabs.active().map(TermSession::is_running) else {
            return false;
        };

        if running {
            return self.term_key(TermPlace::Shell, press);
        }

        if press.key == aide_ui::Key::Enter {
            let index = self.terminal.tabs.current.unwrap_or_default();
            self.terminal.tabs.remove(index);
            let started = self.open_shell(None);
            self.status_of(started);
            return true;
        }

        self.term_copy_key(TermPlace::Shell, press)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockPty, MockRun, PtySize};
    use aide_ui::{InputEvent, Key, KeyPress, Modifiers};
    use aide_workspace::MemoryFs;
    use std::sync::{Arc, Mutex};

    type Ptys = Arc<Mutex<Vec<Arc<MockPty>>>>;

    fn ide() -> (Ide, Ptys) {
        let fs = MemoryFs::new().with_file("/w/src/a.rs", "").with_file("/w/.aide/settings.toml", "[terminal]\nprogram = [\"zsh\", \"-l\"]\n");
        let host = MockProcessHost::new().on("zsh", MockRun::ok("$ "));
        let ptys = host.ptys.clone();
        let mut ide = Ide::new(test_services_with(fs, host));
        ide.open_folder("/w").unwrap();
        (ide, ptys)
    }

    fn typed(ptys: &Ptys, index: usize) -> String {
        ptys.lock().unwrap()[index].typed()
    }

    fn key(ide: &mut Ide, key: Key, modifiers: Modifiers) {
        ide.handle_input(InputEvent::Key(KeyPress { key, modifiers, text: None }));
    }

    #[test]
    fn showing_the_window_starts_one_shell_and_keys_go_to_it() {
        let (mut ide, ptys) = ide();
        ide.run_command("window.toggle_terminal", serde_json::Value::Null).unwrap();
        assert_eq!((ptys.lock().unwrap().len(), ide.terminal.tabs.titles()), (1, vec!["zsh".to_string()]));

        for (pressed, modifiers) in
            [(Key::Char('l'), Modifiers::NONE), (Key::Escape, Modifiers::NONE), (Key::F(10), Modifiers::NONE), (Key::Up, Modifiers::NONE)]
        {
            key(&mut ide, pressed, modifiers);
        }

        key(&mut ide, Key::Char('c'), Modifiers::CTRL);
        assert_eq!(typed(&ptys, 0), "l\x1b\x1b[21~\x1b[A\x03", "Escape, F10 and Ctrl+C belong to the program");
        key(&mut ide, Key::F(12), Modifiers { alt: true, ..Modifiers::NONE });
        assert!(!ide.dock.is_visible("terminal") && ide.focus == Focus::Editor, "Alt+F12 is the IDE's");
        key(&mut ide, Key::F(12), Modifiers { alt: true, ..Modifiers::NONE });
        assert_eq!(ptys.lock().unwrap().len(), 1, "the shell is still there");
    }

    #[test]
    fn tabs_are_numbered_and_closing_the_last_one_hides_the_window() {
        let (mut ide, ptys) = ide();
        ide.new_shell_tab(None).unwrap();
        ide.new_shell_tab(Some("/w/src".into())).unwrap();
        assert_eq!((ide.terminal.tabs.titles(), ide.terminal.tabs.current), (vec!["zsh".to_string(), "zsh (2)".to_string()], Some(1)));
        ide.cycle_shell_tab(1);
        assert_eq!(ide.terminal.tabs.current, Some(0));
        ide.close_shell_tab(0);
        assert!(ptys.lock().unwrap()[0].was_killed() && !ptys.lock().unwrap()[1].was_killed());
        assert_eq!(ide.terminal.tabs.current, Some(0));
        ide.close_shell_tab(0);
        assert!(!ide.dock.is_visible("terminal") && ide.focus == Focus::Editor);
    }

    #[test]
    fn the_shell_has_the_size_of_the_window_and_a_failed_one_stays_to_be_read() {
        let (mut ide, ptys) = ide();
        ide.new_shell_tab(None).unwrap();
        ide.paint();
        let (rows, cols) = ide.terminal.tabs.active().unwrap().screen.size();
        let sizes = ptys.lock().unwrap()[0].sizes.lock().unwrap().clone();
        assert_eq!(sizes, [PtySize { rows: rows as u16, cols: cols as u16 }], "from the start, before anything was painted");
        assert_ne!((rows, cols), crate::term_session::FIRST_SIZE);
        ide.drain_shells();
        let session = ide.terminal.tabs.active().unwrap();
        assert_eq!((session.screen.text()[0].as_str(), session.exited), ("$", Some(Some(0))), "it ended at once");
        key(&mut ide, Key::Enter, Modifiers::NONE);
        assert_eq!((ptys.lock().unwrap().len(), ide.terminal.tabs.sessions.len()), (2, 1), "Enter starts another in its place");
    }

    #[test]
    fn the_wheel_gives_arrows_to_a_pager_and_scrolls_a_shell() {
        let (mut ide, ptys) = ide();
        ide.new_shell_tab(None).unwrap();
        ide.terminal.tabs.active_mut().unwrap().feed("line\r\n".repeat(60).as_bytes());
        assert!(ide.scroll_term(TermPlace::Shell, -3));
        assert_eq!((ide.terminal.tabs.active().unwrap().scroll, typed(&ptys, 0).as_str()), (3, ""));
        ide.terminal.tabs.active_mut().unwrap().feed(b"\x1b[?1049h");
        ide.scroll_term(TermPlace::Shell, 2);
        assert_eq!(typed(&ptys, 0), "\x1b[B\x1b[B");
    }

    #[test]
    fn the_shell_of_the_user_is_the_default() {
        assert_eq!(name_of("C:\\Tools\\pwsh.exe"), "pwsh");
        let command = default_program(|name| name == "pwsh", Some("/bin/fish".into()));
        assert!(if cfg!(windows) { command == ["pwsh", "-NoLogo"] } else { command[0] == "/bin/fish" });
    }
}
