use crate::config::RunConfig;
use aide_process::{byte_queue, read_to_queue, spawn_line_reader, wait_heard, ByteReceiver, CommandSpec, ProcessError, ProcessHost, PtySize, SharedPty};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
    /// Lines written by the runner itself, such as the command being run.
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEvent {
    Output {
        stream: Stream,
        line: String,
    },
    /// The program wrote to the terminal it runs in: take it from the
    /// queue that came with the terminal.
    Written,
    /// All steps are done. `code` is the last exit code; `None` when a
    /// program could not start or was killed.
    Finished {
        code: Option<i32>,
        stopped: bool,
    },
}

pub type EventSink = Arc<dyn Fn(RunEvent) + Send + Sync>;

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    /// Kills the program of the running step.
    kill: Mutex<Option<Kill>>,
    stdin: Mutex<Option<Box<dyn Write + Send>>>,
}

type Kill = Arc<dyn Fn() + Send + Sync>;

impl Shared {
    /// Remembers how to kill the program that was just started, and does
    /// so if the run was stopped in the meantime.
    fn started(&self, kill: Kill) {
        set(&self.kill, Some(kill.clone()));

        if self.stopped.load(Ordering::SeqCst) {
            kill();
        }
    }
}

/// Told the id of the process once the program itself was started, after
/// the steps that build it.
pub type OnProgram = Box<dyn FnOnce(u32) + Send>;

/// Gets the terminal of the program and what it writes there, before the
/// first event about it.
pub type OnTerminal = Box<dyn FnOnce(SharedPty, ByteReceiver) + Send>;

/// The terminal the program of the last step runs in.
pub struct InTerminal {
    pub size: PtySize,
    pub opened: OnTerminal,
}

/// How the program of the last step is started, and who hears of it.
#[derive(Default)]
pub struct Launch {
    pub on_program: Option<OnProgram>,
    /// Without one the program writes to pipes and is read by lines.
    pub terminal: Option<InTerminal>,
}

/// A running configuration.
pub struct Session {
    shared: Arc<Shared>,
}

impl Session {
    /// Kills the running step and skips the remaining ones.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::SeqCst);

        if let Some(kill) = self.shared.kill.lock().ok().and_then(|kill| kill.clone()) {
            kill();
        }
    }

    /// Writes text to the standard input of the running program.
    pub fn send_input(&self, text: &str) -> bool {
        let Ok(mut stdin) = self.shared.stdin.lock() else {
            return false;
        };

        match stdin.as_mut() {
            Some(pipe) => pipe.write_all(text.as_bytes()).and_then(|_| pipe.flush()).is_ok(),
            None => false,
        }
    }
}

/// Runs the steps of `config` in order on a background thread, reporting
/// output and completion through `sink`.
pub fn start(config: &RunConfig, host: Arc<dyn ProcessHost>, sink: EventSink) -> Session {
    start_as(config, host, sink, Launch::default())
}

/// Like [`start`], with the program of the last step started as `launch`
/// says.
pub fn start_as(config: &RunConfig, host: Arc<dyn ProcessHost>, sink: EventSink, launch: Launch) -> Session {
    let shared = Arc::new(Shared::default());
    let (steps, worker) = (config.steps.clone(), shared.clone());

    std::thread::spawn(move || {
        let (mut code, mut launch) = (Some(0), Some(launch));

        for (index, step) in steps.iter().enumerate() {
            if worker.stopped.load(Ordering::SeqCst) {
                break;
            }

            let own = launch.take_if(|_| index + 1 == steps.len()).unwrap_or_default();
            code = run_step((step, own), host.as_ref(), &worker, &sink).unwrap_or_else(|error| {
                sink(RunEvent::Output { stream: Stream::Stderr, line: error.to_string() });
                None
            });

            if code != Some(0) {
                break;
            }
        }

        sink(RunEvent::Finished { code, stopped: worker.stopped.load(Ordering::SeqCst) });
    });

    Session { shared }
}

/// The exit code of a step, or why it could not start.
type StepResult = Result<Option<i32>, ProcessError>;

fn run_step((step, launch): (&CommandSpec, Launch), host: &dyn ProcessHost, shared: &Shared, sink: &EventSink) -> StepResult {
    sink(RunEvent::Output { stream: Stream::Info, line: format!("> {}", step.display()) });

    match launch.terminal {
        Some(terminal) => run_in_terminal((step, terminal, launch.on_program), host, shared, sink),
        None => run_on_pipes((step, launch.on_program), host, shared, sink),
    }
}

fn run_on_pipes((step, on_program): (&CommandSpec, Option<OnProgram>), host: &dyn ProcessHost, shared: &Shared, sink: &EventSink) -> StepResult {
    let child = host.spawn(step)?;

    if let Some(on_program) = on_program {
        on_program(child.id());
    }

    set(&shared.stdin, child.take_stdin());
    let killed = child.clone();
    shared.started(Arc::new(move || killed.kill()));
    let readers = [(child.take_stdout(), Stream::Stdout), (child.take_stderr(), Stream::Stderr)].map(|(pipe, stream)| {
        let sink = sink.clone();
        pipe.map(|pipe| spawn_line_reader(pipe, move |line| sink(RunEvent::Output { stream, line })))
    });
    let code = child.wait();

    for reader in readers.into_iter().flatten() {
        let _ = reader.join();
    }

    set(&shared.kill, None);
    set(&shared.stdin, None);
    Ok(code)
}

fn run_in_terminal(
    (step, terminal, on_program): (&CommandSpec, InTerminal, Option<OnProgram>),
    host: &dyn ProcessHost,
    shared: &Shared,
    sink: &EventSink,
) -> StepResult {
    let pty = host.spawn_pty(step, terminal.size)?;
    let (writer, written) = byte_queue();
    (terminal.opened)(pty.clone(), written);

    if let Some(on_program) = on_program {
        on_program(pty.id());
    }

    let killed = pty.clone();
    shared.started(Arc::new(move || killed.kill()));
    let (reading, read) = channel();

    if let Some(output) = pty.take_output() {
        let sink = sink.clone();
        std::thread::spawn(move || {
            read_to_queue(output, &writer, || sink(RunEvent::Written));
            drop(reading);
        });
    }

    let code = wait_heard(pty.as_ref(), &read);
    set(&shared.kill, None);
    Ok(code)
}

fn set<T>(slot: &Mutex<Option<T>>, value: Option<T>) {
    if let Ok(mut slot) = slot.lock() {
        *slot = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Action, Toolchain};
    use aide_process::{MockProcessHost, MockRun};

    fn run(host: MockProcessHost, steps: &[&str]) -> Vec<RunEvent> {
        run_as(host, steps, Launch::default())
    }

    fn run_as(host: MockProcessHost, steps: &[&str], launch: Launch) -> Vec<RunEvent> {
        let mut config = RunConfig::new("t", Action::Run, Toolchain::File);
        config.steps = steps.iter().map(|program| CommandSpec::new(*program)).collect();
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        start_as(&config, Arc::new(host), Arc::new(move |event| drop(sender.lock().unwrap().send(event))), launch);
        let mut events = Vec::new();

        for event in receiver {
            let done = matches!(event, RunEvent::Finished { .. });
            events.push(event);

            if done {
                break;
            }
        }

        events
    }

    fn lines(events: &[RunEvent], wanted: Stream) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match event {
                RunEvent::Output { stream, line } if *stream == wanted => Some(line.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn runs_steps_in_order_and_reports_output() {
        let host = MockProcessHost::new().on("build", MockRun::ok("compiled")).on("app", MockRun::ok("hello\nworld"));
        let events = run(host, &["build", "app"]);
        assert_eq!(lines(&events, Stream::Info), ["> build", "> app"]);
        assert_eq!(lines(&events, Stream::Stdout), ["compiled", "hello", "world"]);
        assert_eq!(events.last(), Some(&RunEvent::Finished { code: Some(0), stopped: false }));
    }

    #[test]
    fn only_the_program_runs_in_the_terminal_and_all_it_wrote_comes_before_its_end() {
        let host = MockProcessHost::new().on("build", MockRun::ok("compiled")).on("app", MockRun { status: 3, ..MockRun::ok("Number: ") });
        let (ptys, (opened, given)) = (host.ptys.clone(), channel());
        let (told, heard) = channel();
        let launch = Launch {
            on_program: Some(Box::new(move |id| {
                let _ = told.send(id);
            })),
            terminal: Some(InTerminal { size: PtySize { rows: 5, cols: 40 }, opened: Box::new(move |pty, written| drop(opened.send((pty.id(), written)))) }),
        };
        let events = run_as(host, &["build", "app"], launch);
        assert_eq!((lines(&events, Stream::Info), lines(&events, Stream::Stdout)), (vec!["> build".into(), "> app".into()], vec!["compiled".into()]));
        assert_eq!(events[events.len() - 2..], [RunEvent::Written, RunEvent::Finished { code: Some(3), stopped: false }]);
        let (id, written) = given.recv().unwrap();
        assert_eq!((id, heard.recv().unwrap(), ptys.lock().unwrap().len(), written.take(100)), (1, 1, 1, b"Number: ".to_vec()));
        assert_eq!(*ptys.lock().unwrap()[0].sizes.lock().unwrap(), [PtySize { rows: 5, cols: 40 }]);
    }

    #[test]
    fn stops_after_a_failing_step_or_a_missing_program() {
        let host = MockProcessHost::new().on("build", MockRun::failing("error: no", 1)).on("app", MockRun::ok("never"));
        let events = run(host, &["build", "app"]);
        assert_eq!(lines(&events, Stream::Stderr), ["error: no"]);
        assert_eq!(events.last(), Some(&RunEvent::Finished { code: Some(1), stopped: false }));
        let events = run(MockProcessHost::new(), &["ghost"]);
        assert_eq!(events.last(), Some(&RunEvent::Finished { code: None, stopped: false }));
        assert!(lines(&events, Stream::Stderr)[0].contains("cannot start `ghost`"));
    }
}
