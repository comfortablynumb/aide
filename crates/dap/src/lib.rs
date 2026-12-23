//! Debug Adapter Protocol client: a transport-independent state machine.
//! The owner feeds it the adapter's messages and sends what it emits.

mod session;
mod types;

pub use session::{DapEvent, DapOutbox, DebugSession, Phase};
pub use types::{ExceptionStops, Frame, LaunchSpec, Scope, SourceBreakpoint, StepKind, Thread, Variable, VerifiedBreakpoint};
