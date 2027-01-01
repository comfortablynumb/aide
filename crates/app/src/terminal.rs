//! The Commands tab of the Terminal tool window: a shell that runs
//! command lines one by one and tells when each has finished, for agents
//! and installers. Line based; shells for the keyboard and full-screen
//! programs are in the other tabs (`shell_tabs.rs`).

use crate::fields::FieldId;
use crate::ide::{Focus, Ide};
use crate::panels::{PanelLine, Tone};
use crate::text_field::{FieldKey, TextField};
use aide_process::{read_lines, CommandSpec, SharedChild};
use aide_ui::{Key, KeyPress};
use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};

const MAX_LINES: usize = 5000;
const DONE_MARK: &str = "__aide_done_";

enum ShellEvent {
    Line(String),
    Exited,
}

pub struct TerminalState {
    /// The tabs with shells in terminals.
    pub tabs: crate::shell_tabs::ShellTabs,
    child: Option<SharedChild>,
    stdin: Option<Box<dyn Write + Send>>,
    pub lines: Vec<String>,
    /// The command line being typed.
    pub input: TextField,
    history: Vec<String>,
    recall: Option<usize>,
    /// Commands sent to the shell, and how many of them finished.
    pub sent: u64,
    pub finished: u64,
    generation: u64,
    inbox: Receiver<(u64, ShellEvent)>,
    outbox: Sender<(u64, ShellEvent)>,
}

impl Default for TerminalState {
    fn default() -> Self {
        let (outbox, inbox) = channel();
        Self {
            tabs: Default::default(),
            child: None,
            stdin: None,
            lines: Vec::new(),
            input: TextField::default(),
            history: Vec::new(),
            recall: None,
            sent: 0,
            finished: 0,
            generation: 0,
            inbox,
            outbox,
        }
    }
}

impl TerminalState {
    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }

    pub fn is_busy(&self) -> bool {
        self.finished < self.sent
    }

    pub(crate) fn push(&mut self, line: String) {
        self.lines.push(line);

        if self.lines.len() > MAX_LINES {
            self.lines.drain(..self.lines.len() - MAX_LINES);
        }
    }

    /// Moves through earlier command lines; past the newest one the input
    /// becomes empty again.
    fn recall(&mut self, delta: isize) {
        let position = self.recall.map_or(self.history.len() as isize, |index| index as isize) + delta;
        let position = position.clamp(0, self.history.len() as isize) as usize;
        self.recall = Some(position).filter(|position| *position < self.history.len());
        self.input = self.history.get(position).cloned().unwrap_or_default().into();
    }
}

/// Removes ANSI escape sequences and other control characters.
pub fn strip_ansi(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(character) = chars.next() {
        match character {
            '\u{1b}' => skip_escape(&mut chars),
            '\t' => output.push_str("    "),
            other if other.is_control() => {}
            other => output.push(other),
        }
    }

    output
}

/// Consumes the rest of an escape sequence: CSI ends with a letter, OSC
/// with BEL or ESC \.
fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars>) {
    match chars.next() {
        Some('[') => {
            let _ = chars.by_ref().find(|character| ('@'..='~').contains(character));
        }
        Some(']') => {
            while let Some(character) = chars.next() {
                if character == '\u{7}' || (character == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                    break;
                }
            }
        }
        _ => {}
    }
}

/// The shell to start when the settings name none.
fn default_shell(find: impl Fn(&str) -> bool) -> Vec<String> {
    let powershell = |name: &str| [name, "-NoLogo", "-NoProfile", "-Command", "-"].map(str::to_string).to_vec();

    match (cfg!(windows), find("pwsh")) {
        (true, true) => powershell("pwsh"),
        (true, false) => powershell("powershell"),
        (false, _) => vec!["sh".to_string()],
    }
}

impl Ide {
    /// Starts the shell in the open folder unless it is running.
    pub fn start_terminal(&mut self) -> Result<(), String> {
        if self.terminal.is_running() {
            return Ok(());
        }

        let root = self.workspace.as_ref().map(|workspace| workspace.root.clone()).ok_or("open a folder before starting a terminal")?;
        let configured = self.settings.project.terminal.shell.clone().or_else(|| self.settings.user.terminal.shell.clone());
        let command = configured.unwrap_or_else(|| default_shell(|name| self.services.processes.find_program(name).is_some()));
        let [program, args @ ..] = command.as_slice() else {
            return Err("`shell` under [terminal] is empty".to_string());
        };
        let spec = CommandSpec::new(program).args(args.iter().cloned()).cwd(root);
        let child = self.services.processes.spawn(&spec).map_err(|error| format!("could not start {program}: {error}"))?;
        self.terminal.generation += 1;
        self.terminal.stdin = child.take_stdin();
        self.terminal.push(format!("[{}]", spec.display()));
        self.pump_shell(child.take_stderr(), false);
        self.pump_shell(child.take_stdout(), true);
        self.terminal.child = Some(child);
        Ok(())
    }

    /// Forwards the lines of a shell stream; the end of stdout means the
    /// shell exited.
    fn pump_shell(&mut self, stream: Option<Box<dyn Read + Send>>, is_stdout: bool) {
        let Some(stream) = stream else {
            return;
        };
        let (outbox, waker, generation) = (self.terminal.outbox.clone(), self.waker.clone(), self.terminal.generation);
        self.services.background.spawn(Box::new(move || {
            read_lines(stream, |line| {
                let _ = outbox.send((generation, ShellEvent::Line(line)));
                waker();
            });

            if is_stdout {
                let _ = outbox.send((generation, ShellEvent::Exited));
                waker();
            }
        }));
    }

    /// Runs a command line in the shell.
    pub fn terminal_run(&mut self, command: &str) -> Result<(), String> {
        self.start_terminal()?;
        let terminal = &mut self.terminal;
        terminal.push(format!("\u{276F} {command}"));
        terminal.history.retain(|earlier| earlier != command);
        terminal.history.push(command.to_string());
        terminal.recall = None;
        terminal.sent += 1;
        let script = format!("{command}\necho {DONE_MARK}{}__\n", terminal.sent);
        let stdin = terminal.stdin.as_mut().ok_or("the shell takes no input")?;
        stdin.write_all(script.as_bytes()).and_then(|_| stdin.flush()).map_err(|error| format!("the shell is gone: {error}"))?;
        self.request_redraw();
        Ok(())
    }

    /// Sends text to the program running in the shell.
    pub fn terminal_input(&mut self, text: &str) -> Result<(), String> {
        let stdin = self.terminal.stdin.as_mut().ok_or("no shell is running")?;
        stdin.write_all(text.as_bytes()).and_then(|_| stdin.flush()).map_err(|error| error.to_string())
    }

    /// Kills the shell and everything it started.
    pub fn stop_terminal(&mut self) {
        let terminal = &mut self.terminal;
        terminal.generation += 1;
        terminal.stdin = None;
        terminal.finished = terminal.sent;

        if let Some(child) = terminal.child.take() {
            child.kill();
            terminal.push("[shell stopped]".to_string());
        }

        self.request_redraw();
    }

    pub(crate) fn drain_terminal(&mut self) {
        let finished = self.terminal.finished;

        while let Ok((generation, event)) = self.terminal.inbox.try_recv() {
            if generation != self.terminal.generation {
                continue;
            }

            let terminal = &mut self.terminal;

            match event {
                ShellEvent::Line(line) if line.contains(DONE_MARK) => terminal.finished = (terminal.finished + 1).min(terminal.sent),
                ShellEvent::Line(line) => terminal.push(strip_ansi(&line)),
                ShellEvent::Exited => {
                    terminal.child = None;
                    terminal.stdin = None;
                    terminal.finished = terminal.sent;
                    terminal.push("[shell exited]".to_string());
                }
            }

            self.request_redraw();
        }

        if self.terminal.finished != finished {
            self.installed_something();
        }
    }

    /// Rows of the Terminal tool window: the output and the command line.
    pub fn terminal_lines(&self) -> Vec<PanelLine> {
        let terminal = &self.terminal;
        let tone = |line: &String| {
            if line.starts_with('\u{276F}') {
                Tone::Link
            } else if line.starts_with('[') {
                Tone::Dim
            } else {
                Tone::Normal
            }
        };
        let mut lines: Vec<PanelLine> = terminal.lines.iter().map(|line| PanelLine { text: line.clone(), tone: tone(line), location: None }).collect();
        let focused = self.focus == Focus::Panel("terminal".into());
        let hint = if terminal.input.is_empty() && !focused { "  Type a command, or press + for a terminal." } else { "" };
        lines.push(PanelLine {
            text: format!("\u{276F} {}{hint}", terminal.input),
            tone: if hint.is_empty() { Tone::Normal } else { Tone::Dim },
            location: None,
        });
        lines
    }

    /// Keys of the focused Terminal tool window; false when not handled.
    pub(crate) fn terminal_key(&mut self, press: &KeyPress) -> bool {
        if self.focus != Focus::Panel("terminal".into()) {
            return false;
        }

        if self.terminal.tabs.active().is_some() {
            return self.shell_key(press);
        }

        let selected = !self.terminal.input.selection().is_empty() || self.panel_has_selection("terminal");

        match (press.key, press.modifiers.is_command()) {
            // With something selected Ctrl+C copies it, as in other terminals.
            (Key::Char('c'), _) if press.modifiers.ctrl && !press.modifiers.shift && !selected => self.stop_terminal(),
            (Key::Escape, false) => self.focus = self.main_focus(),
            (Key::Enter, false) => self.terminal_submit(),
            (Key::Up, false) if !press.modifiers.shift => self.terminal.recall(-1),
            (Key::Down, false) if !press.modifiers.shift => self.terminal.recall(1),
            _ if self.panel_copy_key("terminal", press) => {}
            _ => {
                self.request_redraw();
                let done = self.type_in(FieldId::Command, press);

                if done == FieldKey::Changed {
                    self.drop_panel_selection("terminal");
                }

                return done != FieldKey::Ignored;
            }
        }

        self.request_redraw();
        true
    }

    fn terminal_submit(&mut self) {
        let command = self.terminal.input.take();

        if command.trim().is_empty() {
            return;
        }

        if let Err(error) = self.terminal_run(&command) {
            self.set_status(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::test_services_with;
    use aide_process::{MockProcessHost, MockRun};
    use aide_ui::Modifiers;
    use aide_workspace::MemoryFs;

    fn ide(output: &str) -> Ide {
        let fs = MemoryFs::new().with_file("/w/.aide/settings.toml", "[terminal]\nshell = [\"sh\"]\n");
        let mut ide = Ide::new(test_services_with(fs, MockProcessHost::new().on("sh", MockRun::ok(output))));
        ide.open_folder("/w").unwrap();
        ide
    }

    fn press(ide: &mut Ide, key: Key, text: Option<&str>) -> bool {
        ide.terminal_key(&KeyPress { key, modifiers: Modifiers::default(), text: text.map(str::to_string) })
    }

    #[test]
    fn strips_escape_sequences() {
        assert_eq!(strip_ansi("\u{1b}[1;32mok\u{1b}[0m\u{1b}]0;title\u{7} done\r"), "ok done");
        assert_eq!(strip_ansi("a\tb"), "a    b");
    }

    #[test]
    fn runs_a_command_and_hides_the_completion_mark() {
        let mut ide = ide("hello\n__aide_done_1__\n");
        ide.terminal_run("echo hello").unwrap();
        assert!(ide.terminal.is_busy());
        ide.tick();
        assert!(!ide.terminal.is_busy());
        assert_eq!(ide.terminal.lines, vec!["[sh]", "\u{276F} echo hello", "hello", "[shell exited]"]);
        assert!(!ide.terminal.is_running());
    }

    #[test]
    fn typing_enter_and_history_drive_the_command_line() {
        let mut ide = ide("");
        ide.focus = Focus::Panel("terminal".into());
        assert!(press(&mut ide, Key::Char('l'), Some("l")));
        assert!(press(&mut ide, Key::Char('s'), Some("s")));
        assert!(ide.terminal_lines().last().unwrap().text.starts_with("\u{276F} ls"));
        assert!(press(&mut ide, Key::Enter, None));
        assert_eq!(ide.terminal.input, "");
        assert!(press(&mut ide, Key::Up, None));
        assert_eq!(ide.terminal.input, "ls");
        assert!(press(&mut ide, Key::Down, None));
        assert_eq!(ide.terminal.input, "");
        assert!(press(&mut ide, Key::Escape, None));
        assert_eq!(ide.focus, Focus::Editor);
    }
}
