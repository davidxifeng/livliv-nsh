//! The GPU side of a VRM: shared shader module, pipeline cache, sampler cache,
//! mipmap generator, and fallback bindings shared per `wgpu::Device` across views.
//! A loaded VRM is uploaded and drawn by `vrm_draw`.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use nsh_gpu::wgpu;

use crate::{
    vrm_dfg,
    vrm_material::{Filter, Filtering, Kind, Wrap},
    vrm_wgsl,
};

/// How many samples a frame is antialiased with.
pub const SAMPLES: u32 = 4;

/// The depth format a frame is drawn with.
pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Standard alpha blending (`NormalBlending`).
pub const NORMAL: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::SrcAlpha,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
};

/// Face culling mode for a render pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cull {
    None,
    Front,
    Back,
}

impl Cull {
    /// Swaps front/back culling for negatively-scaled (mirrored) nodes.
    pub fn flipped(self) -> Self {
        match self {
            Self::None => Self::None,
            Self::Front => Self::Back,
            Self::Back => Self::Front,
        }
    }

    fn to_wgpu(self) -> Option<wgpu::Face> {
        match self {
            Self::None => None,
            Self::Front => Some(wgpu::Face::Front),
            Self::Back => Some(wgpu::Face::Back),
        }
    }
}

/// Pipeline specialization key for a VRM surface pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    pub kind: Kind,
    pub cull: Cull,
    pub blend: bool,
    pub depth_write: bool,
}

/// The passes that generate texture mipmaps on the GPU.
struct Mips {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    module: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

/// Monotonic identity for each `VrmGpu` instance, used to key shared `UploadedAsset` caches safely.
static NEXT_GPU_ID: AtomicU64 = AtomicU64::new(1);

/// Shared VRM GPU pipelines, samplers, mipmap generator, and fallback resources
/// (shared across all views of a `Body`).
pub struct VrmGpu {
    id: u64,
    module: wgpu::ShaderModule,
    frame_layout: wgpu::BindGroupLayout,
    pub draw_layout: wgpu::BindGroupLayout,
    pub material_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    pipelines: Mutex<HashMap<(wgpu::TextureFormat, Style), wgpu::RenderPipeline>>,
    mips: Mutex<Mips>,
    samplers: Mutex<HashMap<Filtering, wgpu::Sampler>>,
    /// 1×1 white fallback texture view, and zero storage buffer for unskinned/unmorphed surfaces.
    pub dummy: wgpu::TextureView,
    pub zero: wgpu::Buffer,
    /// Precomputed GGX DFG lookup table view and sampler.
    pub dfg: (wgpu::TextureView, wgpu::Sampler),
}

/// A uniform buffer binding.
fn uniform(slot: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: slot,
        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

/// A sampled texture binding.
fn sampled(slot: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: slot,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// A filtering sampler binding.
fn filtering(slot: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding: slot, visibility, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None }
}

/// A read-only vertex storage buffer binding.
fn read_only(slot: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: slot,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

/// Creates a GPU buffer of `size` bytes.
pub fn buffer(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
}

impl Mips {
    fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("livliv vrm mipmap"),
            entries: &[filtering(0, wgpu::ShaderStages::FRAGMENT), sampled(1, wgpu::ShaderStages::FRAGMENT)],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("livliv vrm mipmaps"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("livliv vrm mipmap"),
            source: wgpu::ShaderSource::Wgsl(vrm_wgsl::MIPMAP.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("livliv vrm mipmap"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        Mips { layout, sampler, module, pipeline_layout, pipelines: HashMap::new() }
    }

    fn pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some(pipeline) = self.pipelines.get(&format) {
            return pipeline.clone();
        }
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("livliv vrm mipmap"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(format, pipeline.clone());
        pipeline
    }

    /// Uploads `pixels` into a 2D texture and generates its mip chain on the GPU when `levels > 1`.
    fn texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pixels: (&[u8], u32),
        size: (u32, u32),
        format: wgpu::TextureFormat,
        levels: u32,
    ) -> wgpu::TextureView {
        let (width, height) = size;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("livliv vrm texture"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            pixels.0,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pixels.1), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        if levels > 1 {
            let pipeline = self.pipeline(device, format);
            let level_of = |level: u32| texture.create_view(&wgpu::TextureViewDescriptor { base_mip_level: level, mip_level_count: Some(1), ..Default::default() });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("livliv vrm mipmaps") });
            for level in 1..levels {
                let under = level_of(level - 1);
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("livliv vrm mipmap"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&under) },
                    ],
                });
                let over = level_of(level);
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("livliv vrm mipmap"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &over,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.set_viewport(0.0, 0.0, (width >> level).max(1) as f32, (height >> level).max(1) as f32, 0.0, 1.0);
                pass.draw(0..3, 0..1);
            }
            queue.submit(Some(encoder.finish()));
        }
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }
}

impl VrmGpu {
    /// Unique identifier for this `VrmGpu` instance.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Builds VRM GPU resources for `device`.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let both = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let layout_of = |label: &'static str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let frame_layout = layout_of("livliv vrm frame", &[uniform(0)]);
        let draw_layout = layout_of("livliv vrm draw", &[uniform(0), read_only(1), read_only(2), read_only(3)]);
        let material_layout = layout_of(
            "livliv vrm material",
            &[
                uniform(0),
                filtering(1, both),
                sampled(2, both),
                filtering(3, both),
                sampled(4, both),
                filtering(5, both),
                sampled(6, both),
                filtering(7, both),
                sampled(8, both),
                filtering(9, both),
                sampled(10, both),
                filtering(11, both),
                sampled(12, both),
                filtering(13, both),
                sampled(14, both),
                filtering(15, both),
                sampled(16, both),
                filtering(17, wgpu::ShaderStages::FRAGMENT),
                sampled(18, wgpu::ShaderStages::FRAGMENT),
            ],
        );
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("livliv vrm"),
            bind_group_layouts: &[Some(&frame_layout), Some(&draw_layout), Some(&material_layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("livliv vrm"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{}{}{}{}{}{}{}{}",
                    vrm_wgsl::FRAME,
                    vrm_wgsl::DRAW,
                    vrm_wgsl::MATERIAL,
                    vrm_wgsl::VERTEX,
                    vrm_wgsl::COMMON,
                    vrm_wgsl::MTOON,
                    vrm_wgsl::STANDARD,
                    vrm_wgsl::UNLIT
                )
                .into(),
            ),
        });
        let mut mips = Mips::new(device);
        let dummy = mips.texture(device, queue, (&[255; 4], 4), (1, 1), wgpu::TextureFormat::Rgba8Unorm, 1);
        let table: Vec<u8> = vrm_dfg::DATA.iter().flat_map(|h| h.to_ne_bytes()).collect();
        let dfg = mips.texture(device, queue, (&table, 64), (16, 16), wgpu::TextureFormat::Rg16Float, 1);
        let dfg_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("livliv vrm table"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            id: NEXT_GPU_ID.fetch_add(1, Ordering::Relaxed),
            module,
            frame_layout,
            draw_layout,
            material_layout,
            layout,
            pipelines: Mutex::new(HashMap::new()),
            mips: Mutex::new(mips),
            samplers: Mutex::new(HashMap::new()),
            dummy,
            zero: buffer(device, "livliv vrm no skin", 64, wgpu::BufferUsages::STORAGE),
            dfg: (dfg, dfg_sampler),
        }
    }

    /// Creates a per-view 128-byte frame uniform buffer and its group 0 bind group.
    pub fn make_frame_binding(&self, device: &wgpu::Device) -> (wgpu::Buffer, wgpu::BindGroup) {
        let frame = buffer(device, "livliv vrm frame", 128, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("livliv vrm frame"),
            layout: &self.frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &frame, offset: 0, size: None }),
            }],
        });
        (frame, group)
    }

    /// Cached sampler for `filtering`.
    pub fn sampler(&self, device: &wgpu::Device, filtering: Filtering) -> wgpu::Sampler {
        let mut samplers = self.samplers.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sampler) = samplers.get(&filtering) {
            return sampler.clone();
        }
        let mode = |filter: Filter| if filter == Filter::Nearest { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear };
        let wrap = |wrap: Wrap| match wrap {
            Wrap::Repeat => wgpu::AddressMode::Repeat,
            Wrap::Clamp => wgpu::AddressMode::ClampToEdge,
            Wrap::Mirror => wgpu::AddressMode::MirrorRepeat,
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("livliv vrm sampler"),
            address_mode_u: wrap(filtering.wrap_s),
            address_mode_v: wrap(filtering.wrap_t),
            mag_filter: mode(filtering.mag),
            min_filter: mode(filtering.min),
            mipmap_filter: if filtering.mip == Some(Filter::Nearest) {
                wgpu::MipmapFilterMode::Nearest
            } else {
                wgpu::MipmapFilterMode::Linear
            },
            lod_max_clamp: if filtering.mip.is_some() { f32::MAX } else { 0.0 },
            ..Default::default()
        });
        samplers.insert(filtering, sampler.clone());
        sampler
    }

    /// Uploads a decoded RGBA image into a 2D texture (generating mipmaps when `filtering.mip` is `Some`).
    pub fn put(&self, device: &wgpu::Device, queue: &wgpu::Queue, picture: (&[u8], u32, u32), srgb: bool, filtering: Filtering) -> wgpu::TextureView {
        let (pixels, width, height) = picture;
        let levels = filtering.mip.map_or(1, |_| 32 - width.max(height).leading_zeros());
        let format = if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
        self.mips.lock().unwrap_or_else(|e| e.into_inner()).texture(device, queue, (pixels, width * 4), (width, height), format, levels)
    }

    /// Cached render pipeline for `(format, style)`.
    pub fn pipeline(&self, device: &wgpu::Device, format: wgpu::TextureFormat, style: Style) -> wgpu::RenderPipeline {
        let mut pipelines = self.pipelines.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pipeline) = pipelines.get(&(format, style)) {
            return pipeline.clone();
        }
        const ATTRIBUTES: [wgpu::VertexAttribute; 6] = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 24, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 32, shader_location: 3 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Uint32x4, offset: 40, shader_location: 4 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 56, shader_location: 5 },
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("livliv vrm surface"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout { array_stride: 72, step_mode: wgpu::VertexStepMode::Vertex, attributes: &ATTRIBUTES }],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: style.cull.to_wgpu(),
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(style.depth_write),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState { count: SAMPLES, mask: u64::MAX, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some(style.kind.entry_point()),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: style.blend.then_some(NORMAL),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        pipelines.insert((format, style), pipeline.clone());
        pipeline
    }
}
