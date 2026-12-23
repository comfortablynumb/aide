use crate::error::GfxError;
use crate::fonts::SharedFonts;
use crate::gpu::Gpu;
use crate::pictures::PicturePipeline;
use crate::quads::{linear, QuadPipeline};
use crate::readback::read_texture;
use crate::text::TextLayer;
use aide_ui::{Color, DrawPicture, DrawRect, DrawText, Layer};

/// The single colour format used for the window surface and screenshots.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;

/// Size of the render target in physical pixels and the UI scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameInfo {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// Draws display lists: rectangles and text, layer by layer.
pub struct SceneRenderer {
    quads: QuadPipeline,
    pictures: PicturePipeline,
    text: TextLayer,
    /// How long the stages of the last frame took.
    pub stages: RenderStages,
}

/// Microseconds of the stages of drawing a frame: filling the buffers
/// of the rectangles, shaping text and uploading glyphs, encoding and
/// submitting the draw calls, and dropping what the caches no longer need.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderStages {
    pub quads_us: u64,
    pub text_us: u64,
    pub submit_us: u64,
    pub trim_us: u64,
}

/// What to draw in one frame.
pub struct FrameContent<'a> {
    pub rects: &'a [DrawRect],
    pub texts: &'a [DrawText],
    pub pictures: &'a [DrawPicture],
    pub clear: Color,
}

impl SceneRenderer {
    pub fn new(gpu: &Gpu, fonts: SharedFonts) -> Self {
        let (quads, text) = (QuadPipeline::new(&gpu.device, TARGET_FORMAT), TextLayer::new(gpu, TARGET_FORMAT, fonts));
        Self { quads, pictures: PicturePipeline::default(), text, stages: RenderStages::default() }
    }

    /// Renders `content` into `view`.
    pub fn render(&mut self, gpu: &Gpu, view: &wgpu::TextureView, content: &FrameContent<'_>, info: FrameInfo) -> Result<(), GfxError> {
        let mut lap = std::time::Instant::now();
        let mut micros = || {
            let passed = lap.elapsed().as_micros() as u64;
            lap = std::time::Instant::now();
            passed
        };
        self.quads.prepare(gpu, content.rects, &info);
        self.pictures.prepare(gpu, content.pictures, &info);
        let quads_us = micros();
        self.text.prepare(gpu, content.texts, &info)?;
        let text_us = micros();
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("aide frame") });
        self.draw_layers(&mut encoder, view, content.clear)?;
        gpu.queue.submit(Some(encoder.finish()));
        let submit_us = micros();
        self.text.trim();
        self.stages = RenderStages { quads_us, text_us, submit_us, trim_us: micros() };
        Ok(())
    }

    /// Renders `content` off screen and returns tightly packed RGBA pixels.
    pub fn render_to_rgba(&mut self, gpu: &Gpu, content: &FrameContent<'_>, info: FrameInfo) -> Result<Vec<u8>, GfxError> {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aide screenshot"),
            size: wgpu::Extent3d { width: info.width, height: info.height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TARGET_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.render(gpu, &view, content, info)?;
        read_texture(gpu, &texture, info)
    }

    fn draw_layers(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, clear: Color) -> Result<(), GfxError> {
        let [r, g, b, a] = linear(clear).map(f64::from);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aide frame"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        for layer in Layer::ALL {
            self.quads.draw(&mut pass, layer);
            self.pictures.draw(&mut pass, layer);
            self.text.draw(&mut pass, layer)?;
        }

        Ok(())
    }
}
