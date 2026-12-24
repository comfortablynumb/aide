use crate::config::RunConfig;
use aide_process::{spawn_line_reader, CommandSpec, ProcessHost, SharedChild};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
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
    child: Mutex<Option<SharedChild>>,
    stdin: Mutex<Option<Box<dyn Write + Send>>>,
}

/// Told the id of the process once the program itself was started, after
/// the steps that build it.
pub type OnProgram = Box<dyn FnOnce(u32) + Send>;

/// A running configuration.
pub struct Session {
    shared: Arc<Shared>,
}

impl Session {
    /// Kills the running step and skips the remaining ones.
    pub fn stop(&self) {
        self.shared.stopped.store(true, Ordering::SeqCst);

        if let Some(child) = self.shared.child.lock().ok().and_then(|child| child.clone()) {
            child.kill();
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
    start_watched(config, host, sink, None)
}

/// Like [`start`]; `on_program` hears of the process of the last step.
pub fn start_watched(config: &RunConfig, host: Arc<dyn ProcessHost>, sink: EventSink, mut on_program: Option<OnProgram>) -> Session {
    let shared = Arc::new(Shared::default());
    let (steps, worker) = (config.steps.clone(), shared.clone());

    std::thread::spawn(move || {
        let mut code = Some(0);

        for (index, step) in steps.iter().enumerate() {
            if worker.stopped.load(Ordering::SeqCst) {
                break;
            }

            let told = on_program.take_if(|_| index + 1 == steps.len());
            code = run_step((step, told), host.as_ref(), &worker, &sink);

            if code != Some(0) {
                break;
            }
        }

        sink(RunEvent::Finished { code, stopped: worker.stopped.load(Ordering::SeqCst) });
    });

    Session { shared }
}

fn run_step((step, on_program): (&CommandSpec, Option<OnProgram>), host: &dyn ProcessHost, shared: &Shared, sink: &EventSink) -> Option<i32> {
    sink(RunEvent::Output { stream: Stream::Info, line: format!("> {}", step.display()) });
    let child = match host.spawn(step) {
        Ok(child) => child,
        Err(error) => {
            sink(RunEvent::Output { stream: Stream::Stderr, line: error.to_string() });
            return None;
        }
    };

    if let Some(on_program) = on_program {
        on_program(child.id());
    }

    set(&shared.stdin, child.take_stdin());
    set(&shared.child, Some(child.clone()));
    let readers = [(child.take_stdout(), Stream::Stdout), (child.take_stderr(), Stream::Stderr)].map(|(pipe, stream)| {
        let sink = sink.clone();
        pipe.map(|pipe| spawn_line_reader(pipe, move |line| sink(RunEvent::Output { stream, line })))
    });
    let code = child.wait();

    for reader in readers.into_iter().flatten() {
        let _ = reader.join();
    }

    set(&shared.child, None);
    set(&shared.stdin, None);
    code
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
    use std::sync::mpsc::channel;

    fn run(host: MockProcessHost, steps: &[&str]) -> Vec<RunEvent> {
        let mut config = RunConfig::new("t", Action::Run, Toolchain::File);
        config.steps = steps.iter().map(|program| CommandSpec::new(*program)).collect();
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        start(&config, Arc::new(host), Arc::new(move |event| drop(sender.lock().unwrap().send(event))));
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
