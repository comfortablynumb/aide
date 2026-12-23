use aide_ui::{DrawPicture, Layer, Picture};
use bytemuck::{Pod, Zeroable};
use std::collections::HashMap;

const SHADER: &str = r#"
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var how: sampler;

struct Instance {
    @location(0) corners: vec4<f32>,
    @location(1) part: vec4<f32>,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32, instance: Instance) -> VsOut {
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    var out: VsOut;
    out.position = vec4<f32>(mix(instance.corners.xy, instance.corners.zw, corner), 0.0, 1.0);
    out.at = mix(instance.part.xy, instance.part.zw, corner);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(picture, how, in.at);
}
"#;

/// A picture that was not drawn for this many frames leaves the graphics
/// card. The dialog window is a frame of its own, so one is too few.
const KEPT_FRAMES: u8 = 4;

/// The corners on screen (left, top, right, bottom; from -1 to 1) and the
/// part of the picture shown there (from 0 to 1).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct Placed {
    corners: [f32; 4],
    part: [f32; 4],
}

struct Uploaded {
    /// With smooth and with square pixels.
    bindings: [wgpu::BindGroup; 2],
    unused: u8,
}

/// What is made for the first picture; most windows never show one.
struct Drawing {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    samplers: [wgpu::Sampler; 2],
    instances: wgpu::Buffer,
}

/// Draws pictures, one at a time.
#[derive(Default)]
pub(crate) struct PicturePipeline {
    drawing: Option<Drawing>,
    uploaded: HashMap<u64, Uploaded>,
    /// What this frame draws, in order.
    plan: Vec<(Layer, u64, bool)>,
}

/// At most this many pictures are drawn in a frame.
const MAX_PICTURES: usize = 16;

fn place(draw: &DrawPicture, info: &crate::FrameInfo) -> Option<Placed> {
    let (rect, shown) = (draw.rect, draw.rect.intersect(&draw.clip));

    if shown.is_empty() || rect.is_empty() {
        return None;
    }

    let round = |value: f32| (value * info.scale).round();
    let x = |value: f32| round(value) / info.width as f32 * 2.0 - 1.0;
    let y = |value: f32| 1.0 - round(value) / info.height as f32 * 2.0;
    let part = [(shown.x - rect.x) / rect.w, (shown.y - rect.y) / rect.h, (shown.right() - rect.x) / rect.w, (shown.bottom() - rect.y) / rect.h];
    Some(Placed { corners: [x(shown.x), y(shown.y), x(shown.right()), y(shown.bottom())], part })
}

impl PicturePipeline {
    /// Uploads what is new and lets go of what is no longer shown.
    pub fn prepare(&mut self, gpu: &crate::Gpu, draws: &[DrawPicture], info: &crate::FrameInfo) {
        self.plan.clear();
        self.uploaded.retain(|_, uploaded| {
            uploaded.unused += 1;
            uploaded.unused <= KEPT_FRAMES
        });

        if draws.is_empty() {
            return;
        }

        let drawing = self.drawing.get_or_insert_with(|| Drawing::new(&gpu.device));
        let mut placed = Vec::new();

        for (draw, place) in draws.iter().filter_map(|draw| Some((draw, place(draw, info)?))).take(MAX_PICTURES) {
            let uploaded = self.uploaded.entry(draw.picture.id).or_insert_with(|| drawing.upload(gpu, &draw.picture));
            uploaded.unused = 0;
            placed.push(place);
            self.plan.push((draw.layer, draw.picture.id, draw.crisp));
        }

        gpu.queue.write_buffer(&drawing.instances, 0, bytemuck::cast_slice(&placed));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, layer: Layer) {
        let Some(drawing) = &self.drawing else {
            return;
        };

        for (index, (_, id, crisp)) in self.plan.iter().enumerate().filter(|(_, planned)| planned.0 == layer) {
            let Some(uploaded) = self.uploaded.get(id) else {
                continue;
            };
            pass.set_pipeline(&drawing.pipeline);
            pass.set_bind_group(0, &uploaded.bindings[usize::from(*crisp)], &[]);
            pass.set_vertex_buffer(0, drawing.instances.slice(..));
            pass.draw(0..4, index as u32..index as u32 + 1);
        }
    }
}

impl Drawing {
    fn new(device: &wgpu::Device) -> Self {
        let layout = bind_group_layout(device);
        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("aide picture"),
                mag_filter: filter,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        };
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aide pictures"),
            size: (MAX_PICTURES * std::mem::size_of::<Placed>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(device, &layout);
        Self { pipeline, layout, samplers: [sampler(wgpu::FilterMode::Linear), sampler(wgpu::FilterMode::Nearest)], instances }
    }

    fn upload(&self, gpu: &crate::Gpu, picture: &Picture) -> Uploaded {
        let size = wgpu::Extent3d { width: picture.width, height: picture.height, depth_or_array_layers: 1 };
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aide picture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let rows = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(picture.width * 4), rows_per_image: None };
        gpu.queue.write_texture(texture.as_image_copy(), &picture.rgba, rows, size);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = |sampler: &wgpu::Sampler| {
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aide picture"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
                ],
            })
        };
        Uploaded { bindings: self.samplers.each_ref().map(bind), unused: 0 }
    }
}

fn bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aide picture"),
        entries: &[entry(0, texture), entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering))],
    })
}

fn create_pipeline(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("aide pictures"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
    let instance =
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Placed>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes };
    let triangles = wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() };
    crate::quads::pipeline_of(device, ("aide pictures", &shader), crate::quads::Shape { layout, instance, primitive: triangles, format: crate::TARGET_FORMAT })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aide_ui::Rect;
    use std::sync::Arc;

    #[test]
    fn only_the_part_inside_the_clip_is_drawn() {
        let picture = Arc::new(Picture::new(1, 1, vec![0; 4]).unwrap());
        let info = crate::FrameInfo { width: 200, height: 100, scale: 2.0 };
        let draw =
            |clip| place(&DrawPicture { layer: Layer::Base, rect: Rect::new(0.0, 0.0, 100.0, 50.0), clip, picture: picture.clone(), crisp: false }, &info);
        let half = draw(Rect::new(50.0, 0.0, 100.0, 50.0)).unwrap();
        assert_eq!(half, Placed { corners: [0.0, 1.0, 1.0, -1.0], part: [0.5, 0.0, 1.0, 1.0] });
        assert_eq!(draw(Rect::new(120.0, 0.0, 10.0, 10.0)), None);
    }
}
