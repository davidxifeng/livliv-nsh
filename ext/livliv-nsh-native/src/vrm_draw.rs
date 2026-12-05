//! VRM GPU upload and rendering (`vrm_gpu` holds the shared pipelines).
//! Static meshes, morph deltas, and textures are uploaded once per `(Device, VrmAsset)`
//! and shared across views (`UploadedAsset`), while each view owns lightweight dynamic
//! uniform/storage buffers and reusable scratch buffers (`ViewModel`).

use std::{collections::HashMap, sync::Arc};

use nsh_gpu::wgpu;
use nsh_gpu::wgpu::util::DeviceExt;

use crate::{
    math3::Mat4,
    pixels::Picture,
    vrm::{Frame, NodePose, VrmAsset},
    vrm_gpu::{self, Cull, Style, VrmGpu},
    vrm_material::{Alpha, Filtering, Material, OutlineWidth, Tex},
    vrm_mesh::{Skin, Surface},
    vrm_pose::VrmPose,
};

/// What one draw knows (`vrm_gpu`'s group 1), in bytes (3x mat4 + flags vec4u + morph vec4u).
const DRAW: u64 = 224;

/// Stride between consecutive draw uniform entries in `ViewModel::draws` (uniform alignment).
const STRIDE: u64 = 256;

/// Immutable static GPU buffers for one surface, shared across views on the same device.
pub struct UploadedSurface {
    pub vertex: wgpu::Buffer,
    pub index: wgpu::Buffer,
    pub count: u32,
    pub material: usize,
    pub deltas: Option<wgpu::Buffer>,
    pub weight_cap: usize,
    pub corners: u32,
    pub max_targets: usize,
}

/// Immutable material uniform + texture bind group (group 2), shared across views.
pub struct GpuMaterial {
    pub group: wgpu::BindGroup,
}

/// Static GPU resources for a `VrmAsset` (meshes, morph deltas, textures, material bind groups),
/// shared across all views on the same `wgpu::Device`.
pub struct UploadedAsset {
    pub surfaces: Vec<UploadedSurface>,
    pub materials: Vec<GpuMaterial>,
    pub skin_joint_counts: Vec<usize>,
}

/// Per-view dynamic buffers and reusable CPU scratch space for drawing a `VrmAsset`.
pub struct ViewModel {
    pub asset: Arc<UploadedAsset>,
    frame_buf: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    bones: Vec<wgpu::Buffer>,
    weights: Vec<(wgpu::Buffer, usize)>,
    draws: wgpu::Buffer,
    draw_groups: Vec<[wgpu::BindGroup; 4]>,
    scratch: DrawScratch,
}

/// Per-surface matrices computed once per frame (reused across all passes of that surface).
#[derive(Clone, Copy, Default)]
struct SurfaceFrame {
    model_view: [f32; 16],
    normal_matrix: [f32; 16],
    bind_inverse: [f32; 16],
}

/// Reusable per-view scratch vectors eliminating per-frame allocations in `draw()`.
#[derive(Default)]
struct DrawScratch {
    opaque: Vec<(i32, usize, f64, Pass)>,
    transparent: Vec<(i32, f64, Pass)>,
    passes: Vec<Pass>,
    surfaces: Vec<SurfaceFrame>,
    staged: Vec<u8>,
    bone_bytes: Vec<u8>,
    pipelines: Vec<wgpu::RenderPipeline>,
}

/// One pass of a frame: a surface's triangles with its cull mode and uniform slot.
#[derive(Clone, Copy)]
struct Pass {
    surface: usize,
    outline: bool,
    cull: Cull,
    slot: usize,
}

fn f32s(out: &mut Vec<u8>, values: &[f64]) {
    out.extend(values.iter().flat_map(|v| (*v as f32).to_ne_bytes()));
}

fn f32_bytes(values: &[f32]) -> &[u8] {
    bytemuck::cast_slice(values)
}

fn four(out: &mut Vec<u8>, values: [f32; 4]) {
    for v in values {
        out.extend_from_slice(&v.to_ne_bytes());
    }
}

fn corners(surface: &Surface) -> Vec<u8> {
    let mut out = Vec::with_capacity(surface.vertices.len() / 18 * 72);
    for corner in surface.vertices.as_chunks::<18>().0 {
        for (from, n) in [(0, 3), (3, 3), (6, 2), (8, 2)] {
            out.extend(corner[from..from + n].iter().flat_map(|v| v.to_ne_bytes()));
        }
        out.extend(corner[10..14].iter().flat_map(|j| (*j as u32).to_ne_bytes()));
        out.extend(corner[14..18].iter().flat_map(|w| w.to_ne_bytes()));
    }
    out
}

fn transform(out: &mut Vec<u8>, tex: Option<&Tex>) {
    let m = tex.and_then(|t| t.transform).unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    for column in 0..3 {
        f32s(out, &m[column * 3..column * 3 + 3]);
        out.extend([0; 4]);
    }
}

/// Packs a `Material` into the 496-byte WGSL `Mat` uniform layout.
fn material_bytes(m: &Material) -> [u8; 496] {
    let mut out = Vec::with_capacity(496);
    let outline = m.outline.as_ref();
    let none: Option<Tex> = None;
    let width_map = outline.map_or(&none, |o| &o.width_map);
    let blend = f32::from(matches!(m.alpha, Alpha::Blend));
    let outline_color = outline.map_or([0.0; 3], |o| o.color);
    four(&mut out, m.color);
    four(&mut out, [m.shade[0], m.shade[1], m.shade[2], m.shading_toony]);
    four(
        &mut out,
        [
            m.shading_shift,
            m.emissive_strength,
            match m.alpha {
                Alpha::Mask(cutoff) => cutoff,
                _ => 0.0,
            },
            blend,
        ],
    );
    four(&mut out, [m.rim_color[0], m.rim_color[1], m.rim_color[2], m.rim_lighting_mix]);
    four(
        &mut out,
        [
            m.rim_fresnel_power,
            m.rim_lift,
            outline.map_or(1.0, |o| o.lighting_mix),
            outline.map_or(0.0, |o| o.width),
        ],
    );
    four(&mut out, [m.emissive[0], m.emissive[1], m.emissive[2], m.normal.as_ref().map_or(1.0, |n| n.normal_scale)]);
    four(&mut out, [outline_color[0], outline_color[1], outline_color[2], 0.0]);
    four(&mut out, [m.metalness, m.roughness, m.kind.shader_code(), f32::from(m.double_sided)]);
    let mut has = 0u32;
    let mut sets = 0u32;
    for (bit, tex) in [
        (1, m.map.as_ref()),
        (2, m.normal.as_ref()),
        (4, m.emissive_map.as_ref()),
        (8, m.shade_map.as_ref()),
        (16, m.matcap.as_ref()),
        (32, m.rim_map.as_ref()),
        (64, m.mr_map.as_ref()),
        (128, width_map.as_ref()),
    ] {
        if let Some(tex) = tex {
            has |= bit;
            sets |= u32::from(tex.set == 1) * bit;
        }
    }
    out.extend(has.to_ne_bytes());
    out.extend(sets.to_ne_bytes());
    out.extend([0; 8]);
    for tex in [&m.map, &m.normal, &m.emissive_map, &m.shade_map, &m.rim_map, width_map, &m.mr_map] {
        transform(&mut out, tex.as_ref());
    }
    four(&mut out, [m.matcap_color[0], m.matcap_color[1], m.matcap_color[2], 0.0]);
    out.try_into().expect("496 bytes")
}

/// Writes a skin's joint matrices into reusable `out` buffer without reallocating.
fn write_bones(nodes: &[NodePose], skin: &Skin, out: &mut Vec<u8>) {
    out.clear();
    let needed = skin.joints.len().max(1) * 64;
    if out.capacity() < needed {
        out.reserve(needed - out.capacity());
    }
    for (i, &joint) in skin.joints.iter().enumerate() {
        let inverse = skin.inverse.get(i).copied().unwrap_or(Mat4::IDENTITY);
        let m = nodes.get(joint).map_or(inverse, |node| node.world.mul(inverse));
        f32s(out, &m.0);
    }
}

fn bound_texture(
    gpu: &VrmGpu,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pictures: &[Option<Picture>],
    textures: &mut HashMap<(usize, bool, bool), wgpu::TextureView>,
    tex: Option<&Tex>,
) -> (wgpu::Sampler, wgpu::TextureView) {
    let Some(tex) = tex else {
        return (gpu.sampler(device, Filtering::LINEAR), gpu.dummy.clone());
    };
    let key = (tex.image, tex.srgb, tex.filtering.mip.is_some());
    let view = match textures.get(&key) {
        Some(v) => v.clone(),
        None => {
            let Some(picture) = pictures.get(tex.image).and_then(Option::as_ref) else {
                return (gpu.sampler(device, tex.filtering), gpu.dummy.clone());
            };
            let uploaded = gpu.put(device, queue, (&picture.rgba, picture.width, picture.height), tex.srgb, tex.filtering);
            textures.insert(key, uploaded.clone());
            uploaded
        }
    };
    (gpu.sampler(device, tex.filtering), view)
}

/// Uploads static meshes, morph deltas, and textures once per `(device, asset)` and caches
/// the shared `Arc<UploadedAsset>` on `asset`, freeing CPU-side decoded RGBA pictures afterward.
pub fn get_or_upload_asset(gpu: &VrmGpu, device: &wgpu::Device, queue: &wgpu::Queue, asset: &VrmAsset) -> Arc<UploadedAsset> {
    let mut cache = asset.gpu_cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_id, uploaded)) = cache.as_ref()
        && *cached_id == gpu.id()
    {
        return uploaded.clone();
    }

    let pictures = asset.pictures.lock().unwrap_or_else(|e| e.into_inner());
    let mut textures: HashMap<(usize, bool, bool), wgpu::TextureView> = HashMap::new();
    let mut materials = Vec::with_capacity(asset.materials.len());
    for m in &asset.materials {
        let uniform = vrm_gpu::buffer(device, "livliv vrm material", 496, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        queue.write_buffer(&uniform, 0, &material_bytes(m));
        let slots = [
            m.map.as_ref(),
            m.normal.as_ref(),
            m.emissive_map.as_ref(),
            m.shade_map.as_ref(),
            m.matcap.as_ref(),
            m.rim_map.as_ref(),
            m.mr_map.as_ref(),
            m.outline.as_ref().and_then(|o| o.width_map.as_ref()),
        ];
        let bound: Vec<(wgpu::Sampler, wgpu::TextureView)> = slots
            .iter()
            .map(|tex| bound_texture(gpu, device, queue, &pictures, &mut textures, *tex))
            .collect();
        let mut entries = Vec::with_capacity(19);
        entries.push(wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniform, offset: 0, size: None }),
        });
        for (k, (sampler, view)) in bound.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry { binding: 2 * k as u32 + 1, resource: wgpu::BindingResource::Sampler(sampler) });
            entries.push(wgpu::BindGroupEntry { binding: 2 * k as u32 + 2, resource: wgpu::BindingResource::TextureView(view) });
        }
        entries.push(wgpu::BindGroupEntry { binding: 17, resource: wgpu::BindingResource::Sampler(&gpu.dfg.1) });
        entries.push(wgpu::BindGroupEntry { binding: 18, resource: wgpu::BindingResource::TextureView(&gpu.dfg.0) });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("livliv vrm material"),
            layout: &gpu.material_layout,
            entries: &entries,
        });
        materials.push(GpuMaterial { group });
    }
    drop(pictures);

    let mut surfaces = Vec::with_capacity(asset.surfaces.len());
    for surface in &asset.surfaces {
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("livliv vrm corners"),
            contents: &corners(surface),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("livliv vrm triangles"),
            contents: bytemuck::cast_slice(&surface.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let corners_n = surface.vertices.len() / 18;
        let max_targets = if corners_n > 0 { surface.morphs.len() / (corners_n * 3) } else { 0 };
        let weight_cap = max_targets.max(surface.morph_weights.len()).max(1);
        let deltas = if surface.morphs.is_empty() {
            None
        } else {
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("livliv vrm morphs"),
                contents: f32_bytes(&surface.morphs),
                usage: wgpu::BufferUsages::STORAGE,
            });
            Some(buf)
        };
        surfaces.push(UploadedSurface {
            vertex,
            index,
            count: surface.indices.len() as u32,
            material: surface.material,
            deltas,
            weight_cap,
            corners: corners_n as u32,
            max_targets,
        });
    }

    let skin_joint_counts = asset.skins.iter().map(|s| s.joints.len().max(1)).collect();
    let uploaded = Arc::new(UploadedAsset { surfaces, materials, skin_joint_counts });
    *cache = Some((gpu.id(), uploaded.clone()));
    // Reclaim decoded CPU RGBA pictures once cached on GPU.
    asset.pictures.lock().unwrap_or_else(|e| e.into_inner()).clear();
    uploaded
}

/// Prepares per-view lightweight dynamic buffers bound to the shared `UploadedAsset`.
pub fn prepare_view(gpu: &VrmGpu, device: &wgpu::Device, queue: &wgpu::Queue, asset: &VrmAsset) -> ViewModel {
    let shared = get_or_upload_asset(gpu, device, queue, asset);
    let (frame_buf, frame_group) = gpu.make_frame_binding(device);

    let bones: Vec<wgpu::Buffer> = shared
        .skin_joint_counts
        .iter()
        .map(|&joints| vrm_gpu::buffer(device, "livliv vrm bones", joints as u64 * 64, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST))
        .collect();

    let draws = vrm_gpu::buffer(
        device,
        "livliv vrm draws",
        (shared.surfaces.len().max(1) as u64) * 4 * STRIDE,
        wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    );

    let mut weights = Vec::with_capacity(shared.surfaces.len());
    let mut draw_groups = Vec::with_capacity(shared.surfaces.len());
    for (s, (gpu_surf, cpu_surf)) in shared.surfaces.iter().zip(&asset.surfaces).enumerate() {
        let bone_buf = cpu_surf.skin.map_or(&gpu.zero, |sk| &bones[sk]);
        let weight_buf = vrm_gpu::buffer(
            device,
            "livliv vrm morph weights",
            (gpu_surf.weight_cap as u64) * 4,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        );
        let delta_buf = gpu_surf.deltas.as_ref().unwrap_or(&gpu.zero);
        let groups = [0, 1, 2, 3].map(|k| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("livliv vrm draw"),
                layout: &gpu.draw_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &draws,
                            offset: (s * 4 + k) as u64 * STRIDE,
                            size: std::num::NonZeroU64::new(DRAW),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: bone_buf, offset: 0, size: None }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &weight_buf, offset: 0, size: None }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: delta_buf, offset: 0, size: None }),
                    },
                ],
            })
        });
        weights.push((weight_buf, gpu_surf.weight_cap));
        draw_groups.push(groups);
    }

    ViewModel {
        asset: shared,
        frame_buf,
        frame_group,
        bones,
        weights,
        draws,
        draw_groups,
        scratch: DrawScratch::default(),
    }
}

fn frame_uniform(frame: &Frame) -> ([u8; 128], Mat4, Mat4) {
    let (view, projection) = frame.camera();
    // Map GL depth [-1, 1] to WebGPU depth [0, 1]: z' = 0.5 * z + 0.5 on projection's third row.
    let mut e = projection.0;
    for i in [2, 6, 10, 14] {
        e[i] = 0.5 * e[i] + 0.5 * e[i + 1];
    }
    let projection = Mat4(e);
    let view_projection = projection.mul(view);
    let mut out = Vec::with_capacity(128);
    f32s(&mut out, &projection.0);
    let light = 3.0f64.sqrt().recip();
    f32s(&mut out, &[light, light, light, 0.0]);
    f32s(&mut out, &[std::f64::consts::PI; 4]);
    f32s(&mut out, &[0.6; 4]);
    f32s(&mut out, &[projection.0[5], 0.0, 0.0, 0.0]);
    (out.try_into().expect("128 bytes"), view, view_projection)
}

/// Computes per-surface matrices once and populates sorted opaque + transparent draw passes in `scratch`.
fn build_passes(asset: &VrmAsset, pose: &VrmPose, view: &Mat4, view_projection: &Mat4, scratch: &mut DrawScratch) {
    scratch.opaque.clear();
    scratch.transparent.clear();
    scratch.passes.clear();
    scratch.surfaces.resize(asset.surfaces.len(), SurfaceFrame::default());

    for (s, surface) in asset.surfaces.iter().enumerate() {
        if surface.indices.is_empty() {
            continue;
        }
        let m = &asset.materials[surface.material];
        let world = pose.nodes[surface.node].world;
        let model_view = view.mul(world);
        let nm = model_view.normal_matrix();
        let mut normal_mat = [0.0f32; 16];
        for c in 0..4 {
            for r in 0..4 {
                normal_mat[c * 4 + r] = if r < 3 && c < 3 {
                    nm[r][c] as f32
                } else if r == c {
                    1.0
                } else {
                    0.0
                };
            }
        }
        let bind_inv = surface.skin.map_or(Mat4::IDENTITY, |_| world.inverse_affine());
        scratch.surfaces[s] = SurfaceFrame {
            model_view: model_view.0.map(|v| v as f32),
            normal_matrix: normal_mat,
            bind_inverse: bind_inv.0.map(|v| v as f32),
        };

        let mirrored = world.determinant() < 0.0;
        let z = world.position().through(view_projection).z();
        let is_blend = matches!(m.alpha, Alpha::Blend);

        for outline in [false, true].into_iter().filter(|&o| !o || m.outlined()) {
            let faces: &[Cull] = match (outline, m.double_sided, is_blend) {
                (true, _, _) => &[Cull::Front],
                (false, true, true) => &[Cull::Front, Cull::Back],
                (false, true, false) => &[Cull::None],
                _ => &[Cull::Back],
            };
            for (k, &base_cull) in faces.iter().enumerate() {
                let cull = if mirrored { base_cull.flipped() } else { base_cull };
                let pass = Pass { surface: s, outline, cull, slot: 2 * usize::from(outline) + k };
                if is_blend {
                    scratch.transparent.push((m.render_order, z, pass));
                } else {
                    scratch.opaque.push((m.render_order, surface.material, z, pass));
                }
            }
        }
    }

    scratch.opaque.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
    scratch.transparent.sort_by(|a, b| a.0.cmp(&b.0).then((-a.1).total_cmp(&(-b.1))));
    scratch.passes.extend(scratch.opaque.iter().map(|p| p.3));
    scratch.passes.extend(scratch.transparent.iter().map(|p| p.2));
}

fn write_draw_uniform(dst: &mut [u8], sf: &SurfaceFrame, surface: &Surface, gpu_surf: &UploadedSurface, m: &Material, pose: &VrmPose, pass: &Pass) {
    dst[0..64].copy_from_slice(f32_bytes(&sf.model_view));
    dst[64..128].copy_from_slice(f32_bytes(&sf.normal_matrix));
    dst[128..192].copy_from_slice(f32_bytes(&sf.bind_inverse));
    let screen = pass.outline && m.outline.as_ref().is_some_and(|o| o.mode == OutlineWidth::Screen);
    let flags = [
        u32::from(surface.skin.is_some()),
        u32::from(pass.outline),
        u32::from(screen),
        u32::from(surface.flat),
    ];
    dst[192..208].copy_from_slice(bytemuck::cast_slice(&flags));
    let morph_count = pose.morph.get(pass.surface).map_or(0, Vec::len).min(gpu_surf.max_targets) as u32;
    let morph_info = [morph_count, gpu_surf.corners, 0u32, 0u32];
    dst[208..224].copy_from_slice(bytemuck::cast_slice(&morph_info));
}

/// Draws `asset` + `pose` from `cam_frame` into MSAA `color` (resolved to `target`) against `depth`.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    gpu: &VrmGpu,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    asset: &VrmAsset,
    pose: &VrmPose,
    cam_frame: &Frame,
    model: &mut ViewModel,
    encoder: &mut wgpu::CommandEncoder,
    target: Option<&wgpu::TextureView>,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    size: (u32, u32),
) {
    let (frame_bytes, view, view_projection) = frame_uniform(cam_frame);
    queue.write_buffer(&model.frame_buf, 0, &frame_bytes);
    for (skin, buffer) in asset.skins.iter().zip(&model.bones) {
        write_bones(&pose.nodes, skin, &mut model.scratch.bone_bytes);
        queue.write_buffer(buffer, 0, &model.scratch.bone_bytes);
    }
    for (s, (weights, cap)) in model.weights.iter().enumerate() {
        let src = pose.morph.get(s).map_or(&[][..], Vec::as_slice);
        let n = src.len().min(*cap);
        if n > 0 {
            queue.write_buffer(weights, 0, f32_bytes(&src[..n]));
        }
    }

    build_passes(asset, pose, &view, &view_projection, &mut model.scratch);

    let staged_len = asset.surfaces.len().max(1) * 4 * STRIDE as usize;
    if model.scratch.staged.len() != staged_len {
        model.scratch.staged.resize(staged_len, 0);
    }
    model.scratch.pipelines.clear();
    for pass in &model.scratch.passes {
        let surface = &asset.surfaces[pass.surface];
        let gpu_surf = &model.asset.surfaces[pass.surface];
        let m = &asset.materials[surface.material];
        let at = (pass.surface * 4 + pass.slot) * STRIDE as usize;
        write_draw_uniform(
            &mut model.scratch.staged[at..at + DRAW as usize],
            &model.scratch.surfaces[pass.surface],
            surface,
            gpu_surf,
            m,
            pose,
            pass,
        );
        model.scratch.pipelines.push(gpu.pipeline(
            device,
            format,
            Style {
                kind: m.kind,
                cull: pass.cull,
                blend: matches!(m.alpha, Alpha::Blend),
                depth_write: m.depth_write,
            },
        ));
    }
    queue.write_buffer(&model.draws, 0, &model.scratch.staged);

    let (width, height) = size;
    let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("livliv vrm"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            depth_slice: None,
            resolve_target: target,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    render.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
    render.set_bind_group(0, &model.frame_group, &[]);
    for (pass, pipeline) in model.scratch.passes.iter().zip(&model.scratch.pipelines) {
        let surface = &model.asset.surfaces[pass.surface];
        render.set_pipeline(pipeline);
        render.set_bind_group(1, &model.draw_groups[pass.surface][pass.slot], &[]);
        render.set_bind_group(2, &model.asset.materials[surface.material].group, &[]);
        render.set_vertex_buffer(0, surface.vertex.slice(..));
        render.set_index_buffer(surface.index.slice(..), wgpu::IndexFormat::Uint32);
        render.draw_indexed(0..surface.count, 0, 0..1);
    }
}

/// Offscreen MSAA render target with readback, for GPU golden and smoke tests.
#[cfg(test)]
pub struct Offscreen {
    pub width: u32,
    pub height: u32,
    format: wgpu::TextureFormat,
    color: wgpu::Texture,
    depth: wgpu::Texture,
    resolved: wgpu::Texture,
    readback: wgpu::Buffer,
}

#[cfg(test)]
impl Offscreen {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, (width, height): (u32, u32)) -> Self {
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = |label: &'static str, format, samples, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        Self {
            width,
            height,
            format,
            color: texture("livliv vrm frame", format, vrm_gpu::SAMPLES, usage),
            depth: texture("livliv vrm depth", vrm_gpu::DEPTH, vrm_gpu::SAMPLES, usage),
            resolved: texture("livliv vrm resolved", format, 1, usage | wgpu::TextureUsages::COPY_SRC),
            readback: vrm_gpu::buffer(
                device,
                "livliv vrm readback",
                Self::row(width) * u64::from(height),
                wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ),
        }
    }

    fn row(width: u32) -> u64 {
        u64::from(width * 4).div_ceil(256) * 256
    }

    #[allow(clippy::too_many_arguments)]
    pub fn shot(
        &self,
        gpu: &VrmGpu,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        asset: &VrmAsset,
        pose: &VrmPose,
        cam_frame: &Frame,
        model: &mut ViewModel,
    ) -> Vec<u8> {
        let view = |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (color, depth, resolved) = (view(&self.color), view(&self.depth), view(&self.resolved));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("livliv vrm shot") });
        draw(
            gpu,
            device,
            queue,
            self.format,
            asset,
            pose,
            cam_frame,
            model,
            &mut encoder,
            Some(&resolved),
            &color,
            &depth,
            (self.width, self.height),
        );
        encoder.copy_texture_to_buffer(
            self.resolved.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(Self::row(self.width) as u32),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d { width: self.width, height: self.height, depth_or_array_layers: 1 },
        );
        queue.submit(Some(encoder.finish()));
        let readback = self.readback.slice(..);
        readback.map_async(wgpu::MapMode::Read, |_| ());
        device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None }).expect("the frame is drawn");
        let row = (self.width * 4) as usize;
        let pixels: Vec<u8> = {
            let data = readback.get_mapped_range();
            data.chunks(Self::row(self.width) as usize).flat_map(|r| r[..row].iter().copied()).collect()
        };
        self.readback.unmap();
        pixels
    }
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;
    use std::collections::BTreeMap;

    use super::*;
    use crate::vrm::{Vrm, VrmCamera, VrmFit};

    fn gpu() -> (wgpu::Device, wgpu::Queue) {
        block_on(async {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                })
                .await
                .expect("a GPU");
            adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("livliv vrm test"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    experimental_features: Default::default(),
                    memory_hints: Default::default(),
                    trace: wgpu::Trace::Off,
                })
                .await
                .expect("a device")
        })
    }

    fn golden(case: &str) -> (u32, u32, Vec<u8>, serde_json::Value) {
        let golden: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("tests/golden/{case}.json")).unwrap()).unwrap();
        let png = crate::glb::base64(golden["shot"].as_str().unwrap().split_once(',').expect("a data URI").1).expect("base64");
        let image = image::load_from_memory(&png).expect("a PNG").to_rgba8();
        let pixels = image
            .pixels()
            .flat_map(|p| (0..3).map(move |k| ((u32::from(p.0[k]) * u32::from(p.0[3]) + 127) / 255) as u8).chain([p.0[3]]))
            .collect();
        (image.width(), image.height(), pixels, golden)
    }

    fn pose_from_golden(want: &serde_json::Value) -> (crate::params::Params, BTreeMap<String, f64>, (f64, f64, f64)) {
        let mut params = crate::params::Params::default();
        for (key, value) in want["pose"]["params"].as_object().into_iter().flatten() {
            params.set(key, value.as_f64().unwrap_or(0.0));
        }
        let expr = want["pose"]["expr"]
            .as_object()
            .map(|expr| expr.iter().map(|(key, value)| (key.clone(), value.as_f64().unwrap_or(0.0))).collect())
            .unwrap_or_default();
        let move_ = (
            want["pose"]["move"]["x"].as_f64().unwrap_or(0.0),
            want["pose"]["move"]["y"].as_f64().unwrap_or(0.0),
            want["pose"]["move"]["s"].as_f64().unwrap_or(1.0),
        );
        (params, expr, move_)
    }

    fn straight(pixel: &[u8]) -> [u8; 3] {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            return [0; 3];
        }
        let mut colour = [0u8; 3];
        for (k, channel) in colour.iter_mut().enumerate() {
            *channel = ((u32::from(pixel[k]) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
        colour
    }

    #[test]
    fn what_the_web_player_draws() {
        let (device, queue) = gpu();
        let vgpu = VrmGpu::new(&device, &queue);
        let screen = Offscreen::new(&device, wgpu::TextureFormat::Rgba8Unorm, (120, 180));
        for (fixture, case) in [
            ("tiny1.vrm", "vrm1"),
            ("tiny0.vrm", "vrm0"),
            ("tiny1-mtoon.vrm", "vrm1-mtoon"),
            ("tiny0-mtoon.vrm", "vrm0-mtoon"),
            ("tiny1-drive.vrm", "vrm1-drive"),
            ("tiny0-drive.vrm", "vrm0-drive"),
            ("tiny1-outline.vrm", "vrm1-outline"),
            ("tiny0-outline.vrm", "vrm0-outline"),
            ("tiny1-blend.vrm", "vrm1-blend"),
            ("tiny0-blend.vrm", "vrm0-blend"),
            ("tiny1-mask.vrm", "vrm1-mask"),
            ("tiny0-mask.vrm", "vrm0-mask"),
            ("tiny1-unlit.vrm", "vrm1-unlit"),
            ("tiny0-unlit.vrm", "vrm0-unlit"),
            ("tiny1-skin.vrm", "vrm1-skin"),
            ("tiny0-skin.vrm", "vrm0-skin"),
            ("tiny1-tex.vrm", "vrm1-tex"),
            ("tiny0-tex.vrm", "vrm0-tex"),
            ("tiny1-mtoon.vrm", "vrm1-spring"),
            ("tiny0-mtoon.vrm", "vrm0-spring"),
        ] {
            let (width, height, want, golden) = golden(case);
            let (params, expr, moved) = pose_from_golden(&golden);
            let dt = golden["dt"].as_f64().unwrap_or(0.0);
            let mut vrm = Vrm::load(&[(fixture.to_owned(), std::fs::read(format!("tests/golden/vrm/{fixture}")).unwrap())]).expect("it loads");
            vrm.pose.update(&vrm.asset, &params, &expr, moved, None, VrmFit::Bust, dt);
            let cam_frame = vrm.asset.framing.frame_for(VrmFit::Bust, VrmCamera::default(), f64::from(width) / f64::from(height), vrm.pose.root_follow_xz);
            let mut model = prepare_view(&vgpu, &device, &queue, &vrm.asset);
            let got = screen.shot(&vgpu, &device, &queue, &vrm.asset, &vrm.pose, &cam_frame, &mut model);
            assert_eq!((width, height), (120, 180), "{case}");
            let (mut colour, mut coverage) = (0u8, 0);
            let see_through = case.ends_with("blend") || case.ends_with("mask");
            let inside = |pixels: &[u8], x: usize, y: usize| {
                let at = |x: usize, y: usize| pixels[(y * width as usize + x) * 4 + 3];
                let full = |a: u8| if see_through { a > 0 } else { a == 255 };
                x > 0 && y > 0 && x + 1 < width as usize && y + 1 < height as usize && (0..3).all(|dy| (0..3).all(|dx| full(at(x + dx - 1, y + dy - 1))))
            };
            for (i, (g, w)) in got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0.iter()).enumerate() {
                if inside(&got, i % width as usize, i / width as usize) && inside(&want, i % width as usize, i / width as usize) {
                    colour = colour.max(straight(g).iter().zip(straight(w).iter()).map(|(a, b)| a.abs_diff(*b)).max().unwrap());
                }
                coverage += usize::from(g[3].abs_diff(w[3]) > 1);
            }
            println!("{case}: colour within {colour}/255, coverage differs at {coverage} pixels");
            assert!(colour <= 32, "{case}: the colour is off by {colour}");
            assert!(coverage <= 120, "{case}: the coverage is off at {coverage} pixels");
        }
    }

    #[test]
    fn real_vrm_smoke_expressions_walk_vrma_and_shared_upload() {
        let shino = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/vrm/sendagaya_shino.vrm");
        let vrma_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/vrma/demo_greeting.vrma");
        let (device, queue) = gpu();
        let vgpu = VrmGpu::new(&device, &queue);
        let screen = Offscreen::new(&device, wgpu::TextureFormat::Rgba8Unorm, (320, 480));
        let bytes = std::fs::read(&shino).expect("read sendagaya_shino.vrm");
        let mut vrm = Vrm::load(&[("sendagaya_shino.vrm".into(), bytes)]).expect("load");
        let mut model1 = prepare_view(&vgpu, &device, &queue, &vrm.asset);
        // Second view on the same device must share the exact same UploadedAsset (and CPU pictures are already freed).
        let model2 = prepare_view(&vgpu, &device, &queue, &vrm.asset);
        assert!(Arc::ptr_eq(&model1.asset, &model2.asset), "views on the same device must share UploadedAsset");
        assert!(vrm.asset.pictures.lock().unwrap().is_empty(), "CPU decoded pictures should be freed after GPU upload");

        // 1. Expression deformation (bust view)
        let bust = vrm.asset.framing.frame_for(VrmFit::Bust, VrmCamera::default(), 320.0 / 480.0, None);
        for _ in 0..10 {
            vrm.pose.update(&vrm.asset, &crate::params::Params::default(), &BTreeMap::new(), (0.0, 0.0, 1.0), None, VrmFit::Bust, 1.0 / 60.0);
        }
        let neutral = screen.shot(&vgpu, &device, &queue, &vrm.asset, &vrm.pose, &bust, &mut model1);
        let mut happy_expr = BTreeMap::new();
        happy_expr.insert("happy".into(), 1.0);
        vrm.pose.update(&vrm.asset, &crate::params::Params::default(), &happy_expr, (0.0, 0.0, 1.0), None, VrmFit::Bust, 1.0 / 60.0);
        let happy = screen.shot(&vgpu, &device, &queue, &vrm.asset, &vrm.pose, &bust, &mut model1);
        let expr_diff = neutral
            .as_chunks::<4>()
            .0
            .iter()
            .zip(happy.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 12 || a[1].abs_diff(b[1]) > 12 || a[2].abs_diff(b[2]) > 12)
            .count();
        assert!(expr_diff > 500, "happy expression barely changed rendered face: only {expr_diff} pixels differed");

        // 2. Full-body walk stride motion
        let full = vrm.asset.framing.frame_for(VrmFit::Full, VrmCamera::default(), 320.0 / 480.0, None);
        let walk_a = crate::vrm_anim::BuiltInMotion::Walk.sample(0.15, vrm.asset.framing.hips_y);
        vrm.pose.update(&vrm.asset, &crate::params::Params::default(), &BTreeMap::new(), (0.0, 0.0, 1.0), Some(&walk_a), VrmFit::Full, 1.0 / 60.0);
        let shot_a = screen.shot(&vgpu, &device, &queue, &vrm.asset, &vrm.pose, &full, &mut model1);
        let walk_b = crate::vrm_anim::BuiltInMotion::Walk.sample(0.42, vrm.asset.framing.hips_y);
        vrm.pose.update(&vrm.asset, &crate::params::Params::default(), &BTreeMap::new(), (0.0, 0.0, 1.0), Some(&walk_b), VrmFit::Full, 1.0 / 60.0);
        let shot_b = screen.shot(&vgpu, &device, &queue, &vrm.asset, &vrm.pose, &full, &mut model1);
        let walk_diff = shot_a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(shot_b.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a[3].abs_diff(b[3]) > 20 || a[0].abs_diff(b[0]) > 20)
            .count();
        assert!(walk_diff > 200, "walk stride barely moved on screen ({walk_diff} pixels)");

        // 3. VRMA playback
        let vrma = crate::vrm_anim::VrmaClip::load(&std::fs::read(&vrma_path).expect("demo_greeting.vrma"), "demo_greeting.vrma").expect("vrma");
        let vrma_sample = vrma.sample(0.75, vrm.asset.framing.hips_y);
        vrm.pose.update(&vrm.asset, &crate::params::Params::default(), &BTreeMap::new(), (0.0, 0.0, 1.0), Some(&vrma_sample), VrmFit::Full, 1.0 / 60.0);
        let shot_vrma = screen.shot(&vgpu, &device, &queue, &vrm.asset, &vrm.pose, &full, &mut model1);
        let non_zero = shot_vrma.as_chunks::<4>().0.iter().filter(|px| px[3] > 0).count();
        assert!(non_zero > 2000, "vrma frame rendered too few pixels ({non_zero})");
    }
}
