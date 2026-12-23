use crate::error::GfxError;
use crate::fonts::SharedFonts;
use crate::gpu::Gpu;
use crate::renderer::FrameInfo;
use aide_ui::{DrawText, Layer};
use glyphon::{Attrs, Buffer, Cache, Color, Metrics, Resolution, Shaping, SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// Shaped lines kept for this many frames after their last use.
const CACHE_FRAMES: u64 = 120;

struct CachedLine {
    buffer: Buffer,
    last_used: u64,
}

/// Text drawing with a glyph atlas and a shaped-line cache keyed by content
/// hash, so scrolling and repaints reuse shaping work.
pub(crate) struct TextLayer {
    fonts: SharedFonts,
    swash: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    renderers: Vec<TextRenderer>,
    lines: HashMap<u64, CachedLine>,
    frame: u64,
}

impl TextLayer {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, fonts: SharedFonts) -> Self {
        let cache = Cache::new(&gpu.device);
        let viewport = Viewport::new(&gpu.device, &cache);
        let mut atlas = TextAtlas::new(&gpu.device, &gpu.queue, &cache, format);
        let renderers = Layer::ALL.iter().map(|_| TextRenderer::new(&mut atlas, &gpu.device, wgpu::MultisampleState::default(), None)).collect();

        Self { fonts, swash: SwashCache::new(), viewport, atlas, renderers, lines: HashMap::new(), frame: 0 }
    }

    /// Shapes what is new and uploads glyphs for every layer.
    pub fn prepare(&mut self, gpu: &Gpu, texts: &[DrawText], info: &FrameInfo) -> Result<(), GfxError> {
        self.frame += 1;
        self.viewport.update(&gpu.queue, Resolution { width: info.width, height: info.height });
        let generation = self.fonts.borrow().generation;
        let keys: Vec<u64> = texts.iter().map(|text| self.ensure_line(text, generation)).collect();
        let mut fonts = self.fonts.borrow_mut();

        for (index, layer) in Layer::ALL.into_iter().enumerate() {
            let areas = texts.iter().zip(&keys).filter(|(text, _)| text.layer == layer).map(|(text, key)| text_area(&self.lines[key].buffer, text, info.scale));
            self.renderers[index]
                .prepare(&gpu.device, &gpu.queue, &mut fonts.system, &mut self.atlas, &self.viewport, areas, &mut self.swash)
                .map_err(|error| GfxError::Text(error.to_string()))?;
        }

        Ok(())
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, layer: Layer) -> Result<(), GfxError> {
        self.renderers[layer as usize].render(&self.atlas, &self.viewport, pass).map_err(|error| GfxError::Text(error.to_string()))
    }

    /// Drops shaped lines and atlas glyphs that were not used recently.
    pub fn trim(&mut self) {
        let frame = self.frame;
        self.lines.retain(|_, line| frame - line.last_used < CACHE_FRAMES);
        self.atlas.trim();
    }

    fn ensure_line(&mut self, text: &DrawText, generation: u64) -> u64 {
        let key = line_key(text, generation);
        let frame = self.frame;

        if let Some(line) = self.lines.get_mut(&key) {
            line.last_used = frame;
            return key;
        }

        let buffer = self.shape(text);
        self.lines.insert(key, CachedLine { buffer, last_used: frame });
        key
    }

    fn shape(&mut self, text: &DrawText) -> Buffer {
        let mut fonts = self.fonts.borrow_mut();
        let family = fonts.family(text.font);
        let base = crate::fonts::styled(text.font, Attrs::new().family(family.as_family()));
        let mut buffer = Buffer::new(&mut fonts.system, Metrics::new(text.size, (text.size * 1.3).round()));
        buffer.set_size(None, None);
        let spans = text.spans.iter().map(|span| (span.text.as_str(), base.clone().color(to_color(span.color))));
        buffer.set_rich_text(spans, &base, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut fonts.system, false);
        buffer
    }
}

fn text_area<'a>(buffer: &'a Buffer, text: &DrawText, scale: f32) -> TextArea<'a> {
    let clip = text.clip;

    TextArea {
        buffer,
        left: (text.origin.x * scale).round(),
        top: (text.origin.y * scale).round(),
        scale,
        bounds: TextBounds {
            left: (clip.x * scale) as i32,
            top: (clip.y * scale) as i32,
            right: (clip.right() * scale) as i32,
            bottom: (clip.bottom() * scale) as i32,
        },
        default_color: Color::rgb(200, 200, 200),
        custom_glyphs: &[],
    }
}

fn to_color(color: aide_ui::Color) -> Color {
    Color::rgba(color.r, color.g, color.b, color.a)
}

fn line_key(text: &DrawText, generation: u64) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    generation.hash(&mut hasher);
    text.font.hash(&mut hasher);
    text.size.to_bits().hash(&mut hasher);
    text.spans.hash(&mut hasher);
    hasher.finish()
}
