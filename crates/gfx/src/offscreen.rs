use crate::error::GfxError;
use crate::fonts::{FontMeasurer, Fonts, SharedFonts};
use crate::gpu::Gpu;
use crate::readback::encode_png;
use crate::renderer::{FrameContent, FrameInfo, SceneRenderer};
use crate::window::Frame;
use aide_ui::{Point, TextMeasurer};
use std::rc::Rc;

/// Renders frames without a window, for headless mode and screenshots.
pub struct Offscreen {
    /// The device and renderer, opened for the first frame: measuring
    /// text needs the fonts only, and a graphics device costs about a
    /// hundred megabytes.
    drawing: Option<(Gpu, SceneRenderer)>,
    fonts: SharedFonts,
}

impl Offscreen {
    pub fn new() -> Result<Self, GfxError> {
        Ok(Self { drawing: None, fonts: Fonts::load() })
    }

    fn drawing(&mut self) -> Result<&mut (Gpu, SceneRenderer), GfxError> {
        if self.drawing.is_none() {
            let gpu = Gpu::headless()?;
            let renderer = SceneRenderer::new(&gpu, self.fonts.clone());
            self.drawing = Some((gpu, renderer));
        }

        self.drawing.as_mut().ok_or_else(|| GfxError::Device("no graphics device".to_string()))
    }

    /// A measurer sharing the fonts this renderer draws with.
    pub fn measurer(&self) -> Rc<dyn TextMeasurer> {
        Rc::new(FontMeasurer(self.fonts.clone()))
    }

    /// Draws `frame` at `size` logical pixels (scale 1) and encodes a PNG.
    pub fn capture_png(&mut self, frame: &Frame<'_>, size: Point) -> Result<Vec<u8>, GfxError> {
        let info = FrameInfo { width: size.x.max(1.0) as u32, height: size.y.max(1.0) as u32, scale: 1.0 };
        let content = FrameContent { rects: frame.rects, texts: frame.texts, pictures: frame.pictures, clear: frame.clear };
        let (gpu, renderer) = self.drawing()?;
        let rgba = renderer.render_to_rgba(gpu, &content, info)?;
        encode_png(&rgba, info.width, info.height)
    }
}
