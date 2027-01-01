//! Terminal emulation: the screen a program run in a pseudo-terminal
//! draws on, and the bytes keys send to it. No I/O happens here.

mod call;
mod cell;
mod grid;
mod keys;
mod lines;
mod screen;

pub use cell::{char_width, palette, palette_on_light, Cell, Color, Style};
pub use keys::{encode_key, encode_paste};
pub use lines::{goes_on, Line, Shown};
pub use screen::{Modes, Screen};
