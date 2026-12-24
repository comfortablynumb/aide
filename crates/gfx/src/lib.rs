//! GPU backend: draws `aide-ui` display lists with wgpu and glyphon, renders
//! screenshots off screen, and runs the winit window loop.

mod canvas;
mod decode;
mod dialog;
mod error;
mod fonts;
mod gpu;
mod icon;
mod keys;
mod offscreen;
mod pacer;
mod pictures;
mod quads;
mod readback;
mod renderer;
mod splash;
#[cfg(target_os = "macos")]
mod splash_mac;
mod splash_window;
mod starter;
mod text;
mod window;

pub use decode::{decode_image, narrowed, DecodedImage};
pub use dialog::DialogSpec;
pub use error::GfxError;
pub use fonts::{installed_code_fonts, FontMeasurer, Fonts, SharedFonts};
pub use gpu::Gpu;
pub use offscreen::Offscreen;
pub use readback::encode_png;
pub use renderer::{FrameContent, FrameInfo, RenderStages, SceneRenderer, TARGET_FORMAT};
pub use splash::SplashText;
pub use starter::{run_window, Say};
pub use window::{Frame, FrameTimes, Pointer, Waker, WindowApp, WindowConfig};
