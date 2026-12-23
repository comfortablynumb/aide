use crate::pty::{PtySize, SharedPty};
use crate::socket::SocketChild;
use crate::spec::{Captured, Child, CommandSpec, ProcessError, ProcessHost, SharedChild};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WAIT_POLL: Duration = Duration::from_millis(15);

/// Starts real operating system processes.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealProcessHost;

/// The program to start: on Windows a bare name is looked up on `PATH`, so
/// that `.cmd` and `.bat` launchers (npm tools) start like executables.
fn resolve(program: &str) -> String {
    let bare = cfg!(windows) && !program.contains(['/', '\\']);
    let found = if bare { RealProcessHost.find_program(program) } else { None };
    // In the system's own spelling: cmd.exe reads a `/` in its own path
    // as the start of an option.
    found.map(|path| path.replace('/', std::path::MAIN_SEPARATOR_STR)).unwrap_or_else(|| program.to_string())
}

/// A program given as a relative path (`./api`, `target/debug/app`) is
/// meant from the folder the command runs in. Windows would look for it
/// from the folder AIDE itself was started in, so the folder is put in
/// front there; elsewhere the system already does what is meant.
fn in_folder(program: &str, cwd: Option<&str>, windows: bool) -> String {
    let relative_path = program.contains(['/', '\\']) && !program.starts_with(['/', '\\']) && program.chars().nth(1) != Some(':');

    match cwd.filter(|_| windows && relative_path) {
        Some(cwd) => format!("{}/{}", cwd.trim_end_matches(['/', '\\']), program.trim_start_matches("./").trim_start_matches(".\\")),
        None => program.to_string(),
    }
}

fn command(spec: &CommandSpec) -> Command {
    let mut command = Command::new(resolve(&in_folder(&spec.program, spec.cwd.as_deref(), cfg!(windows))));
    command.args(&spec.args).envs(spec.env.iter().map(|(key, value)| (key, value)));

    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }

    hide_console(&mut command);
    command
}

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_: &mut Command) {}

/// Runs the program to its end with the input it was given, if any.
fn output_of(spec: &CommandSpec) -> std::io::Result<std::process::Output> {
    let Some(input) = spec.input.clone() else {
        return command(spec).stdin(Stdio::null()).output();
    };
    let mut child = command(spec).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let mut stdin = child.stdin.take();
    // From a thread of its own, or both sides could wait on a full pipe.
    // A program that stops reading early is no error here: it says why.
    let writer = std::thread::spawn(move || stdin.as_mut().map(|stdin| stdin.write_all(&input)));
    let output = child.wait_with_output();
    let _ = writer.join();
    output
}

fn spawn_error(spec: &CommandSpec, error: std::io::Error) -> ProcessError {
    ProcessError::Spawn { program: spec.program.clone(), reason: error.to_string() }
}

/// The file names a program can have in a folder of the `PATH`, in the
/// order they are tried. On Windows the names it can start come first:
/// npm puts a shell script `npx` next to `npx.cmd`, and only the second
/// is a program there.
fn file_names(name: &str, windows: bool) -> Vec<String> {
    let extensions: &[&str] = if windows { &[".exe", ".cmd", ".bat", ""] } else { &[""] };
    extensions.iter().map(|extension| format!("{name}{extension}")).collect()
}

impl ProcessHost for RealProcessHost {
    fn spawn(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError> {
        let mut command = command(spec);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = command.spawn().map_err(|error| spawn_error(spec, error))?;
        Ok(Arc::new(RealChild { id: child.id(), child: Mutex::new(child) }))
    }

    fn spawn_serving(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError> {
        let address = crate::socket::free_address().map_err(|error| SocketChild::failed(spec, error))?;
        let process = self.spawn(&crate::socket::with_address(spec, &address))?;
        let connected = crate::socket::connect(&address).and_then(|stream| SocketChild::new(process.clone(), stream));

        match connected {
            Ok(child) => Ok(Arc::new(child)),
            Err(error) => {
                process.kill();
                Err(SocketChild::failed(spec, error))
            }
        }
    }

    fn capture(&self, spec: &CommandSpec) -> Result<Captured, ProcessError> {
        let output = output_of(spec).map_err(|error| spawn_error(spec, error))?;
        Ok(Captured {
            status: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    #[cfg(windows)]
    fn spawn_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<SharedPty, ProcessError> {
        // In the system's own spelling: the command line is read by the
        // program itself, and `cmd.exe` takes a `/` for an option.
        let program = resolve(&in_folder(&spec.program, spec.cwd.as_deref(), true)).replace('/', "\\");
        let pty = crate::pty_win::spawn(spec, &program, size).map_err(|error| spawn_error(spec, error))?;
        Ok(Arc::new(pty))
    }

    #[cfg(unix)]
    fn spawn_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<SharedPty, ProcessError> {
        let pty = crate::pty_unix::spawn(command(spec), size).map_err(|error| spawn_error(spec, error))?;
        Ok(Arc::new(pty))
    }

    fn find_program(&self, name: &str) -> Option<String> {
        let path = std::env::var_os("PATH")?;
        let names = file_names(name, cfg!(windows));

        std::env::split_paths(&path)
            .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
            .find(|candidate| candidate.is_file())
            .map(|found| found.to_string_lossy().replace('\\', "/"))
    }
}

struct RealChild {
    id: u32,
    child: Mutex<std::process::Child>,
}

impl RealChild {
    fn with<R>(&self, action: impl FnOnce(&mut std::process::Child) -> R) -> Option<R> {
        self.child.lock().ok().map(|mut child| action(&mut child))
    }
}

impl Child for RealChild {
    fn take_stdin(&self) -> Option<Box<dyn Write + Send>> {
        self.with(|child| child.stdin.take())?.map(|pipe| Box::new(pipe) as Box<dyn Write + Send>)
    }

    fn take_stdout(&self) -> Option<Box<dyn Read + Send>> {
        self.with(|child| child.stdout.take())?.map(|pipe| Box::new(pipe) as Box<dyn Read + Send>)
    }

    fn take_stderr(&self) -> Option<Box<dyn Read + Send>> {
        self.with(|child| child.stderr.take())?.map(|pipe| Box::new(pipe) as Box<dyn Read + Send>)
    }

    fn kill(&self) {
        kill_tree(self.id);
        self.with(|child| drop(child.kill()));
    }

    /// Polls instead of blocking inside the lock, so `kill` stays possible.
    fn wait(&self) -> Option<i32> {
        loop {
            match self.with(|child| child.try_wait()) {
                Some(Ok(Some(status))) => return status.code(),
                Some(Ok(None)) => std::thread::sleep(WAIT_POLL),
                _ => return None,
            }
        }
    }

    fn id(&self) -> u32 {
        self.id
    }
}

/// Build tools start the real program as a grandchild; take the tree down.
#[cfg(windows)]
pub(crate) fn kill_tree(id: u32) {
    let mut command = Command::new("taskkill");
    command.args(["/PID", &id.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
    hide_console(&mut command);
    let _ = command.status();
}

#[cfg(not(windows))]
fn kill_tree(_: u32) {}

#[cfg(test)]
mod tests {
    use super::{file_names, in_folder};

    #[test]
    fn a_relative_program_path_is_taken_from_the_folder_of_the_command_on_windows() {
        assert_eq!(in_folder("./api", Some("C:/w/svc"), true), "C:/w/svc/api");
        assert_eq!(in_folder("target\\debug\\app", Some("C:/w/"), true), "C:/w/target\\debug\\app");
        assert_eq!(in_folder("./api", Some("/w"), false), "./api");
        assert_eq!(in_folder("cargo", Some("C:/w"), true), "cargo");
        assert_eq!(in_folder("C:/bin/tool.exe", Some("C:/w"), true), "C:/bin/tool.exe");
        assert_eq!(in_folder("/bin/sh", Some("C:/w"), true), "/bin/sh");
        assert_eq!(in_folder("./api", None, true), "./api");
    }

    #[test]
    fn windows_tries_the_names_it_can_start_before_the_bare_one() {
        assert_eq!(file_names("npx", true), ["npx.exe", "npx.cmd", "npx.bat", "npx"]);
        assert_eq!(file_names("npx", false), ["npx"]);
    }
}
