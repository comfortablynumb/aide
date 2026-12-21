//! Child processes behind a trait, so build tools, language servers and
//! debug adapters can be scripted in tests.

mod json_stream;
mod lines;
mod mock;
mod pty;
#[cfg(unix)]
mod pty_unix;
#[cfg(windows)]
mod pty_win;
mod real;
mod socket;
mod spec;

pub use json_stream::{read_frame, read_line, write_frame, write_line, Framing, JsonStream, StreamEvent, StreamSink};
pub use lines::{read_lines, spawn_line_reader};
pub use mock::{MockChild, MockProcessHost, MockPty, MockRun};
pub use pty::{Pty, PtySize, SharedPty};
pub use real::RealProcessHost;
pub use socket::{with_address, ADDRESS_PLACEHOLDER};
pub use spec::{Captured, Child, CommandSpec, ProcessError, ProcessHost, SharedChild};
