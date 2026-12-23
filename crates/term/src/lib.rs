//! Terminal emulation: the screen a program run in a pseudo-terminal
//! draws on, and the bytes keys send to it. No I/O happens here.

mod cell;
mod grid;
mod keys;
mod screen;

pub use cell::{char_width, palette, palette_on_light, Cell, Color, Style};
pub use keys::{encode_key, encode_paste};
pub use screen::{Modes, Screen};
