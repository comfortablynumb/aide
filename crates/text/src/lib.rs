//! Text core of AIDE: rope buffer, edits, multi-cursor selections and undo.
//!
//! All offsets are **char offsets** into the buffer unless a name says
//! otherwise (`byte`, `utf16`).

mod buffer;
mod change;
mod chars;
mod clock;
mod edit;
mod error;
mod history;
mod line_ending;
pub mod movement;
mod point;
mod rope_ext;
mod selection;

pub use buffer::{Buffer, BufferSnapshot, EditSelections, Reverted};
pub use change::{BytePoint, Change};
pub use chars::{char_class, is_word_char, CharClass};
pub use clock::{Clock, SystemClock};
pub use edit::{Bias, Edit, Transaction};
pub use error::TextError;
pub use history::{History, HistoryEntry, HistoryState, StepId, GROUP_INTERVAL_MS};
pub use line_ending::LineEnding;
pub use point::Point;
pub use rope_ext::RopeExt;
pub use ropey::{Rope, RopeSlice};
pub use selection::{Selection, SelectionSet};
