//! The GPU view's renderer, what `gpuView("livliv-nsh-native/puppet")` draws
//! with: a LivLiv model's layers, each its image at its place on the drawing,
//! the drawing fitted into the view. NSH runs it on the surface's render thread,
//! where it reads the player's state (`state::PlayerState`).

use std::{
    num::NonZeroU64,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use nsh_core::JsonValue;
use nsh_gpu::wgpu::util::DeviceExt;
use nsh_gpu::{GpuFrame, GpuRenderer, wgpu};

use crate::{
    load::Model,
    model::RestImage,
    pixels::Pixels,
    state::{self, PlayerState},
    weights::{Built, LayerDraw},
};

/// The id of the next renderer (each view's log is kept under its renderer's).
static VIEW_IDS: AtomicU64 = AtomicU64::new(1);

/// Size in bytes of the WGSL `Draw` uniform struct (8 × f32).
const DRAW_UNIFORM_BYTES: usize = 32;

const WGSL: &str = r#"
struct View { sx: f32, sy: f32, ox: f32, oy: f32 };
struct Draw {
    alpha: f32,
    mask_on: f32,
    off: vec2f,
    size: vec2f,
    pad: f32,
};
struct Out {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
};

@group(0) @binding(0)
var tex: texture_2d<f32>;
@group(0) @binding(1)
var samp: sampler;
@group(1) @binding(0)
var<uniform> view: View;
@group(2) @binding(0)
var<uniform> draw: Draw;
@group(3) @binding(0)
var mask_tex: texture_2d<f32>;
@group(3) @binding(1)
var mask_samp: sampler;

@vertex
fn vs(@location(0) pos: vec2f, @location(1) uv: vec2f) -> Out {
    let p = pos * vec2f(view.sx, view.sy) + vec2f(view.ox, view.oy);
    var out: Out;
    out.pos = vec4f(p.x, -p.y, 0.0, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fs(in: Out) -> @location(0) vec4f {
    // Textures hold premultiplied alpha, blended with PREMULTIPLIED_ALPHA_BLENDING.
    var c = textureSample(tex, samp, in.uv);
    // An iris kept inside its eye's whites: the whites' own alpha.
    if (draw.mask_on > 0.5) {
        let m = textureSample(mask_tex, mask_samp, (in.pos.xy - draw.off) / draw.size);
        c = c * m.a;
    }
    return c * draw.alpha;
}

@fragment
fn fs_mask(in: Out) -> @location(0) vec4f {
    return vec4f(0.0, 0.0, 0.0, textureSample(tex, samp, in.uv).a);
}
"#;

/// A view's renderer: made per view, with the player it shows given by its `handle` prop.
pub struct Puppet {
    state: Option<Arc<PlayerState>>,
    gpu: Option<Gpu>,
    /// The model this view uploaded: its generation (0: none).
    uploaded: u64,
    /// The last animation deformation version uploaded to this view's vertex buffers.
    uploaded_anim: u64,
    /// This renderer's id, under which its log is kept.
    id: u64,
    /// The time of the last frame, to measure the intervals.
    last: Option<Duration>,
}

/// What is built once per view; its pipeline again when the frame target's format changes.
struct Gpu {
    format: wgpu::TextureFormat,
    format_str: String,
    image_layout: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    mask_layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    pipeline: wgpu::RenderPipeline,
    /// The whites of an eye, into a texture (`drawMasks`).
    mask_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    view_layout: wgpu::BindGroupLayout,
    view_buffer: wgpu::Buffer,
    view_group: wgpu::BindGroup,
    /// The model's layers on the GPU: none before one is uploaded.
    model: Option<DrawModel>,
    /// Dynamic-offset uniform bind group layout for per-layer `Draw` data (group 2).
    draw_layout: wgpu::BindGroupLayout,
    /// Alignment stride for dynamic uniform offsets on this device.
    draw_stride: usize,
    /// The whites of an eye (group 3), and the 1x1 stand-in for a layer without one.
    dummy: (wgpu::Texture, wgpu::BindGroup),
    /// Per-frame snapshot of `built.draw`, populated under the `loaded` lock so encoding runs lock-free.
    draw_snapshot: Vec<LayerDraw>,
    /// Per-frame eye-mask jobs computed under the `loaded` lock and rendered outside it.
    mask_jobs: Vec<MaskJob>,
}

/// Precomputed mapping from an eye layer mesh to the iris meshes clipped to its whites.
struct EyeGroup {
    eye_mesh: usize,
    irises: Vec<usize>,
}

/// One active eye-mask render job for the current frame.
struct MaskJob {
    group_idx: usize,
    bounds: (f32, f32, f32, f32),
}

/// A model on the GPU: its layers in drawing order, precomputed eye-clip groups, and shared draw uniforms.
struct DrawModel {
    layers: Vec<DrawLayer>,
    eye_groups: Vec<EyeGroup>,
    draw_buffer: wgpu::Buffer,
    draw_group: wgpu::BindGroup,
    draw_staging: Vec<u8>,
}

/// A layer on the GPU: its image, static UVs, dynamic positions, and index buffer.
struct DrawLayer {
    /// Base texture (omitted when `frames` already covers `RestImage::Frame(_)`).
    image: Option<(wgpu::Texture, wgpu::BindGroup)>,
    /// An eye's whites, which keep its iris inside them.
    mask_image: Option<(wgpu::Texture, wgpu::BindGroup)>,
    /// A mouth's shapes, closed first.
    frames: Vec<(wgpu::Texture, wgpu::BindGroup)>,
    /// An expression drawn without its own mouth while the character talks.
    talk: Option<(wgpu::Texture, wgpu::BindGroup)>,
    /// Dynamic vertex positions (x, y per vertex).
    pos: wgpu::Buffer,
    /// Static vertex UVs (u, v per vertex), uploaded once at model load.
    uv: wgpu::Buffer,
    index: wgpu::Buffer,
    vertex_count: usize,
    indices: Range<u32>,
    /// The layer's mesh index in `built.meshes`.
    mesh: usize,
    /// Whether this layer's mesh serves as an eye-mask source (must upload positions whenever active).
    is_mask_source: bool,
    /// The whites of the eye this layer's iris sits in, as a texture over their box.
    mask: Option<MaskTex>,
    /// The whites' box in framebuffer pixels, and whether this layer takes them.
    mask_on: bool,
    mask_off: [f32; 2],
    mask_size: [f32; 2],
}

/// An eye's whites over their box, in framebuffer pixels (`drawMasks`).
#[derive(Clone)]
struct MaskTex {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
    /// Per-eye uniform buffer so multiple eye mask passes in one encoder never clobber each other.
    view_buffer: wgpu::Buffer,
    view_group: wgpu::BindGroup,
    size: (u32, u32),
}

impl Puppet {
    /// The renderer the view is made with.
    pub fn new() -> Self {
        Self {
            state: None,
            gpu: None,
            uploaded: 0,
            uploaded_anim: 0,
            id: VIEW_IDS.fetch_add(1, Ordering::Relaxed),
            last: None,
        }
    }
}

impl Default for Puppet {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Puppet {
    fn drop(&mut self) {
        if let Some(state) = &self.state {
            state.forget_view(self.id);
        }
    }
}

impl GpuRenderer for Puppet {
    /// `handle`: the player the view shows (`Player.id`).
    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        if name != "handle" {
            return;
        }
        let next = value.and_then(JsonValue::as_f64).and_then(|id| state::get(id as u32));
        let same = match (&self.state, &next) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            if let Some(old) = &self.state {
                old.forget_view(self.id);
            }
            self.state = next;
            self.uploaded = 0;
            self.uploaded_anim = 0;
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.model = None;
            }
        }
    }

    /// The character is animated (the idle drives it): a frame is drawn per display frame.
    fn animating(&self) -> bool {
        self.state.as_ref().is_some_and(|state| state.animating())
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let started = Instant::now();
        let (device, queue) = (frame.device().clone(), frame.queue().clone());
        let format = frame.format();
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new(&device, format));
        }
        let gpu = self.gpu.as_mut().expect("built above");
        if gpu.format != format {
            gpu.retarget(&device, format);
        }
        let (w, h) = (frame.width() as f32, frame.height() as f32);
        let target = frame.target().clone();
        if let Some(state) = &self.state {
            // Advance animation before locking `loaded` so we never hold `loaded` across tracker/voice locks.
            state.step(Instant::now());
            let vt = state.view_transform();
            // Hold `loaded` only for model/vertex upload and snapshotting draw metadata + eye bounds.
            let view = state
                .with_loaded(|generation, model, anim| {
                    if self.uploaded != generation || gpu.model.is_none() {
                        gpu.set_model(&device, &queue, model, &anim.built);
                        self.uploaded = generation;
                        self.uploaded_anim = 0;
                    }
                    gpu.draw_snapshot.clear();
                    gpu.draw_snapshot.extend_from_slice(&anim.built.draw);
                    if anim.version() != self.uploaded_anim {
                        gpu.upload(&queue, &anim.built);
                        self.uploaded_anim = anim.version();
                    }
                    let view = if w >= 1.0 && h >= 1.0 {
                        let [x0, y0, x1, y1] = state::model_fit_box(model, vt.head).map(|v| v as f32);
                        let s = (w / (x1 - x0)).min(h / (y1 - y0)) * (vt.zoom as f32);
                        Some([
                            2.0 * s / w,
                            2.0 * s / h,
                            -(x0 + x1) * s / w + 2.0 * (vt.x as f32),
                            -(y0 + y1) * s / h + 2.0 * ((anim.move_y as f32) - (vt.y as f32)),
                        ])
                    } else {
                        None
                    };
                    gpu.prepare_masks(&anim.built, view, w, h);
                    view
                })
                .flatten();

            // Encode GPU mask + frame passes completely outside the `loaded` lock.
            if gpu.model.is_some() {
                if let Some(view) = view {
                    queue.write_buffer(&gpu.view_buffer, 0, bytemuck::cast_slice(&view));
                }
                let encoder = frame.encoder();
                gpu.encode_masks(encoder, &device, &queue, view, w, h);
                gpu.draw(encoder, &queue, &target);
            }
        }
        let now = frame.time();
        let interval = self.last.map(|last| now.saturating_sub(last).as_secs_f32() * 1000.0);
        self.last = Some(now);
        if let Some(state) = &self.state {
            let (index, mut views) = state.view(self.id);
            let log = &mut views[index].1;
            log.width = frame.width();
            log.height = frame.height();
            log.scale = frame.scale();
            if log.format != gpu.format_str {
                log.format.clone_from(&gpu.format_str);
            }
            log.push(interval, started.elapsed().as_secs_f32() * 1000.0);
        }
    }
}

impl Gpu {
    /// The view's pipeline and buffers, for frames of `format`.
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let bind_layout = |label: &'static str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let image_layout = bind_layout(
            "livliv image",
            &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        );
        let view_layout = bind_layout(
            "livliv view",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        );
        let draw_layout = bind_layout(
            "livliv draw",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: NonZeroU64::new(DRAW_UNIFORM_BYTES as u64),
                },
                count: None,
            }],
        );
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("livliv image"),
            bind_group_layouts: &[Some(&image_layout), Some(&view_layout), Some(&draw_layout), Some(&image_layout)],
            immediate_size: 0,
        });
        let mask_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("livliv mask"),
            bind_group_layouts: &[Some(&image_layout), Some(&view_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("livliv image"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let main = pipeline(device, &layout, &shader, format, "fs");
        let mask_pipeline = pipeline(device, &mask_layout, &shader, wgpu::TextureFormat::Rgba8Unorm, "fs_mask");
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("livliv image"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let view_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("livliv view"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("livliv view"),
            layout: &view_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &view_buffer,
                    offset: 0,
                    size: None,
                }),
            }],
        });
        let align = (device.limits().min_uniform_buffer_offset_alignment as usize).max(1);
        let draw_stride = DRAW_UNIFORM_BYTES.div_ceil(align) * align;
        let dummy = dummy(device, &image_layout, &sampler);
        Self {
            format,
            format_str: format!("{format:?}"),
            image_layout,
            layout,
            mask_layout,
            shader,
            pipeline: main,
            mask_pipeline,
            sampler,
            view_layout,
            view_buffer,
            view_group,
            model: None,
            draw_layout,
            draw_stride,
            dummy,
            draw_snapshot: Vec::new(),
            mask_jobs: Vec::new(),
        }
    }

    /// Draws into frames of `format` from now on (the model and the buffers stay).
    fn retarget(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        self.pipeline = pipeline(device, &self.layout, &self.shader, format, "fs");
        self.mask_pipeline = pipeline(device, &self.mask_layout, &self.shader, wgpu::TextureFormat::Rgba8Unorm, "fs_mask");
        self.format = format;
        self.format_str = format!("{format:?}");
    }

    /// Uploads the model: each layer its split pos/uv buffers, its image(s), triangles, and eye-clip groups.
    fn set_model(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, model: &Model, built: &Built) {
        let mut layers = Vec::with_capacity(built.meshes.len());
        for (position, mesh) in built.meshes.iter().enumerate() {
            let images = &model.layers[mesh.layer];
            let pos = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("livliv positions"),
                contents: bytemuck::cast_slice(&mesh.rest),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
            let uv = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("livliv uvs"),
                contents: bytemuck::cast_slice(&mesh.uv),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("livliv triangles"),
                contents: bytemuck::cast_slice(&mesh.index),
                usage: wgpu::BufferUsages::INDEX,
            });
            let frames: Vec<_> = images
                .frames
                .iter()
                .map(|pixels| upload(device, queue, pixels, &self.image_layout, &self.sampler))
                .collect();
            // Avoid uploading `frames[0]` twice when a mouth layer's rest image is already in `frames`.
            let image = match mesh.tex {
                RestImage::Frame(_) if !frames.is_empty() => None,
                RestImage::Frame(i) => Some(upload(device, queue, &images.frames[i], &self.image_layout, &self.sampler)),
                RestImage::Texture => Some(upload(device, queue, &images.tex, &self.image_layout, &self.sampler)),
            };
            let mask_image = images
                .mask
                .as_ref()
                .map(|mask| upload(device, queue, mask, &self.image_layout, &self.sampler));
            let talk = images
                .talk
                .as_ref()
                .map(|pixels| upload(device, queue, pixels, &self.image_layout, &self.sampler));
            let indices = 0..mesh.index.len() as u32;
            layers.push(DrawLayer {
                image,
                mask_image,
                frames,
                talk,
                pos,
                uv,
                index,
                vertex_count: mesh.n(),
                indices,
                mesh: position,
                is_mask_source: false,
                mask: None,
                mask_on: false,
                mask_off: [0.0; 2],
                mask_size: [1.0, 1.0],
            });
        }

        // Precompute eye-clipping groups once at model load (eliminates per-frame BTreeMap + string scans).
        let mut eye_groups: Vec<EyeGroup> = Vec::new();
        for (mi, mesh) in built.meshes.iter().enumerate() {
            let layer = &built.def.layers[mesh.layer];
            let Some(clip) = layer.clip.as_deref() else { continue };
            let Some(eye_layer) = built.def.layers.iter().position(|l| l.id == clip) else { continue };
            let Some(eye_mesh) = built.meshes.iter().position(|m| m.layer == eye_layer) else { continue };
            if layers[eye_mesh].mask_image.is_none() {
                continue;
            }
            layers[eye_mesh].is_mask_source = true;
            if let Some(group) = eye_groups.iter_mut().find(|g| g.eye_mesh == eye_mesh) {
                group.irises.push(mi);
            } else {
                eye_groups.push(EyeGroup { eye_mesh, irises: vec![mi] });
            }
        }

        let draw_bytes = (self.draw_stride * layers.len().max(1)) as u64;
        let draw_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("livliv draw"),
            size: draw_bytes,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let draw_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("livliv draw"),
            layout: &self.draw_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &draw_buffer,
                    offset: 0,
                    size: NonZeroU64::new(DRAW_UNIFORM_BYTES as u64),
                }),
            }],
        });
        let draw_staging = vec![0u8; draw_bytes as usize];

        self.model = Some(DrawModel { layers, eye_groups, draw_buffer, draw_group, draw_staging });
    }

    /// Writes deformed positions (only x/y, not static UVs) for visible layers and active mask sources.
    fn upload(&mut self, queue: &wgpu::Queue, built: &Built) {
        let Some(model) = self.model.as_mut() else { return };
        for layer in &model.layers {
            if layer.vertex_count == 0 {
                continue;
            }
            if !built.draw[layer.mesh].visible && !layer.is_mask_source {
                continue;
            }
            let mesh = &built.meshes[layer.mesh];
            queue.write_buffer(&layer.pos, 0, bytemuck::cast_slice(&mesh.out));
        }
    }

    /// Computes active eye-mask screen bounds under the `loaded` lock (zero allocations).
    fn prepare_masks(&mut self, built: &Built, view: Option<[f32; 4]>, w: f32, h: f32) {
        self.mask_jobs.clear();
        let Some(model) = self.model.as_ref() else { return };
        let Some(view) = view else { return };
        for (group_idx, group) in model.eye_groups.iter().enumerate() {
            let active = group.irises.iter().any(|&mi| built.draw[mi].visible && built.draw[mi].soft > 0.0);
            if !active {
                continue;
            }
            let eye_layer = &model.layers[group.eye_mesh];
            if eye_layer.indices.is_empty() || eye_layer.vertex_count == 0 || eye_layer.mask_image.is_none() {
                continue;
            }
            let bounds = box_of(&built.meshes[group.eye_mesh], &view, w, h);
            if bounds.2 > bounds.0 && bounds.3 > bounds.1 {
                self.mask_jobs.push(MaskJob { group_idx, bounds });
            }
        }
    }

    /// Renders eye-white masks into offscreen textures for each prepared job (runs outside the `loaded` lock).
    fn encode_masks(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: Option<[f32; 4]>,
        w: f32,
        h: f32,
    ) {
        let Some(model) = self.model.as_mut() else { return };
        for layer in &mut model.layers {
            layer.mask_on = false;
        }
        let Some(view) = view else { return };
        for job in &self.mask_jobs {
            let group = &model.eye_groups[job.group_idx];
            let (x0, y0, x1, y1) = job.bounds;
            let eye_pos = group.eye_mesh;
            let layer = &mut model.layers[eye_pos];
            let Some((_, mask_image)) = layer.mask_image.as_ref() else { continue };
            let req = ((x1 - x0).ceil().max(1.0) as u32, (y1 - y0).ceil().max(1.0) as u32);
            // Grow-only 32px-quantized texture capacity avoids reallocating GPU textures on 1px head motion.
            let need_realloc = layer
                .mask
                .as_ref()
                .map(|m| req.0 > m.size.0 || req.1 > m.size.1)
                .unwrap_or(true);
            if need_realloc {
                let size = (req.0.div_ceil(32) * 32, req.1.div_ceil(32) * 32);
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("livliv whites"),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                let group_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("livliv whites"),
                    layout: &self.image_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    ],
                });
                let view_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("livliv mask view"),
                    size: 16,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let view_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("livliv mask view"),
                    layout: &self.view_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &view_buffer,
                            offset: 0,
                            size: None,
                        }),
                    }],
                });
                layer.mask = Some(MaskTex { _texture: texture, view, group: group_bg, view_buffer, view_group, size });
            }
            let mask = layer.mask.as_ref().expect("built above").clone();
            let (mw, mh) = (req.0 as f32, req.1 as f32);
            let [sx, sy, ox, oy] = view;
            let mask_view = [
                sx * w / mw,
                sy * h / mh,
                ((ox + 1.0) * w - 2.0 * x0 - mw) / mw,
                ((oy + 1.0) * h - 2.0 * y0 - mh) / mh,
            ];
            queue.write_buffer(&mask.view_buffer, 0, bytemuck::cast_slice(&mask_view));
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("livliv whites"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &mask.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_viewport(0.0, 0.0, mw, mh, 0.0, 1.0);
                pass.set_pipeline(&self.mask_pipeline);
                pass.set_bind_group(0, mask_image, &[]);
                pass.set_bind_group(1, &mask.view_group, &[]);
                pass.set_vertex_buffer(0, layer.pos.slice(..));
                pass.set_vertex_buffer(1, layer.uv.slice(..));
                pass.set_index_buffer(layer.index.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(layer.indices.clone(), 0, 0..1);
            }
            for &mi in &model.eye_groups[job.group_idx].irises {
                let iris = &mut model.layers[mi];
                iris.mask = Some(mask.clone());
                iris.mask_on = true;
                iris.mask_off = [x0, y0];
                iris.mask_size = [mask.size.0 as f32, mask.size.1 as f32];
            }
        }
    }

    /// Encodes the main color pass using the snapshotted `draw_snapshot` and a single dynamic-offset uniform upload.
    fn draw(&mut self, encoder: &mut wgpu::CommandEncoder, queue: &wgpu::Queue, target: &wgpu::TextureView) {
        let Some(model) = self.model.as_mut() else { return };
        let stride = self.draw_stride;
        // Pack all visible layers' Draw uniforms in one staging write.
        let mut count = 0usize;
        for (mi, layer) in model.layers.iter().enumerate() {
            let state = self.draw_snapshot.get(mi).copied().unwrap_or_default();
            if !state.visible || layer.indices.is_empty() || layer.vertex_count == 0 {
                continue;
            }
            let uniform: [f32; 8] = [
                state.alpha,
                if layer.mask_on { 1.0 } else { 0.0 },
                layer.mask_off[0],
                layer.mask_off[1],
                layer.mask_size[0],
                layer.mask_size[1],
                0.0,
                0.0,
            ];
            let start = count * stride;
            model.draw_staging[start..start + DRAW_UNIFORM_BYTES]
                .copy_from_slice(bytemuck::cast_slice(&uniform));
            count += 1;
        }
        if count > 0 {
            queue.write_buffer(&model.draw_buffer, 0, &model.draw_staging[..count * stride]);
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("livliv frame"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &self.view_group, &[]);
        let mut slot = 0usize;
        for (mi, layer) in model.layers.iter().enumerate() {
            let state = self.draw_snapshot.get(mi).copied().unwrap_or_default();
            if !state.visible || layer.indices.is_empty() || layer.vertex_count == 0 {
                continue;
            }
            let fallback = layer
                .image
                .as_ref()
                .map(|t| &t.1)
                .or_else(|| layer.frames.first().map(|t| &t.1));
            let image = if state.talk {
                layer.talk.as_ref().map(|t| &t.1).or(fallback)
            } else if !layer.frames.is_empty() {
                Some(&layer.frames[state.frame.min(layer.frames.len() - 1)].1)
            } else {
                fallback
            };
            let Some(image) = image else {
                slot += 1;
                continue;
            };
            let offset = (slot * stride) as u32;
            slot += 1;
            pass.set_bind_group(0, image, &[]);
            pass.set_bind_group(2, &model.draw_group, &[offset]);
            pass.set_bind_group(3, layer.mask.as_ref().map(|m| &m.group).unwrap_or(&self.dummy.1), &[]);
            pass.set_vertex_buffer(0, layer.pos.slice(..));
            pass.set_vertex_buffer(1, layer.uv.slice(..));
            pass.set_index_buffer(layer.index.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(layer.indices.clone(), 0, 0..1);
        }
    }
}

/// The box an eye's whites cover, in framebuffer pixels, with a texel or two of margin.
fn box_of(mesh: &crate::weights::Mesh, view: &[f32; 4], w: f32, h: f32) -> (f32, f32, f32, f32) {
    let (sx, sy, ox, oy) = (view[0], view[1], view[2], view[3]);
    let (mut x0, mut y0) = (f32::INFINITY, f32::INFINITY);
    let (mut x1, mut y1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for i in 0..mesh.n() {
        let x = (mesh.out[2 * i] * sx + ox + 1.0) * w / 2.0;
        let y = (1.0 + mesh.out[2 * i + 1] * sy + oy) * h / 2.0;
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    ((x0.floor() - 2.0).max(0.0), (y0.floor() - 2.0).max(0.0), (x1.ceil() + 2.0).min(w), (y1.ceil() + 2.0).min(h))
}

/// Uploads `pixels` with on-demand mipmaps (no retained CPU mip levels): returns the texture and bind group.
fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pixels: &Pixels,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("livliv image"),
        size: wgpu::Extent3d { width: pixels.width, height: pixels.height, depth_or_array_layers: 1 },
        mip_level_count: pixels.mip_count(),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    pixels.for_each_mip(|level, w, h, data| {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("livliv image"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    });
    (texture, group)
}

/// The draw pipeline: separate dynamic position buffer (slot 0) and static UV buffer (slot 1),
/// blended as premultiplied alpha into frames of `format`.
fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    entry: &str,
) -> wgpu::RenderPipeline {
    const POS_ATTR: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: 0,
        shader_location: 0,
    }];
    const UV_ATTR: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: 0,
        shader_location: 1,
    }];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("livliv image"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[
                wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &POS_ATTR,
                },
                wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &UV_ATTR,
                },
            ],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: (entry == "fs").then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// A 1x1 stand-in for a layer without an eye's whites.
fn dummy(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("livliv no mask"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("livliv no mask"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    });
    (texture, group)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::LayerImages;
    use futures::executor::block_on;

    fn test_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        block_on(async {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                })
                .await
                .ok()?;
            adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("livliv gpu test"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    experimental_features: Default::default(),
                    memory_hints: Default::default(),
                    trace: wgpu::Trace::Off,
                })
                .await
                .ok()
        })
    }

    fn solid_pixels(w: u32, h: u32, rgba: [u8; 4]) -> Pixels {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            data.extend_from_slice(&rgba);
        }
        Pixels { width: w, height: h, rgba: data }
    }

    fn synthetic_model(name: &str, layer_count: usize, include_empty_layer: bool) -> Arc<Model> {
        let mut layers_json = Vec::new();
        let mut layer_images = Vec::new();
        for i in 0..layer_count {
            let empty = include_empty_layer && i == layer_count - 1;
            layers_json.push(format!(
                r#"{{"id":"l{i}","texture":"textures/l{i}.webp","x":0,"y":0,"w":16,"h":16,"group":"head"}}"#
            ));
            layer_images.push(LayerImages {
                tex: solid_pixels(16, 16, if empty { [0, 0, 0, 0] } else { [255, 200, 180, 255] }),
                frames: Vec::new(),
                mask: None,
                talk: None,
                full: None,
            });
        }
        let json = format!(
            r#"{{"format":"livliv-model","version":4,"name":"{name}","canvas":[16,16],
                "anchors":{{"head":{{"cx":8,"cy":8,"rx":4,"ry":4}},"face":[2,2,14,14],
                "neck_y":10,"bottom_y":15,"hair_root_y":3}},
                "layers":[{}]}}"#,
            layers_json.join(",")
        );
        Arc::new(Model {
            def: crate::model::read_model(json.as_bytes()).expect("model"),
            keyforms: None,
            layers: layer_images,
            fit: std::sync::atomic::AtomicU8::new(0),
        })
    }

    #[test]
    fn empty_mesh_layer_and_bundled_kujira_draw_without_panicking() {
        let Some((device, queue)) = test_device() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut gpu = Gpu::new(&device, format);
        let target_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d { width: 128, height: 128, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let target = target_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let state = PlayerState::new();
        let m = synthetic_model("EmptyLayer", 2, true);
        state.set_model(m);
        let t0 = Instant::now();
        state.step(t0);
        state.step(t0 + Duration::from_millis(16));
        let view = [2.0 / 16.0, 2.0 / 16.0, -1.0, -1.0];
        state.with_loaded(|_, model, anim| {
            assert!(anim.built.meshes.iter().any(|mesh| mesh.n() == 0 && mesh.index.is_empty()));
            gpu.set_model(&device, &queue, model, &anim.built);
            gpu.draw_snapshot.clear();
            gpu.draw_snapshot.extend_from_slice(&anim.built.draw);
            gpu.upload(&queue, &anim.built);
            gpu.prepare_masks(&anim.built, Some(view), 128.0, 128.0);
        });
        queue.write_buffer(&gpu.view_buffer, 0, bytemuck::cast_slice(&view));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        gpu.encode_masks(&mut encoder, &device, &queue, Some(view), 128.0, 128.0);
        gpu.draw(&mut encoder, &queue, &target);
        queue.submit(Some(encoder.finish()));
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("poll");

        // Also verify bundled `assets/p01.livliv` (Kujira) draws cleanly on GPU.
        let kujira = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/p01.livliv");
        let bytes = std::fs::read(&kujira).expect("read p01.livliv");
        let model = crate::load::load_zip(&bytes).expect("load p01.livliv");
        state.set_model(model);
        let t1 = Instant::now();
        state.step(t1);
        state.step(t1 + Duration::from_millis(16));
        let view = [1.0 / 512.0, 1.0 / 768.0, -1.0, -1.0];
        state.with_loaded(|_, model, anim| {
            gpu.set_model(&device, &queue, model, &anim.built);
            gpu.draw_snapshot.clear();
            gpu.draw_snapshot.extend_from_slice(&anim.built.draw);
            gpu.upload(&queue, &anim.built);
            gpu.prepare_masks(&anim.built, Some(view), 128.0, 128.0);
        });
        queue.write_buffer(&gpu.view_buffer, 0, bytemuck::cast_slice(&view));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        gpu.encode_masks(&mut encoder, &device, &queue, Some(view), 128.0, 128.0);
        gpu.draw(&mut encoder, &queue, &target);
        queue.submit(Some(encoder.finish()));
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("poll");
    }
}
