use aide_ui::{Color, DrawRect, Layer};
use bytemuck::{Pod, Zeroable};
use std::ops::Range;

const SHADER: &str = r#"
struct Screen { size: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> screen: Screen;

struct Instance {
    @location(0) rect: vec4<f32>,
    @location(1) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32, instance: Instance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let pixel = instance.rect.xy + corners[index] * instance.rect.zw;
    let ndc = vec2<f32>(pixel.x / screen.size.x * 2.0 - 1.0, 1.0 - pixel.y / screen.size.y * 2.0);
    var out: VsOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.color = instance.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct QuadInstance {
    rect: [f32; 4],
    color: [f32; 4],
}

/// Instanced solid rectangles, drawn per layer.
pub(crate) struct QuadPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    screen: wgpu::Buffer,
    instances: wgpu::Buffer,
    capacity: usize,
    ranges: [Range<u32>; Layer::ALL.len()],
}

impl QuadPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let screen = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aide screen"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = bind_group_layout(device);
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aide screen"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: screen.as_entire_binding() }],
        });
        let pipeline = create_pipeline(device, format, &layout);
        let capacity = 1024;
        let instances = create_instance_buffer(device, capacity);

        Self { pipeline, bind_group, screen, instances, capacity, ranges: std::array::from_fn(|_| 0..0) }
    }

    /// Uploads the rectangles, grouped by layer, scaled to physical pixels.
    pub fn prepare(&mut self, gpu: &crate::Gpu, rects: &[DrawRect], info: &crate::FrameInfo) {
        let mut data = Vec::with_capacity(rects.len());

        for (index, layer) in Layer::ALL.into_iter().enumerate() {
            let start = data.len() as u32;
            data.extend(rects.iter().filter(|rect| rect.layer == layer).map(|rect| instance(rect, info.scale)));
            self.ranges[index] = start..data.len() as u32;
        }

        if data.len() > self.capacity {
            self.capacity = data.len().next_power_of_two();
            self.instances = create_instance_buffer(&gpu.device, self.capacity);
        }

        let size = [info.width as f32, info.height as f32, 0.0, 0.0];
        gpu.queue.write_buffer(&self.screen, 0, bytemuck::cast_slice(&size));
        gpu.queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&data));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, layer: Layer) {
        let range = self.ranges[layer as usize].clone();

        if range.is_empty() {
            return;
        }

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, range);
    }
}

fn instance(rect: &DrawRect, scale: f32) -> QuadInstance {
    let r = rect.rect;
    QuadInstance {
        rect: [(r.x * scale).round(), (r.y * scale).round(), (r.w * scale).round().max(1.0), (r.h * scale).round().max(1.0)],
        color: linear(rect.color),
    }
}

/// Converts an sRGB colour to linear floats for an sRGB render target.
pub(crate) fn linear(color: Color) -> [f32; 4] {
    let channel = |value: u8| {
        let c = value as f32 / 255.0;

        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    [channel(color.r), channel(color.g), channel(color.b), color.a as f32 / 255.0]
}

fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aide quads"),
        size: (capacity * std::mem::size_of::<QuadInstance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aide screen"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        }],
    })
}

fn create_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat, layout: &wgpu::BindGroupLayout) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("aide quads"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    let attributes = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4];
    let instance = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<QuadInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &attributes,
    };
    pipeline_of(device, ("aide quads", &shader), Shape { layout, instance, primitive: wgpu::PrimitiveState::default(), format })
}

/// What a pipeline draws and where to.
pub(crate) struct Shape<'a> {
    pub layout: &'a wgpu::BindGroupLayout,
    pub instance: wgpu::VertexBufferLayout<'a>,
    pub primitive: wgpu::PrimitiveState,
    pub format: wgpu::TextureFormat,
}

/// A pipeline that lays instances over what is there.
pub(crate) fn pipeline_of(device: &wgpu::Device, (name, shader): (&str, &wgpu::ShaderModule), shape: Shape<'_>) -> wgpu::RenderPipeline {
    let layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(name), bind_group_layouts: &[Some(shape.layout)], ..Default::default() });
    let blend = Some(wgpu::BlendState::ALPHA_BLENDING);

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(&layout),
        vertex: wgpu::VertexState { module: shader, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[Some(shape.instance)] },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: shape.format, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: shape.primitive,
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}
