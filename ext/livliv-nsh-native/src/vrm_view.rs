//! The GPU view's renderer for a VRM: `gpuView("livliv-nsh-native/vrm")` draws
//! the body its `handle` prop names. Pipelines and static mesh/texture uploads
//! are shared per `wgpu::Device`; each view keeps its own camera framing,
//! dynamic uniform buffers, and MSAA render targets.

use std::{sync::Arc, time::Instant};

use nsh_core::JsonValue;
use nsh_gpu::{GpuFrame, GpuRenderer, wgpu};

use crate::{
    vrm_body::{self, Body},
    vrm_draw::{self, ViewModel},
    vrm_gpu::{self, VrmGpu},
};

/// A view's renderer: made per view, with the body it shows given by its `handle` prop.
pub struct VrmView {
    body: Option<Arc<Body>>,
    gpu: Option<Arc<VrmGpu>>,
    /// Per-view dynamic buffers referencing the shared `UploadedAsset`, paired with body revision.
    model: Option<(u64, ViewModel)>,
    /// What the last frame was drawn into, and the size it was drawn at.
    target: Option<Target>,
    /// Whether `body` counts this view among its `views`.
    bound: bool,
}

/// A frame's colour and depth: the colour antialiased, both the size of the view, with cached TextureViews.
struct Target {
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
}

impl Target {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, width: u32, height: u32) -> Self {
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
        let color = texture("livliv vrm colour", format, vrm_gpu::SAMPLES, usage);
        let depth = texture("livliv vrm depth", vrm_gpu::DEPTH, vrm_gpu::SAMPLES, usage);
        Self {
            format,
            width,
            height,
            color_view: color.create_view(&wgpu::TextureViewDescriptor::default()),
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
        }
    }
}

impl VrmView {
    /// A view with no body yet.
    pub fn new() -> Self {
        Self { body: None, gpu: None, model: None, target: None, bound: false }
    }

    /// Lets go of the body the view was bound to, if it still holds one.
    fn unbind(&mut self) {
        if self.bound {
            self.bound = false;
            if let Some(body) = &self.body {
                body.release_view();
            }
        }
    }
}

impl Drop for VrmView {
    fn drop(&mut self) {
        self.unbind();
    }
}

impl GpuRenderer for VrmView {
    /// `handle`: the body the view draws (`VrmBody.id`).
    fn set_prop(&mut self, name: &str, value: Option<&JsonValue>) {
        if name != "handle" {
            return;
        }
        let next = value.and_then(JsonValue::as_f64).and_then(|id| vrm_body::get(id as u32));
        let same = match (&self.body, &next) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.unbind();
            self.body = next.clone();
            self.gpu = None;
            self.model = None;
            if let Some(body) = next {
                self.bound = true;
                body.bind_view();
            }
        }
    }

    /// While the body runs, its expressions and idle keep moving: a frame per display frame.
    fn animating(&self) -> bool {
        self.body.as_ref().is_some_and(|body| body.playing())
    }

    fn render(&mut self, frame: &mut GpuFrame<'_>) {
        let (device, queue) = (frame.device().clone(), frame.queue().clone());
        let (width, height) = (frame.width(), frame.height());
        let format = frame.format();
        let Some(body) = self.body.clone() else { return };
        if width == 0 || height == 0 {
            return;
        }
        let gpu = self.gpu.get_or_insert_with(|| body.shared_gpu(&device, &queue)).clone();
        let target = self.target.get_or_insert_with(|| Target::new(&device, format, width, height));
        if target.format != format || target.width != width || target.height != height {
            *target = Target::new(&device, format, width, height);
        }
        let view_target = frame.target().clone();

        // Advance simulation & pose ONCE per display vsync across all views.
        let Some(snap) = body.step_at(Instant::now()) else {
            self.model = None;
            return;
        };

        // Upload/share static GPU asset outside any `Body` lock.
        if self.model.as_ref().is_none_or(|(at, _)| *at != snap.revision) {
            self.model = Some((snap.revision, vrm_draw::prepare_view(&gpu, &device, &queue, &snap.asset)));
        }
        let (_, view_model) = self.model.as_mut().expect("prepared above");

        // Compute per-view camera framing on the stack so views never clobber each other's aspect.
        let aspect = f64::from(width) / f64::from(height);
        let cam_frame = snap.asset.framing.frame_for(snap.fit, snap.camera, aspect, snap.root_follow_xz);

        let encoder = frame.encoder();
        let draw_started = Instant::now();
        let drawn = body.with_pose_at(snap.revision, |pose| {
            vrm_draw::draw(
                &gpu,
                &device,
                &queue,
                format,
                &snap.asset,
                pose,
                &cam_frame,
                view_model,
                encoder,
                Some(&view_target),
                &target.color_view,
                &target.depth_view,
                (width, height),
            );
            draw_started.elapsed().as_micros() as u64
        });
        match drawn {
            Some(us) => body.record_frame(us),
            None => self.model = None,
        }
    }
}
