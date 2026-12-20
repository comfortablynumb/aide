//! Programs that serve a protocol on a TCP port instead of their standard
//! streams (Delve's debug adapter does).

use crate::spec::{Child, CommandSpec, ProcessError, SharedChild};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Placeholder in the arguments for the address the program should serve.
pub const ADDRESS_PLACEHOLDER: &str = "{address}";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_POLL: Duration = Duration::from_millis(50);

/// `spec` with the address placeholder in its arguments filled in.
pub fn with_address(spec: &CommandSpec, address: &str) -> CommandSpec {
    let mut spec = spec.clone();

    for arg in &mut spec.args {
        *arg = arg.replace(ADDRESS_PLACEHOLDER, address);
    }

    spec
}

/// A loopback address with a port that is free right now.
pub(crate) fn free_address() -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.to_string())
}

/// Connects to a program that was just started, waiting for it to listen.
pub(crate) fn connect(address: &str) -> std::io::Result<TcpStream> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;

    loop {
        match TcpStream::connect(address) {
            Ok(stream) => return Ok(stream),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => std::thread::sleep(CONNECT_POLL),
        }
    }
}

/// A process whose "standard streams" are a TCP connection to it.
pub(crate) struct SocketChild {
    process: SharedChild,
    reader: Mutex<Option<TcpStream>>,
    writer: Mutex<Option<TcpStream>>,
}

impl SocketChild {
    pub(crate) fn new(process: SharedChild, stream: TcpStream) -> std::io::Result<Self> {
        let writer = stream.try_clone()?;
        Ok(Self { process, reader: Mutex::new(Some(stream)), writer: Mutex::new(Some(writer)) })
    }

    pub(crate) fn failed(spec: &CommandSpec, error: std::io::Error) -> ProcessError {
        ProcessError::Spawn { program: spec.program.clone(), reason: format!("no connection to it: {error}") }
    }
}

fn take(slot: &Mutex<Option<TcpStream>>) -> Option<TcpStream> {
    slot.lock().ok()?.take()
}

impl Child for SocketChild {
    fn take_stdin(&self) -> Option<Box<dyn Write + Send>> {
        take(&self.writer).map(|stream| Box::new(stream) as Box<dyn Write + Send>)
    }

    fn take_stdout(&self) -> Option<Box<dyn Read + Send>> {
        take(&self.reader).map(|stream| Box::new(stream) as Box<dyn Read + Send>)
    }

    fn take_stderr(&self) -> Option<Box<dyn Read + Send>> {
        self.process.take_stderr()
    }

    fn kill(&self) {
        for slot in [&self.reader, &self.writer] {
            if let Some(stream) = take(slot) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }

        self.process.kill();
    }

    fn wait(&self) -> Option<i32> {
        self.process.wait()
    }

    fn id(&self) -> u32 {
        self.process.id()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_the_address() {
        let spec = CommandSpec::new("dlv").args(["dap", "--listen={address}"]);
        assert_eq!(with_address(&spec, "127.0.0.1:4000").display(), "dlv dap --listen=127.0.0.1:4000");
    }
}
