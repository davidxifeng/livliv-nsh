//! What TS's `VrmBody` is: a VRM character loaded in Rust (`vrm`), driven by
//! the same idle motion, short actions, expressions, and voice lip-sync as
//! `Player`. The GPU view named `livliv-nsh-native/vrm` draws it; its `handle`
//! prop is a body's `id`.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::Instant,
};

use nsh_core::JsonValue;
use nsh_core::prelude::*;
use nsh_gpu::wgpu;

use crate::{
    FileEntry, ParamsIn, ParamsOut,
    actions::ActionPlayer,
    glb::Refused,
    idle::LivelyIdle,
    params::{Params, clamp_params},
    voice::{Mouth, Voice},
    vrm::{VrmAsset, VrmCamera, VrmFit, ZOOM_MAX, ZOOM_MIN},
    vrm_anim::{MotionPlayer, MotionRootMode, MotionSample, MotionStep, VrmMotionInfo, VrmMotionState, VrmaClip},
    vrm_gpu::VrmGpu,
    vrm_meta::{Expression, VrmTerms},
    vrm_pose::VrmPose,
};

/// The names the player shows a preset feeling by (`LABELS`): English, Chinese in both scripts, Japanese.
const LABELS: [(&str, [&str; 4]); 5] = [
    ("happy", ["Happy", "开心", "開心", "喜び"]),
    ("angry", ["Angry", "生气", "生氣", "怒り"]),
    ("sad", ["Sad", "难过", "難過", "悲しい"]),
    ("relaxed", ["Relaxed", "放松", "放鬆", "リラックス"]),
    ("surprised", ["Surprised", "惊讶", "驚訝", "驚き"]),
];

/// The languages those names are in.
const LANGUAGES: [&str; 4] = ["en", "zh", "zh-Hant", "ja"];

/// An expression a body can show (`BodyExpression`): the id it goes by here, its label, and its names by
/// language where the player has them.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct BodyExpression {
    /// The id the page sets it by.
    pub id: String,
    /// The name to show.
    pub label: String,
    /// Its names by language (BCP 47 tag -> name).
    pub labels: Option<JsonValue>,
}

/// What a VRM says of itself, as `loadFiles` resolves with it (`BodyInfo`).
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct VrmInfo {
    /// The character's name.
    pub name: String,
    /// The expressions it can show.
    pub expressions: Vec<BodyExpression>,
    /// Its author and terms, where it states them.
    pub meta: Option<VrmTerms>,
}

/// One step in a full-body motion choreography sequence (`playMotionSequence`).
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct VrmMotionStepIn {
    pub id: String,
    pub duration: Option<f64>,
    pub repeat: Option<u32>,
    pub blend: Option<f64>,
    pub speed: Option<f64>,
}

/// Snapshot returned by `Body::step_at` so each `VrmView` can prepare GPU resources lock-free
/// and compute its own per-view camera `Frame`.
pub struct StepSnapshot {
    pub revision: u64,
    pub asset: Arc<VrmAsset>,
    pub fit: VrmFit,
    pub camera: VrmCamera,
    pub root_follow_xz: Option<(f64, f64)>,
    #[cfg(test)]
    pub dt: f64,
    #[cfg(test)]
    pub posed: bool,
}

struct LoadedVrm {
    asset: Arc<VrmAsset>,
    pose: VrmPose,
}

struct BodyState {
    revision: u64,
    vrm: Option<LoadedVrm>,
    base_params: Params,
    last_params: Params,
    idle: LivelyIdle,
    idle_enabled: bool,
    actions: ActionPlayer,
    time: f64,
    target: BTreeMap<String, f64>,
    shown: BTreeMap<String, f64>,
    smile_chosen: f64,
    external_mouth: Option<(f32, f32)>,
    motion: MotionPlayer,
    fit: VrmFit,
    camera: VrmCamera,
    hips_y: f64,
    last_step: Option<Instant>,
    /// True whenever parameters/expressions/motions/vrm changed and `VrmPose` needs re-evaluation.
    dirty: bool,
}

impl BodyState {
    fn new() -> Self {
        Self {
            revision: 0,
            vrm: None,
            base_params: Params::default(),
            last_params: Params::default(),
            idle: LivelyIdle::new(7.0),
            idle_enabled: true,
            actions: ActionPlayer::new(),
            time: 0.0,
            target: BTreeMap::new(),
            shown: BTreeMap::new(),
            smile_chosen: 0.0,
            external_mouth: None,
            motion: MotionPlayer::new(),
            fit: VrmFit::Bust,
            camera: VrmCamera::default(),
            hips_y: 0.9,
            last_step: None,
            dirty: true,
        }
    }
}

/// One loaded VRM, shared with every view that draws it.
pub struct Body {
    state: Mutex<BodyState>,
    voice: Mutex<Option<Arc<Voice>>>,
    /// Shared GPU pipelines/samplers/mipmaps across all views rendering this body.
    gpu: Mutex<Option<Arc<VrmGpu>>>,
    playing: AtomicBool,
    frames: AtomicU64,
    render_us: AtomicU64,
    render_frames: AtomicU64,
    views: AtomicU32,
}

impl Body {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(BodyState::new()),
            voice: Mutex::new(None),
            gpu: Mutex::new(None),
            playing: AtomicBool::new(true),
            frames: AtomicU64::new(0),
            render_us: AtomicU64::new(0),
            render_frames: AtomicU64::new(0),
            views: AtomicU32::new(0),
        }
    }

    /// Returns the shared `Arc<VrmGpu>` for all views attached to this body, creating it once.
    pub fn shared_gpu(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Arc<VrmGpu> {
        let mut guard = self.gpu.lock().unwrap_or_else(|e| e.into_inner());
        guard.get_or_insert_with(|| Arc::new(VrmGpu::new(device, queue))).clone()
    }

    fn state(&self) -> MutexGuard<'_, BodyState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn voice(&self) -> MutexGuard<'_, Option<Arc<Voice>>> {
        self.voice.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Borrows the current `VrmPose` if `revision` still matches the loaded VRM.
    pub fn with_pose_at<R>(&self, revision: u64, draw: impl FnOnce(&VrmPose) -> R) -> Option<R> {
        let guard = self.state();
        if guard.revision != revision {
            return None;
        }
        guard.vrm.as_ref().map(|loaded| draw(&loaded.pose))
    }

    /// Loads a new `VrmAsset`, resetting transient expressions/actions/voice while keeping
    /// idle/framing/camera/motion preferences.
    fn set(&self, asset: Arc<VrmAsset>) {
        let hips_y = asset.framing.hips_y;
        let pose = VrmPose::new(&asset);
        *self.voice() = None;
        let mut s = self.state();
        let rev = s.revision.wrapping_add(1);
        let idle_enabled = s.idle_enabled;
        let fit = s.fit;
        let camera = s.camera;
        let motion = std::mem::take(&mut s.motion);
        *s = BodyState::new();
        s.revision = rev;
        s.vrm = Some(LoadedVrm { asset, pose });
        s.idle_enabled = idle_enabled;
        s.fit = fit;
        s.camera = camera;
        s.motion = motion;
        s.hips_y = hips_y;
        s.dirty = true;
    }

    /// Clears the loaded VRM, stopping and dropping any active voice, motion player, and GPU cache.
    fn clear(&self) {
        *self.voice() = None;
        *self.gpu.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let mut s = self.state();
        s.revision = s.revision.wrapping_add(1);
        s.vrm = None;
        s.motion = MotionPlayer::new();
        s.target.clear();
        s.shown.clear();
        s.last_step = None;
        s.dirty = false;
    }

    /// Expressions the loaded VRM supports, by id (`"smile"` is always available via the smile param).
    pub fn expressions(&self) -> Vec<String> {
        let s = self.state();
        let Some(loaded) = s.vrm.as_ref() else {
            return Vec::new();
        };
        let mut out = vec!["smile".to_string()];
        for e in &loaded.asset.expressions {
            if e.id != "smile" {
                out.push(e.id.clone());
            }
        }
        out
    }

    /// Sets some pose and face parameters (`setParams`), each clamped to its range.
    pub fn set_params(&self, values: ParamsIn) {
        let mut s = self.state();
        values.apply(&mut s.base_params);
        s.last_params = s.base_params;
        s.dirty = true;
    }

    /// The pose and face parameters as they are now (`params`).
    pub fn params(&self) -> ParamsOut {
        ParamsOut::from(&self.state().last_params)
    }

    /// Shows an expression (`setExpression`), easing over from the one before; `None` goes back to neutral.
    /// Returns `false` when no VRM is loaded (for any `Some(id)`) or when the file lacks `id`.
    pub fn set_expression(&self, id: Option<String>, weight: f64) -> bool {
        let weight = weight.clamp(0.0, 1.0);
        let mut s = self.state();
        let Some(id) = id else {
            s.target.clear();
            s.smile_chosen = 0.0;
            s.dirty = true;
            return true;
        };
        let Some(loaded) = s.vrm.as_ref() else {
            return false;
        };
        if id == "smile" {
            s.target.clear();
            s.smile_chosen = weight;
            s.dirty = true;
            return true;
        }
        if !loaded.asset.supports_expression(&id) {
            return false;
        }
        s.target.clear();
        s.smile_chosen = 0.0;
        s.target.insert(id, weight);
        s.dirty = true;
        true
    }

    /// Enables or disables automatic idle motion (breathing, blinking, swaying, glancing).
    pub fn set_idle(&self, on: bool) {
        let mut s = self.state();
        s.idle_enabled = on;
        s.dirty = true;
    }

    /// Whether automatic idle motion is enabled.
    pub fn idle_enabled(&self) -> bool {
        self.state().idle_enabled
    }

    /// Plays a short gesture (`"nod"`, `"shake"`, `"tilt"`, `"hop"`, `"shy"`).
    pub fn act(&self, id: &str, strength: f64) {
        let mut s = self.state();
        s.actions.play(id, strength);
        s.dirty = true;
    }

    /// Dozes (eyes closed, head down, slow breath) or wakes (`setAway`).
    pub fn set_away(&self, on: bool) {
        let mut s = self.state();
        s.actions.set_away(on, false);
        s.dirty = true;
    }

    /// Looks toward `x`/`y` (-1..1, y up), or `None` to release gaze.
    pub fn look_at(&self, x: Option<f64>, y: f64) {
        let mut s = self.state();
        s.dirty = true;
        let Some(x) = x else {
            s.idle.pointer.on = false;
            s.idle.pointer.keep = Some(false);
            s.idle.look = [0.0, 0.0];
            return;
        };
        let (x, y) = (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0));
        s.idle.pointer.x = (x + 1.0) / 2.0;
        s.idle.pointer.y = (1.0 - y) / 2.0;
        s.idle.pointer.on = true;
        s.idle.pointer.keep = Some(true);
        s.idle.look = [x, y];
    }

    /// Triggers an immediate blink (with idle enabled).
    pub fn blink(&self) {
        let mut s = self.state();
        s.idle.next_blink = s.idle.next_blink.min(s.time);
        s.dirty = true;
    }

    /// Attaches or clears an active voice/lip-sync clip.
    pub fn set_voice(&self, voice: Option<Arc<Voice>>) {
        *self.voice() = voice;
        self.state().dirty = true;
    }

    /// Whether a voice/lip-sync clip is currently active.
    pub fn speaking(&self) -> bool {
        self.voice().as_ref().is_some_and(|v| v.mouth().playing)
    }

    /// Sets an external mouth override `(open, vowel)` for host-driven lip-sync.
    pub fn set_external_mouth(&self, open: f32, vowel: f32) {
        let mut s = self.state();
        s.external_mouth = Some((open.clamp(0.0, 1.0), vowel.clamp(-1.0, 1.0)));
        s.dirty = true;
    }

    /// Clears the external mouth override.
    pub fn clear_external_mouth(&self) {
        let mut s = self.state();
        s.external_mouth = None;
        s.dirty = true;
    }

    /// Runs the animation (`play`); a paused body is drawn where it is.
    pub fn play(&self) {
        self.playing.store(true, Ordering::SeqCst);
    }

    /// Stops it where it is (`pause`).
    pub fn pause(&self) {
        self.playing.store(false, Ordering::SeqCst);
    }

    /// Whether it is running (`playing`).
    pub fn playing(&self) -> bool {
        self.playing.load(Ordering::SeqCst)
    }

    /// Advances simulation and evaluates `VrmPose` ONCE per display vsync (`>= 4ms` or dirty)
    /// across all views, returning a view-independent snapshot for rendering.
    /// Always reaps finished voice handles even when no VRM is currently loaded.
    pub fn step_at(&self, now: Instant) -> Option<StepSnapshot> {
        let voice_mouth = self.poll_voice_mouth();
        let mut s = self.state();
        s.vrm.as_ref()?;

        let playing = self.playing.load(Ordering::SeqCst);
        let dt = if !playing {
            s.last_step = None;
            0.0
        } else if let Some(prev) = s.last_step {
            let elapsed = now.saturating_duration_since(prev).as_secs_f64();
            if elapsed < 0.004 {
                // Second view rendering within the same display vsync (e.g. Desktop Pet + Studio):
                // reuse the pose already computed this tick.
                0.0
            } else {
                s.last_step = Some(now);
                elapsed.min(0.1)
            }
        } else {
            s.last_step = Some(now);
            0.0
        };

        let should_pose = dt > 0.0 || s.dirty || voice_mouth.playing;
        if should_pose {
            step_and_pose(&mut s, dt, playing, voice_mouth);
            s.dirty = false;
        }
        let loaded = s.vrm.as_ref().expect("checked");
        Some(StepSnapshot {
            revision: s.revision,
            asset: loaded.asset.clone(),
            fit: s.fit,
            camera: s.camera,
            root_follow_xz: loaded.pose.root_follow_xz,
            #[cfg(test)]
            dt,
            #[cfg(test)]
            posed: should_pose,
        })
    }

    #[cfg(test)]
    pub fn step_dt(&self, dt: f64) -> Option<StepSnapshot> {
        let voice_mouth = self.poll_voice_mouth();
        let mut s = self.state();
        s.vrm.as_ref()?;
        let dt = dt.clamp(0.0, 0.1);
        let playing = self.playing.load(Ordering::SeqCst);
        step_and_pose(&mut s, dt, playing, voice_mouth);
        s.dirty = false;
        let loaded = s.vrm.as_ref().expect("checked");
        Some(StepSnapshot {
            revision: s.revision,
            asset: loaded.asset.clone(),
            fit: s.fit,
            camera: s.camera,
            root_follow_xz: loaded.pose.root_follow_xz,
            dt,
            posed: true,
        })
    }

    fn poll_voice_mouth(&self) -> Mouth {
        let mut voice_guard = self.voice();
        let m = voice_guard.as_ref().map(|v| v.mouth()).unwrap_or_default();
        if !m.playing && voice_guard.is_some() {
            *voice_guard = None;
        }
        m
    }

    pub fn add_vrma(&self, clip: VrmaClip, play_now: bool) -> VrmMotionInfo {
        let mut s = self.state();
        s.dirty = true;
        s.motion.add_vrma(clip, play_now)
    }

    pub fn remove_vrma(&self, id: &str) -> bool {
        let mut s = self.state();
        let removed = s.motion.remove_vrma(id);
        if removed {
            s.dirty = true;
        }
        removed
    }

    pub fn vrma_list(&self) -> Vec<VrmMotionInfo> {
        self.state().motion.vrma_list()
    }

    pub fn play_motion_sequence(&self, steps: Vec<VrmMotionStepIn>, loop_sequence: bool) -> bool {
        let mut s = self.state();
        let mut resolved = Vec::with_capacity(steps.len());
        for step in steps {
            let Some(motion) = s.motion.resolve_motion(&step.id) else {
                return false;
            };
            resolved.push(MotionStep {
                motion,
                duration: step.duration.filter(|v| v.is_finite() && *v > 0.0),
                repeat: step.repeat.unwrap_or(1),
                blend: step.blend.filter(|v| v.is_finite()).unwrap_or(0.25),
                speed: step.speed.filter(|v| v.is_finite()).unwrap_or(1.0),
            });
        }
        let ok = s.motion.play_sequence(resolved, loop_sequence);
        if ok {
            s.dirty = true;
        }
        ok
    }

    pub fn motion_state(&self) -> VrmMotionState {
        self.state().motion.state()
    }

    pub fn set_motion_root_mode(&self, mode: &str) {
        let mut s = self.state();
        s.motion.root_mode = MotionRootMode::from_str(mode);
        s.dirty = true;
    }

    pub fn set_motion(&self, id: Option<&str>) -> bool {
        let mut s = self.state();
        let ok = s.motion.set_motion(id);
        if ok {
            s.dirty = true;
        }
        ok
    }

    pub fn stop_motion(&self) {
        let mut s = self.state();
        s.motion.stop();
        s.dirty = true;
    }

    pub fn active_motion(&self) -> Option<String> {
        self.state().motion.active_id().map(str::to_string)
    }

    pub fn set_motion_speed(&self, speed: f64) {
        let speed = if speed.is_finite() { speed.clamp(0.0, 4.0) } else { 1.0 };
        self.state().motion.speed = speed;
    }

    pub fn set_fit(&self, mode: &str) {
        let fit = match mode {
            "full" | "whole" => VrmFit::Full,
            "face" | "head" => VrmFit::Face,
            _ => VrmFit::Bust,
        };
        let mut s = self.state();
        s.fit = fit;
        s.dirty = true;
    }

    pub fn fit_mode(&self) -> String {
        match self.state().fit {
            VrmFit::Bust => "bust",
            VrmFit::Full => "full",
            VrmFit::Face => "face",
        }
        .to_string()
    }

    pub fn set_camera(&self, yaw: f64, pitch: f64, zoom: f64, y_offset: Option<f64>) {
        let mut s = self.state();
        if yaw.is_finite() {
            s.camera.yaw = yaw.rem_euclid(360.0);
            if s.camera.yaw > 180.0 {
                s.camera.yaw -= 360.0;
            }
        }
        if pitch.is_finite() {
            s.camera.pitch = pitch.clamp(-60.0, 60.0);
        }
        if zoom.is_finite() {
            s.camera.zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        }
        if let Some(y) = y_offset.filter(|v| v.is_finite()) {
            s.camera.y_offset = y.clamp(-1.0, 1.0);
        }
    }

    pub fn reset_camera(&self) {
        self.state().camera = VrmCamera::default();
    }

    /// A view finished drawing a frame of this body, in `render_us` microseconds of render time.
    pub fn record_frame(&self, render_us: u64) {
        self.frames.fetch_add(1, Ordering::Relaxed);
        self.render_us.fetch_add(render_us, Ordering::Relaxed);
        self.render_frames.fetch_add(1, Ordering::Relaxed);
    }

    /// A view began drawing this body.
    pub fn bind_view(&self) {
        self.views.fetch_add(1, Ordering::Relaxed);
    }

    /// A view stopped drawing this body.
    pub fn release_view(&self) {
        self.views.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The ids of the bodies, so a view can be given the one it draws.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// The loaded bodies, by the id a view's `handle` prop takes.
static BODIES: Mutex<BTreeMap<u32, Arc<Body>>> = Mutex::new(BTreeMap::new());

/// The body a view's `handle` prop names, while it is there.
pub fn get(id: u32) -> Option<Arc<Body>> {
    BODIES.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned()
}

/// Frame statistics for the body with `id`.
pub fn stats(id: u32) -> crate::FrameStats {
    let Some(body) = get(id) else { return crate::FrameStats::default() };
    let frames = body.frames.load(Ordering::Relaxed);
    let count = body.render_frames.load(Ordering::Relaxed);
    let us = body.render_us.load(Ordering::Relaxed);
    crate::FrameStats {
        frames: frames as f64,
        render_avg_ms: if count > 0 { us as f64 / count as f64 / 1000.0 } else { 0.0 },
        views: body.views.load(Ordering::Relaxed),
        ..Default::default()
    }
}

/// A VRM character: its file loaded here, drawn by the GPU view named `livliv-nsh-native/vrm` (whose
/// `handle` prop is this body's `id`).
#[class]
pub struct VrmBody {
    id: u32,
    body: Arc<Body>,
}

#[class]
impl VrmBody {
    /// A body with no file loaded yet.
    pub fn new() -> Self {
        let body = Arc::new(Body::new());
        let id = NEXT.fetch_add(1, Ordering::SeqCst) as u32;
        BODIES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, body.clone());
        Self { id, body }
    }

    /// What a GPU view's `handle` prop takes: the body it draws.
    #[getter]
    pub fn id(&self) -> f64 {
        f64::from(self.id)
    }

    /// Frame statistics for this VRM body (`vrm.stats`).
    #[getter]
    pub fn stats(&self) -> crate::FrameStats {
        stats(self.id)
    }

    /// Loads a VRM from its files (`loadFiles`), by their path in the package.
    pub async fn load_files(this: Instance<Self>, files: Vec<FileEntry>) -> Result<VrmInfo, String> {
        let files: Vec<(String, Vec<u8>)> = files.into_iter().map(|entry| (entry.path, entry.bytes)).collect();
        Self::take(this, files).await
    }

    /// Loads the VRM file at `path` (`loadFile`), checked against `capabilities.fs.read`.
    pub async fn load_file(this: Instance<Self>, path: String, sys: System) -> Result<VrmInfo, JsError> {
        let real = sys.readable_file(&path)?;
        let display = path.clone();
        let bytes = blocking(move || std::fs::read(&real))
            .await
            .map_err(|e| JsError::Error(format!("the read was dropped: {e}")))?
            .map_err(|e| JsError::Error(format!("LivLiv: {display} {e}")))?;
        Self::take(this, vec![(path, bytes)]).await.map_err(JsError::Error)
    }

    async fn take(this: Instance<Self>, files: Vec<(String, Vec<u8>)>) -> Result<VrmInfo, String> {
        let asset = blocking(move || VrmAsset::load(&files))
            .await
            .map_err(|e| format!("the load was dropped: {e}"))?
            .map_err(|refused: Refused| refused.message)?;
        let info = VrmInfo {
            name: asset.name.clone(),
            expressions: asset.expressions.iter().map(expression).collect(),
            meta: asset.terms.clone(),
        };
        this.with(|body| body.body.set(asset));
        Ok(info)
    }

    /// The expression ids supported by the currently loaded VRM (`"smile"` plus preset/custom feelings).
    #[getter]
    pub fn expressions(&self) -> Vec<String> {
        self.body.expressions()
    }

    /// Sets some pose and face parameters (`setParams`): the ones given, each clamped to its range.
    pub fn set_params(this: Instance<Self>, values: ParamsIn) {
        this.with(|body| body.body.set_params(values));
    }

    /// The pose and face parameters as they are now (`params`).
    #[getter]
    pub fn params(&self) -> ParamsOut {
        self.body.params()
    }

    /// Shows an expression (`setExpression`), easing over from the one before; `None` goes back to neutral.
    /// Returns `false` when no VRM is loaded or when the file lacks `id`.
    pub fn set_expression(this: Instance<Self>, id: Option<String>, weight: f64) -> bool {
        this.with(|body| body.body.set_expression(id, weight))
    }

    /// Enables or disables automatic idle motion (breathing, blinking, swaying, glancing).
    pub fn set_idle(this: Instance<Self>, on: bool) {
        this.with(|body| body.body.set_idle(on));
    }

    /// Whether automatic idle motion is enabled.
    #[getter]
    pub fn idle(&self) -> bool {
        self.body.idle_enabled()
    }

    /// Plays a short move over the character (`"nod"`, `"shake"`, `"tilt"`, `"hop"`, `"shy"`).
    pub fn act(this: Instance<Self>, id: String, strength: f64) {
        this.with(|body| body.body.act(&id, strength));
    }

    /// Dozes (eyes closed, head down, slow breath) or wakes (`setAway`).
    pub fn set_away(this: Instance<Self>, on: bool) {
        this.with(|body| body.body.set_away(on));
    }

    /// Looks toward `x`/`y` (-1..1, y up), or `None` to stop looking.
    pub fn look_at(this: Instance<Self>, x: Option<f64>, y: f64) {
        this.with(|body| body.body.look_at(x, y));
    }

    /// Triggers an immediate blink (with idle enabled).
    pub fn blink(this: Instance<Self>) {
        this.with(|body| body.body.blink());
    }

    /// Plays a 16-bit WAV voice clip and syncs VRM mouth morphs to it.
    pub async fn speak(this: Instance<Self>, bytes: Vec<u8>) -> Result<(), String> {
        let body = this.with(|b| b.body.clone());
        let voice = blocking(move || Voice::play(&bytes))
            .await
            .map_err(|e| format!("the voice was dropped: {e}"))??;
        body.set_voice(Some(voice));
        Ok(())
    }

    /// Drives VRM mouth morphs from a 16-bit WAV clip on a wall clock without opening an audio device.
    pub async fn lip_sync(this: Instance<Self>, bytes: Vec<u8>) -> Result<(), String> {
        let body = this.with(|b| b.body.clone());
        let voice = blocking(move || Voice::lipsync_only(&bytes))
            .await
            .map_err(|e| format!("the lip sync was dropped: {e}"))??;
        body.set_voice(Some(voice));
        Ok(())
    }

    /// Stops any active voice/lip-sync clip.
    pub fn stop_speaking(this: Instance<Self>) {
        this.with(|body| body.body.set_voice(None));
    }

    /// Whether a voice/lip-sync clip is currently active.
    #[getter]
    pub fn speaking(&self) -> bool {
        self.body.speaking()
    }

    /// Drives VRM mouth morphs directly (`open` 0..1, `vowel` -1..1) from an external audio/TTS meter.
    pub fn set_mouth(this: Instance<Self>, open: f64, vowel: f64) {
        this.with(|body| body.body.set_external_mouth(open as f32, vowel as f32));
    }

    /// Releases the external mouth override set by `setMouth`.
    pub fn clear_mouth(this: Instance<Self>) {
        this.with(|body| body.body.clear_external_mouth());
    }

    /// Runs the animation (`play`).
    pub fn play(this: Instance<Self>) {
        this.with(|body| body.body.play());
    }

    /// Stops it where it is (`pause`): the view keeps the last frame.
    pub fn pause(this: Instance<Self>) {
        this.with(|body| body.body.pause());
    }

    /// Whether it is running (`playing`).
    #[getter]
    pub fn playing(&self) -> bool {
        self.body.playing()
    }

    /// Adds a `.vrma` clip from bytes to this body's multi-clip library (playing it unless `playNow` is `false`).
    pub async fn add_vrma(
        this: Instance<Self>,
        bytes: Vec<u8>,
        name: Option<String>,
        play_now: Option<bool>,
    ) -> Result<VrmMotionInfo, String> {
        let file = name.unwrap_or_else(|| "motion.vrma".to_string());
        let clip = blocking(move || VrmaClip::load(&bytes, &file))
            .await
            .map_err(|e| format!("the vrma load was dropped: {e}"))?
            .map_err(|refused| refused.message)?;
        Ok(this.with(|body| body.body.add_vrma(clip, play_now.unwrap_or(true))))
    }

    /// Adds a `.vrma` clip from disk (`capabilities.fs.read`) to this body's multi-clip library.
    pub async fn add_vrma_file(
        this: Instance<Self>,
        path: String,
        play_now: Option<bool>,
        sys: System,
    ) -> Result<VrmMotionInfo, JsError> {
        let real = sys.readable_file(&path)?;
        let display = path.clone();
        let bytes = blocking(move || std::fs::read(&real))
            .await
            .map_err(|e| JsError::Error(format!("the read was dropped: {e}")))?
            .map_err(|e| JsError::Error(format!("LivLiv: {display} {e}")))?;
        let clip = blocking(move || VrmaClip::load(&bytes, &display))
            .await
            .map_err(|e| JsError::Error(format!("the vrma load was dropped: {e}")))?
            .map_err(|refused| JsError::Error(refused.message))?;
        Ok(this.with(|body| body.body.add_vrma(clip, play_now.unwrap_or(true))))
    }

    /// Removes a loaded `.vrma` clip by `id` from this body's library.
    pub fn remove_vrma(this: Instance<Self>, id: String) -> bool {
        this.with(|body| body.body.remove_vrma(&id))
    }

    /// All `.vrma` clips currently loaded on this body.
    #[getter]
    pub fn vrmas(&self) -> Vec<VrmMotionInfo> {
        self.body.vrma_list()
    }

    /// Plays an ordered choreography sequence of built-in or loaded `.vrma` motions with per-step repeat & crossfade.
    pub fn play_motion_sequence(
        this: Instance<Self>,
        steps: Vec<VrmMotionStepIn>,
        loop_sequence: Option<bool>,
    ) -> bool {
        this.with(|body| body.body.play_motion_sequence(steps, loop_sequence.unwrap_or(false)))
    }

    /// Live playback & choreography sequence state (`active`, `time`, `duration`, `sequenceIndex`, `sequenceLength`).
    #[getter]
    pub fn motion_state(&self) -> VrmMotionState {
        self.body.motion_state()
    }

    /// Sets how horizontal/depth `hips` root translation is framed (`"follow"`, `"in-place"`, or `"raw"`).
    pub fn set_motion_root_mode(this: Instance<Self>, mode: String) {
        this.with(|body| body.body.set_motion_root_mode(&mode));
    }

    /// Starts a built-in full-body motion (`"idle"`, `"walk"`, `"wave"`, `"dance"`, `"jump"`, `"spin"`)
    /// or `"vrma"` / clip id, or `null` to return smoothly to rest.
    pub fn set_motion(this: Instance<Self>, id: Option<String>) -> bool {
        this.with(|body| body.body.set_motion(id.as_deref()))
    }

    /// Stops any active full-body motion and smoothly blends back to rest.
    pub fn stop_motion(this: Instance<Self>) {
        this.with(|body| body.body.stop_motion());
    }

    /// Currently active full-body motion id, or `null` when none is active.
    #[getter]
    pub fn motion(&self) -> Option<String> {
        self.body.active_motion()
    }

    /// Sets full-body motion playback speed (`0..4`, default `1`).
    pub fn set_motion_speed(this: Instance<Self>, speed: f64) {
        this.with(|body| body.body.set_motion_speed(speed));
    }

    /// Sets the VRM camera framing preset (`"bust"`, `"full"`, or `"face"`).
    pub fn set_fit(this: Instance<Self>, mode: String) {
        this.with(|body| body.body.set_fit(&mode));
    }

    /// Current VRM camera framing preset (`"bust"`, `"full"`, or `"face"`).
    #[getter]
    pub fn fit(&self) -> String {
        self.body.fit_mode()
    }

    /// Sets 3D orbit camera angles (`yaw` degrees, `pitch` degrees), `zoom` (`0.35..3.5`), and optional vertical `yOffset`.
    pub fn set_camera(this: Instance<Self>, yaw: f64, pitch: f64, zoom: f64, y_offset: Option<f64>) {
        this.with(|body| body.body.set_camera(yaw, pitch, zoom, y_offset));
    }

    /// Resets the 3D orbit camera to front-facing default (`yaw=0, pitch=0, zoom=1`).
    pub fn reset_camera(this: Instance<Self>) {
        this.with(|body| body.body.reset_camera());
    }
}

/// Disposing a `VrmBody` clears its VRM, voice, and motions, and unregisters its handle.
impl Drop for VrmBody {
    fn drop(&mut self) {
        self.body.clear();
        BODIES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
    }
}

/// An expression as the page takes it (`BodyExpression`), with the player's names for a preset feeling.
fn expression(expression: &Expression) -> BodyExpression {
    let labels = LABELS.iter().find(|(id, _)| *id == expression.id).map(|(_, names)| {
        let mut out = serde_json::Map::new();
        for (language, name) in LANGUAGES.into_iter().zip(*names) {
            out.insert(language.to_owned(), JsonValue::String(name.to_owned()));
        }
        JsonValue::Object(out)
    });
    BodyExpression { id: expression.id.clone(), label: expression.label.clone(), labels }
}

/// Advances driver state and evaluates `VrmPose` in place with zero redundant clones.
fn step_and_pose(s: &mut BodyState, dt: f64, playing: bool, voice_mouth: Mouth) {
    let eff_dt = if playing { dt } else { 0.0 };
    s.time += eff_dt;

    let hips_y = s.hips_y;
    let time = s.time;
    let motion_sample = s.motion.update(eff_dt, hips_y);
    let has_blink_track = motion_sample.is_some_and(MotionSample::has_blink_track);

    let mut params = s.base_params;
    let active_mouth = if voice_mouth.playing {
        voice_mouth
    } else if let Some((open, vowel)) = s.external_mouth {
        Mouth { open, vowel, playing: open > 0.01 }
    } else {
        Mouth::default()
    };

    if s.idle_enabled && playing {
        s.idle.busy = s.actions.busy() || active_mouth.playing;
        let saved_eyes = has_blink_track.then_some((params.eye_l_open, params.eye_r_open));
        s.idle.apply(&mut params, time, eff_dt);
        if let Some((eye_l, eye_r)) = saved_eyes {
            // Suppress idle auto-blink when the active VRMA clip authors its own blink track.
            params.eye_l_open = eye_l;
            params.eye_r_open = eye_r;
        }
    }

    if active_mouth.playing {
        params.mouth_open = active_mouth.open.clamp(0.0, 1.0) as f64;
        params.vowel = active_mouth.vowel.clamp(-1.0, 1.0) as f64;
    }

    for (key, v) in s.actions.update(eff_dt) {
        let now = params.get(key);
        params.set(key, now + v);
    }
    if s.smile_chosen > 0.0 {
        params.smile = params.smile.max(s.smile_chosen);
    }
    let away = s.actions.away_w;
    if away > 0.0 {
        for (key, v) in s.actions.away_pose(time) {
            let now = params.get(key);
            params.set(key, now + (v - now) * away);
        }
    }
    clamp_params(&mut params);
    s.last_params = params;

    // Ease expression weights in place without allocating a temporary key set.
    let step = if playing { (eff_dt * 8.0).clamp(0.0, 1.0) } else { 1.0 };
    let target = &s.target;
    s.shown.retain(|key, value| {
        let goal = target.get(key).copied().unwrap_or(0.0) * (1.0 - away);
        *value += (goal - *value) * step;
        !(goal == 0.0 && *value < 1e-4)
    });
    for (key, &tval) in target {
        if !s.shown.contains_key(key) {
            let goal = tval * (1.0 - away);
            let v = goal * step;
            if !(goal == 0.0 && v < 1e-4) {
                s.shown.insert(key.clone(), v);
            }
        }
    }

    let moved = (0.0, s.actions.y, 1.0);
    let fit = s.fit;
    let shown = &s.shown;
    if let Some(loaded) = s.vrm.as_mut() {
        loaded.pose.update(&loaded.asset, &params, shown, moved, motion_sample, fit, eff_dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn load_fixture(name: &str) -> Arc<VrmAsset> {
        let bytes = std::fs::read(format!("tests/golden/vrm/{name}")).expect("fixture");
        VrmAsset::load(&[(name.to_owned(), bytes)]).expect("valid vrm")
    }

    fn tiny_wav(samples: usize) -> Vec<u8> {
        let rate: u32 = 24_000;
        let data_len = (samples * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..samples {
            let v = (((i as f32) * 0.1).sin() * 12_000.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    #[test]
    fn loading_new_vrm_resets_expression_and_bumps_revision_atomically() {
        let body = Arc::new(Body::new());
        body.set(load_fixture("tiny1-drive.vrm"));
        body.set_idle(false);
        assert!(body.set_expression(Some("happy".into()), 1.0));
        let snap1 = body.step_dt(0.05).expect("snap1");
        assert!(body.state().shown.get("happy").copied().unwrap_or(0.0) > 0.0);
        let rev1 = snap1.revision;

        // Swapping in a new VRM must atomically bump revision, clear stale expressions, and keep idle preference.
        body.set(load_fixture("tiny0-drive.vrm"));
        let snap2 = body.step_dt(0.05).expect("snap2");
        assert_ne!(rev1, snap2.revision);
        assert!(!body.idle_enabled());
        assert!(body.state().shown.is_empty(), "stale expressions leaked across VRM swap");
    }

    #[test]
    fn multi_view_step_at_deduplicates_clock_and_poses_once_per_frame() {
        let body = Arc::new(Body::new());
        body.set(load_fixture("tiny1-drive.vrm"));
        assert!(body.set_motion(Some("dance")));

        let t0 = Instant::now();
        let p0 = body.step_at(t0).expect("p0");
        assert_eq!(p0.dt, 0.0);
        assert!(p0.posed, "initial dirty frame must pose");

        let p1 = body.step_at(t0 + Duration::from_millis(16)).expect("p1");
        assert!((p1.dt - 0.016).abs() < 1e-4, "expected ~16ms, got {}", p1.dt);
        assert!(p1.posed);

        // Second view renders 1ms later in the same vsync: must skip posing and not advance clocks.
        let p2 = body.step_at(t0 + Duration::from_millis(17)).expect("p2");
        assert_eq!(p2.dt, 0.0);
        assert!(!p2.posed, "second view within 4ms vsync should reuse posed state");

        // Different view aspects produce independent frames without clobbering shared state.
        let f_wide = p1.asset.framing.frame_for(p1.fit, p1.camera, 16.0 / 9.0, p1.root_follow_xz);
        let f_tall = p2.asset.framing.frame_for(p2.fit, p2.camera, 9.0 / 16.0, p2.root_follow_xz);
        assert_ne!(f_wide.aspect, f_tall.aspect);

        let p3 = body.step_at(t0 + Duration::from_millis(32)).expect("p3");
        assert!((p3.dt - 0.016).abs() < 1e-4, "expected ~16ms, got {}", p3.dt);
        assert!(p3.posed);

        {
            let s = body.state();
            assert!((s.time - 0.032).abs() < 1e-3, "expected total time ~0.032, got {}", s.time);
            assert!((s.motion.time - 0.032).abs() < 1e-3, "expected total motion.time ~0.032, got {}", s.motion.time);
        }

        // Pause resets last_step so resuming after a pause does not jump.
        body.pause();
        let paused = body.step_at(t0 + Duration::from_millis(80)).expect("paused");
        assert_eq!(paused.dt, 0.0);

        body.play();
        let resumed = body.step_at(t0 + Duration::from_millis(100)).expect("resumed");
        assert_eq!(resumed.dt, 0.0);
    }

    #[test]
    fn empty_body_expression_and_clear_reap_voice_and_motion() {
        let body = Arc::new(Body::new());
        // Setting an expression (even "smile") on an empty body returns false, matching Player.
        assert!(!body.set_expression(Some("smile".into()), 1.0));
        assert!(!body.set_expression(Some("happy".into()), 1.0));
        assert!(body.set_expression(None, 0.0));

        // Load a VRM, start a silent lipsync voice and motion, then clear().
        body.set(load_fixture("tiny1-drive.vrm"));
        assert!(body.set_expression(Some("smile".into()), 0.5));
        assert!(body.set_motion(Some("walk")));
        let voice = Voice::lipsync_only(&tiny_wav(24_000)).expect("lipsync voice");
        body.set_voice(Some(voice));
        assert!(body.speaking());
        assert_eq!(body.active_motion().as_deref(), Some("walk"));

        body.clear();
        assert!(!body.speaking(), "clear() must stop and drop active voice");
        assert_eq!(body.active_motion(), None, "clear() must clear motion player");
        assert!(!body.set_expression(Some("smile".into()), 1.0));

        // Even with no VRM loaded, step_at must reap a finished voice handle.
        let short_voice = Voice::lipsync_only(&tiny_wav(24)).expect("1ms lipsync voice");
        body.set_voice(Some(short_voice));
        std::thread::sleep(Duration::from_millis(15));
        assert!(body.step_at(Instant::now()).is_none());
        assert!(body.voice().is_none(), "step_at must reap finished voice even without a loaded VRM");
    }
}
