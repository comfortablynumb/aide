use crate::pty::{Pty, PtySize, SharedPty};
use crate::spec::{Captured, Child, CommandSpec, ProcessError, ProcessHost, Serving, SharedChild};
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
    /// The programs started without a terminal, in order.
    children: Mutex<Vec<Arc<MockChild>>>,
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

    /// The same from now on, in place of what was said before.
    pub fn now(&self, prefix: &str, run: MockRun) {
        self.rules.lock().unwrap().insert(0, (prefix.to_string(), run));
    }

    /// Makes `find_program` report `name` as installed.
    pub fn installed(self, name: &str) -> Self {
        self.programs.lock().unwrap().push(name.to_string());
        self
    }

    pub fn displayed_runs(&self) -> Vec<String> {
        self.runs.lock().unwrap().iter().map(CommandSpec::display).collect()
    }

    /// What was written to the standard input of the program started as
    /// number `started` so far.
    pub fn input_of(&self, started: usize) -> String {
        self.children.lock().unwrap().get(started).map(|child| child.written()).unwrap_or_default()
    }

    fn terminal(&self, run: MockRun, size: PtySize) -> SharedPty {
        let pty = Arc::new(MockPty { child: MockChild::new(run), sizes: Mutex::new(vec![size]), released: Mutex::new(false) });
        self.ptys.lock().unwrap().push(pty.clone());
        pty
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
        let child = Arc::new(MockChild::new(self.lookup(spec)?));
        self.children.lock().unwrap().push(child.clone());
        Ok(child)
    }

    /// The scripted output stands in for what the connection would carry.
    fn spawn_serving(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError> {
        self.spawn(&crate::socket::with_address(spec, "127.0.0.1:0"))
    }

    /// The scripted error output is what appears in the terminal.
    fn spawn_serving_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<Serving, ProcessError> {
        let run = self.lookup(&crate::socket::with_address(spec, "127.0.0.1:0"))?;
        let terminal = self.terminal(MockRun { stdout: String::new(), ..run.clone() }, size);
        Ok(Serving { connection: Arc::new(MockChild::new(MockRun { stderr: String::new(), ..run })), terminal })
    }

    fn capture(&self, spec: &CommandSpec) -> Result<Captured, ProcessError> {
        let run = self.lookup(spec)?;
        Ok(Captured { status: Some(run.status), stdout: run.stdout, stderr: run.stderr })
    }

    fn spawn_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<SharedPty, ProcessError> {
        Ok(self.terminal(self.lookup(spec)?, size))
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

    fn written(&self) -> String {
        String::from_utf8_lossy(&self.stdin.lock().unwrap()).into_owned()
    }

    pub fn was_killed(&self) -> bool {
        *self.end.killed.lock().unwrap()
    }
}

/// A finished program in a pseudo-terminal: replays the scripted output
/// as what it drew, with the line ends of a terminal, and records what
/// was typed and the sizes it was given.
pub struct MockPty {
    child: MockChild,
    pub sizes: Mutex<Vec<PtySize>>,
    released: Mutex<bool>,
}

impl MockPty {
    /// What was typed into the terminal.
    pub fn typed(&self) -> String {
        self.child.written()
    }

    pub fn was_killed(&self) -> bool {
        self.child.was_killed()
    }

    pub fn was_released(&self) -> bool {
        *self.released.lock().unwrap()
    }
}

impl Pty for MockPty {
    fn take_output(&self) -> Option<Box<dyn Read + Send>> {
        let run = &self.child.run;
        let drawn = format!("{}{}", run.stdout, run.stderr).replace("\r\n", "\n").replace('\n', "\r\n");
        let output = take_once(&self.child.stdout_taken, &drawn)?;
        Some(if run.lasts { Box::new(output.chain(Silence(self.child.end.clone()))) } else { output })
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

    fn id(&self) -> u32 {
        self.child.id()
    }

    fn release(&self) {
        *self.released.lock().unwrap() = true;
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
