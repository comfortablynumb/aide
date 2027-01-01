//! A process host that starts nothing while its gate is closed: for a
//! folder that nobody has said can be trusted. What AIDE runs for itself
//! passes.

use crate::pty::{PtySize, SharedPty};
use crate::spec::{Captured, CommandSpec, ProcessError, ProcessHost, Serving, SharedChild};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Whether programs may be started.
#[derive(Debug, Default)]
pub struct Gate {
    open: AtomicBool,
    /// Nothing closes it any more.
    stays_open: AtomicBool,
    refused: AtomicBool,
}

impl Gate {
    /// One that lets everything pass, for good.
    pub fn opened() -> Self {
        let gate = Self::default();
        gate.keep_open();
        gate
    }

    pub fn is_open(&self) -> bool {
        self.stays_open.load(Ordering::SeqCst) || self.open.load(Ordering::SeqCst)
    }

    pub fn set_open(&self, open: bool) {
        self.open.store(open, Ordering::SeqCst);
    }

    pub fn keep_open(&self) {
        self.stays_open.store(true, Ordering::SeqCst);
    }

    /// Notes that something was not done because the gate is closed.
    pub fn refuse(&self) {
        self.refused.store(true, Ordering::SeqCst);
    }

    /// Whether a program was refused since the last call.
    pub fn take_refused(&self) -> bool {
        self.refused.swap(false, Ordering::SeqCst)
    }

    fn check(&self, spec: &CommandSpec) -> Result<(), ProcessError> {
        if self.is_open() || spec.own {
            return Ok(());
        }

        self.refuse();
        Err(ProcessError::NotTrusted { program: spec.program.clone() })
    }
}

/// Starts programs through another host while the gate is open.
pub struct GatedHost {
    host: Arc<dyn ProcessHost>,
    gate: Arc<Gate>,
}

impl GatedHost {
    pub fn new(host: Arc<dyn ProcessHost>, gate: Arc<Gate>) -> Self {
        Self { host, gate }
    }
}

impl ProcessHost for GatedHost {
    fn spawn(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError> {
        self.gate.check(spec).and_then(|()| self.host.spawn(spec))
    }

    fn spawn_serving(&self, spec: &CommandSpec) -> Result<SharedChild, ProcessError> {
        self.gate.check(spec).and_then(|()| self.host.spawn_serving(spec))
    }

    fn spawn_serving_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<Serving, ProcessError> {
        self.gate.check(spec).and_then(|()| self.host.spawn_serving_pty(spec, size))
    }

    fn capture(&self, spec: &CommandSpec) -> Result<Captured, ProcessError> {
        self.gate.check(spec).and_then(|()| self.host.capture(spec))
    }

    fn spawn_pty(&self, spec: &CommandSpec, size: PtySize) -> Result<SharedPty, ProcessError> {
        self.gate.check(spec).and_then(|()| self.host.spawn_pty(spec, size))
    }

    /// Looking for a program starts none.
    fn find_program(&self, name: &str) -> Option<String> {
        self.host.find_program(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{MockProcessHost, MockRun};

    #[test]
    fn nothing_starts_while_the_gate_is_closed() {
        let mock = Arc::new(MockProcessHost::new().installed("git").on("git", MockRun::ok("fine")));
        let gate = Arc::new(Gate::default());
        let host = GatedHost::new(mock.clone(), gate.clone());
        let (spec, size) = (CommandSpec::new("git").args(["status"]), PtySize { rows: 24, cols: 80 });
        assert_eq!(host.find_program("git").as_deref(), Some("/usr/bin/git"));
        assert!(!gate.take_refused());
        assert!(host.capture(&spec).is_err() && host.spawn(&spec).is_err() && host.spawn_serving(&spec).is_err());
        assert!(host.spawn_pty(&spec, size).is_err() && host.spawn_serving_pty(&spec, size).is_err());
        assert!(mock.displayed_runs().is_empty() && gate.take_refused() && !gate.take_refused());
        assert_eq!(host.capture(&spec).unwrap_err().to_string(), "`git` was not started: this folder is not trusted yet");
        gate.take_refused();
        assert!(host.capture(&spec.clone().for_aide()).is_ok() && !gate.take_refused(), "what AIDE needs for itself");
        gate.set_open(true);
        assert_eq!(host.capture(&spec).unwrap().stdout, "fine");
        gate.keep_open();
        gate.set_open(false);
        assert!(gate.is_open() && Gate::opened().is_open());
    }
}
