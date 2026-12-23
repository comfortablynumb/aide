//! Renderer-independent UI toolkit: geometry, theme, display list, input
//! model, keymaps and the docking layout.

mod color;
mod dock;
mod geometry;
mod input;
mod keymap;
mod measure;
mod picture;
mod scene;
mod theme;

pub use color::Color;
pub use dock::{DockArea, DockLayout, DockRects, DockSide, STRIPE_WIDTH};
pub use geometry::{Point, Rect};
pub use input::{InputEvent, Key, KeyPress, Modifiers, MouseButton};
pub use keymap::{mac_keys, Keymap, KeymapError, Resolution, Stroke};
pub use measure::{FixedMeasurer, FontFile, TextMeasurer};
pub use picture::{DrawPicture, Picture};
pub use scene::{DrawRect, DrawText, DrawTextSpec, Font, Hit, Layer, Scene, SemanticNode, TextSpan};
pub use theme::Theme;
