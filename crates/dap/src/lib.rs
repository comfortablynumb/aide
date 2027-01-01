//! Debug Adapter Protocol client: a transport-independent state machine.
//! The owner feeds it the adapter's messages and sends what it emits.

mod low;
mod session;
mod types;

pub use low::{parse_address, Abilities, DataBreakpoint, Instruction, Memory};
pub use session::{DapEvent, DapOutbox, DebugSession, Phase};
pub use types::{ExceptionStops, Frame, LaunchSpec, Scope, SourceBreakpoint, StepKind, TerminalRequest, Thread, Variable, VerifiedBreakpoint};
