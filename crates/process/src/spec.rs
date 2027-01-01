use crate::pty::{PtySize, SharedPty};
use serde::Serialize;
use std::io::{Read, Write};
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProcessError {
    #[error("cannot start `{program}`: {reason}")]
    Spawn { program: String, reason: String },
    #[error("`{program}` was not started: this folder is not trusted yet")]
    NotTrusted { program: String },
}

/// A program to run.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    /// What a captured program reads from its standard input.
    #[serde(skip)]
    pub input: Option<Vec<u8>>,
    /// A program in a pseudo-terminal does not run before it is released,
    /// so that a debugger can get hold of it first. Only on Windows.
    #[serde(skip)]
    pub held: bool,
    /// AIDE runs it for itself, whatever folder is open.
    #[serde(skip)]
    pub own: bool,
}

impl CommandSpec {
    pub fn new(program: impl Into<String>) -> Self {
        Self { program: program.into(), ..Self::default() }
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn cwd(mut self, cwd: impl Into<String>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }

    /// Gives the program `input` to read; only for [`ProcessHost::capture`].
    pub fn input(mut self, input: impl Into<Vec<u8>>) -> Self {
        self.input = Some(input.into());
        self
    }

    /// Marks a program that has nothing to do with the open folder.
    pub fn for_aide(mut self) -> Self {
        self.own = true;
        self
    }

    /// The command as a user would type it.
    pub fn display(&self) -> String {
        std::iter::once(&self.program).chain(&self.args).map(|part| quote(part)).collect::<Vec<_>>().join(" ")
    }
}

fn quote(part: &str) -> String {
    if part.is_empty() || part.contains(' ') {
        return format!("\"{part}\"");
    }

    part.to_string()
}

/// Result of running a program to completion.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Captured {
    /// Exit code; `None` when the process was killed by a signal.
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Captured {
    pub fn success(&self) -> bool {
        self.status == Some(0)
    }
}

/// A running child process. Streams can be taken once.
pub trait Child: Send + Sync {
    fn take_stdin(&self) -> Option<Box<dyn Write + Send>>;
    fn take_stdout(&self) -> Option<Box<dyn Read + Send>>;
    fn take_stderr(&self) -> Option<Box<dyn Read + Send>>;
    /// Kills the process and the processes it started.
    fn kill(&self);
    /// Blocks until the process exits; `None` when killed by a signal.
    fn wait(&self) -> Option<i32>;
    fn id(&self) -> u32;
}

pub type SharedChild = Arc<dyn Child>;

/// A program that serves a connection and runs in a terminal.
pub struct Serving {
    /// Its stdin and stdout are the connection.
    pub connection: SharedChild,
    pub terminal: SharedPty,
}

/// Starts programs.
pub trait ProcessHost: Send + Sync {
    /// Starts a program with piped stdin, stdout and stderr.
    fn spawn(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError>;
    /// Starts a program that serves one connection on a loopback TCP
    /// address, passed to it in place of `{address}` in its arguments. The
    /// stdin and stdout of the returned child are that connection.
    fn spawn_serving(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError>;
    /// The same in a pseudo-terminal, which the programs it starts share.
    fn spawn_serving_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<Serving, ProcessError>;
    /// Runs a program to completion and collects its output.
    fn capture(&self, spec: &CommandSpec) -> Result<Captured, ProcessError>;
    /// Starts a program in a pseudo-terminal of the given size, as a
    /// terminal window would.
    fn spawn_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<SharedPty, ProcessError>;
    /// Full path of a program on the search path, if it is installed.
    fn find_program(&self, name: &str) -> Option<String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_commands_with_quoting() {
        let spec = CommandSpec::new("cargo").args(["run", "--bin", "my app"]);
        assert_eq!(spec.display(), "cargo run --bin \"my app\"");
    }
}
