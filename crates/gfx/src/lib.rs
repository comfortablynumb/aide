//! GPU backend: draws `aide-ui` display lists with wgpu and glyphon, renders
//! screenshots off screen, and runs the winit window loop.

mod dialog;
mod error;
mod fonts;
mod gpu;
mod icon;
mod keys;
mod offscreen;
mod pacer;
mod quads;
mod readback;
mod renderer;
mod text;
mod window;

pub use dialog::DialogSpec;
pub use error::GfxError;
pub use fonts::{FontMeasurer, Fonts, SharedFonts};
pub use gpu::Gpu;
pub use offscreen::Offscreen;
pub use readback::encode_png;
pub use renderer::{FrameContent, FrameInfo, RenderStages, SceneRenderer, TARGET_FORMAT};
pub use window::{run_window, Frame, FrameTimes, Pointer, Waker, WindowApp, WindowConfig};
