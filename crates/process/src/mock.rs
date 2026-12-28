use crate::pty::{Pty, PtySize, SharedPty};
use crate::spec::{Captured, Child, CommandSpec, ProcessError, ProcessHost, SharedChild};
use std::io::{Cursor, Read, Write};
use std::sync::{Arc, Condvar, Mutex};

/// What a scripted program prints and returns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MockRun {
    pub stdout: String,
    pub stderr: String,
    pub status: i32,
    /// It runs until it is killed, as a server does.
    pub lasts: bool,
}

impl MockRun {
    pub fn ok(stdout: &str) -> Self {
        Self { stdout: stdout.to_string(), ..Self::default() }
    }

    pub fn lasting() -> Self {
        Self { lasts: true, ..Self::default() }
    }

    pub fn failing(stderr: &str, status: i32) -> Self {
        Self { stderr: stderr.to_string(), status, ..Self::default() }
    }
}

type Rule = (String, MockRun);

/// A process host scripted by command-line prefix. Records what was run.
#[derive(Default)]
pub struct MockProcessHost {
    rules: Mutex<Vec<Rule>>,
    programs: Mutex<Vec<String>>,
    pub runs: Mutex<Vec<CommandSpec>>,
    /// The pseudo-terminals started, oldest first.
    pub ptys: Arc<Mutex<Vec<Arc<MockPty>>>>,
}

impl MockProcessHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// Commands whose display form starts with `prefix` behave like `run`.
    pub fn on(self, prefix: &str, run: MockRun) -> Self {
        self.rules.lock().unwrap().push((prefix.to_string(), run));
        self
    }

    /// Makes `find_program` report `name` as installed.
    pub fn installed(self, name: &str) -> Self {
        self.programs.lock().unwrap().push(name.to_string());
        self
    }

    pub fn displayed_runs(&self) -> Vec<String> {
        self.runs.lock().unwrap().iter().map(CommandSpec::display).collect()
    }

    fn lookup(&self, spec: &CommandSpec) -> Result<MockRun, ProcessError> {
        self.runs.lock().unwrap().push(spec.clone());
        let display = spec.display();
        let rules = self.rules.lock().unwrap();
        let found = rules.iter().find(|(prefix, _)| display.starts_with(prefix.as_str())).map(|(_, run)| run.clone());
        found.ok_or(ProcessError::Spawn { program: spec.program.clone(), reason: "program not found".to_string() })
    }
}

impl ProcessHost for MockProcessHost {
    fn spawn(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError> {
        Ok(Arc::new(MockChild::new(self.lookup(spec)?)))
    }

    /// The scripted output stands in for what the connection would carry.
    fn spawn_serving(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError> {
        self.spawn(&crate::socket::with_address(spec, "127.0.0.1:0"))
    }

    fn capture(&self, spec: &CommandSpec) -> Result<Captured, ProcessError> {
        let run = self.lookup(spec)?;
        Ok(Captured { status: Some(run.status), stdout: run.stdout, stderr: run.stderr })
    }

    fn spawn_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<SharedPty, ProcessError> {
        let pty = Arc::new(MockPty { child: MockChild::new(self.lookup(spec)?), sizes: Mutex::new(vec![size]) });
        self.ptys.lock().unwrap().push(pty.clone());
        Ok(pty)
    }

    fn find_program(&self, name: &str) -> Option<String> {
        self.programs.lock().unwrap().iter().find(|program| *program == name).map(|program| format!("/usr/bin/{program}"))
    }
}

/// Whether a program was killed, for those who wait for that.
#[derive(Default)]
struct End {
    killed: Mutex<bool>,
    told: Condvar,
}

impl End {
    fn wait(&self) {
        drop(self.told.wait_while(self.killed.lock().unwrap(), |killed| !*killed));
    }
}

/// The output of a program that lasts: it says nothing, and ends with it.
struct Silence(Arc<End>);

impl Read for Silence {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        self.0.wait();
        Ok(0)
    }
}

/// A finished process replaying scripted output; records its stdin.
pub struct MockChild {
    run: MockRun,
    stdout_taken: Mutex<bool>,
    stderr_taken: Mutex<bool>,
    end: Arc<End>,
    pub stdin: Arc<Mutex<Vec<u8>>>,
}

impl MockChild {
    pub fn new(run: MockRun) -> Self {
        Self { run, stdout_taken: Mutex::new(false), stderr_taken: Mutex::new(false), end: Arc::default(), stdin: Arc::default() }
    }

    pub fn was_killed(&self) -> bool {
        *self.end.killed.lock().unwrap()
    }
}

/// A finished program in a pseudo-terminal: replays the scripted
/// standard output as what it drew, records what was typed and the
/// sizes it was given.
pub struct MockPty {
    child: MockChild,
    pub sizes: Mutex<Vec<PtySize>>,
}

impl MockPty {
    /// What was typed into the terminal.
    pub fn typed(&self) -> String {
        String::from_utf8_lossy(&self.child.stdin.lock().unwrap()).into_owned()
    }

    pub fn was_killed(&self) -> bool {
        self.child.was_killed()
    }
}

impl Pty for MockPty {
    fn take_output(&self) -> Option<Box<dyn Read + Send>> {
        self.child.take_stdout()
    }

    fn take_input(&self) -> Option<Box<dyn Write + Send>> {
        self.child.take_stdin()
    }

    fn resize(&self, size: PtySize) {
        self.sizes.lock().unwrap().push(size);
    }

    fn kill(&self) {
        self.child.kill();
    }

    fn wait(&self) -> Option<i32> {
        self.child.wait()
    }
}

struct SharedWriter(Arc<Mutex<Vec<u8>>>);

impl Write for SharedWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn take_once(flag: &Mutex<bool>, text: &str) -> Option<Box<dyn Read + Send>> {
    let mut taken = flag.lock().unwrap();

    if *taken {
        return None;
    }

    *taken = true;
    Some(Box::new(Cursor::new(text.as_bytes().to_vec())))
}

impl Child for MockChild {
    fn take_stdin(&self) -> Option<Box<dyn Write + Send>> {
        Some(Box::new(SharedWriter(self.stdin.clone())))
    }

    fn take_stdout(&self) -> Option<Box<dyn Read + Send>> {
        let output = take_once(&self.stdout_taken, &self.run.stdout)?;
        Some(if self.run.lasts { Box::new(output.chain(Silence(self.end.clone()))) } else { output })
    }

    fn take_stderr(&self) -> Option<Box<dyn Read + Send>> {
        take_once(&self.stderr_taken, &self.run.stderr)
    }

    fn kill(&self) {
        *self.end.killed.lock().unwrap() = true;
        self.end.told.notify_all();
    }

    fn wait(&self) -> Option<i32> {
        if self.run.lasts {
            self.end.wait();
        }

        Some(self.run.status)
    }

    fn id(&self) -> u32 {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replays_scripted_runs_by_prefix() {
        let host = MockProcessHost::new().on("cargo build", MockRun::failing("error: nope", 101)).installed("cargo");
        let captured = host.capture(&CommandSpec::new("cargo").args(["build", "--release"])).unwrap();
        assert_eq!((captured.status, captured.stderr.as_str()), (Some(101), "error: nope"));
        assert!(host.capture(&CommandSpec::new("go")).is_err());
        assert_eq!(host.find_program("cargo").as_deref(), Some("/usr/bin/cargo"));
        assert_eq!(host.displayed_runs(), ["cargo build --release", "go"]);
    }
}
