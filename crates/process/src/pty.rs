//! Pseudo-terminals: a program started in one believes it runs in a
//! terminal, so programs with a full-screen interface work.

use crate::spec::Child;
use std::io::{Read, Write};
use std::sync::Arc;

/// Lines and columns of a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtySize {
    pub rows: u16,
    pub cols: u16,
}

/// A program running in a pseudo-terminal. Streams can be taken once.
pub trait Pty: Send + Sync {
    /// What the program writes to its terminal.
    fn take_output(&self) -> Option<Box<dyn Read + Send>>;
    /// What is typed into the terminal.
    fn take_input(&self) -> Option<Box<dyn Write + Send>>;
    fn resize(&self, size: PtySize);
    /// Kills the program and the programs it started; nothing happens
    /// once it has ended.
    fn kill(&self);
    /// Blocks until the program exits; `None` when killed by a signal.
    /// The output ends once this has returned.
    fn wait(&self) -> Option<i32>;
    /// The process of the program.
    fn id(&self) -> u32;
    /// Lets a program run that was started [held](crate::CommandSpec::held).
    fn release(&self) {}
}

pub type SharedPty = Arc<dyn Pty>;

/// A program in a terminal as one that is only ended and waited for: its
/// streams are those of the terminal.
pub(crate) struct PtyChild(pub(crate) SharedPty);

impl Child for PtyChild {
    fn take_stdin(&self) -> Option<Box<dyn Write + Send>> {
        None
    }

    fn take_stdout(&self) -> Option<Box<dyn Read + Send>> {
        None
    }

    fn take_stderr(&self) -> Option<Box<dyn Read + Send>> {
        None
    }

    fn kill(&self) {
        self.0.kill();
    }

    fn wait(&self) -> Option<i32> {
        self.0.wait()
    }

    fn id(&self) -> u32 {
        self.0.id()
    }
}

/// What programs read to know the terminal they run in.
pub(crate) const TERMINAL_ENV: [(&str, &str); 2] = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];

/// An argument as the Windows command line carries it: quoted when it
/// has spaces, with its quotes and the backslashes before them escaped.
fn quote_argument(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.to_string();
    }

    let mut quoted = String::from("\"");
    let mut backslashes = 0;

    for c in argument.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(backslashes + 1));
                backslashes = 0;
            }
            _ => backslashes = 0,
        }

        quoted.push(c);
    }

    quoted.push_str(&"\\".repeat(backslashes));
    quoted.push('"');
    quoted
}

/// The Windows command line of a program and its arguments. A `.cmd` or
/// `.bat` launcher (npm tools) is not a program: the command
/// interpreter runs it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn command_line(program: &str, arguments: &[String]) -> String {
    let line = std::iter::once(program).chain(arguments.iter().map(String::as_str)).map(quote_argument).collect::<Vec<_>>().join(" ");
    let lower = program.to_lowercase();

    match lower.ends_with(".cmd") || lower.ends_with(".bat") {
        true => format!("cmd.exe /d /s /c \"{line}\""),
        false => line,
    }
}

/// The variables of this process with `extra` added or replacing them;
/// Windows names are compared without case.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn merged_environment(current: Vec<(String, String)>, extra: &[(String, String)]) -> Vec<(String, String)> {
    let replaced = |name: &str| extra.iter().any(|(other, _)| other.eq_ignore_ascii_case(name));
    current.into_iter().filter(|(name, _)| !replaced(name)).chain(extra.iter().cloned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn arguments_with_spaces_and_quotes_are_quoted() {
        assert_eq!(command_line("C:\\bin\\claude.exe", &words(&["--model", "a b", "say \"hi\"", "C:\\dir with space\\", ""])), {
            "C:\\bin\\claude.exe --model \"a b\" \"say \\\"hi\\\"\" \"C:\\dir with space\\\\\" \"\""
        });
    }

    #[test]
    fn a_launcher_script_runs_through_the_command_interpreter() {
        assert_eq!(
            command_line("C:\\Program Files\\nodejs\\codex.CMD", &words(&["-m", "x"])),
            "cmd.exe /d /s /c \"\"C:\\Program Files\\nodejs\\codex.CMD\" -m x\""
        );
    }

    #[test]
    fn added_variables_replace_those_of_the_same_name() {
        let pair = |name: &str, value: &str| (name.to_string(), value.to_string());
        let merged = merged_environment(vec![pair("Path", "a"), pair("Term", "dumb")], &[pair("TERM", "xterm-256color"), pair("X", "1")]);
        assert_eq!(merged, [pair("Path", "a"), pair("TERM", "xterm-256color"), pair("X", "1")]);
    }
}
