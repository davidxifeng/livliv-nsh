//! Full-body humanoid animation playback for VRM 0.x and 1.0 avatars:
//! `MotionSample`, multi-clip `.vrma` library, choreography queue, and slerp crossfading.
//! VRMA GLB parsing lives in `vrm_vrma`; procedural built-in motions live in `vrm_motions`.

use std::collections::BTreeMap;

use nsh_core::prelude::*;

use crate::{
    math3::{Quat, V3},
    vrm::{BONE_COUNT, REST_ARMS},
    vrm_vrma::slugify_clip_id,
};

pub use crate::vrm_motions::BuiltInMotion;
pub use crate::vrm_vrma::{VrmMotionInfo, VrmaClip};

/// One evaluated full-body pose in **VRM 1.0 normalized rig coordinates** (facing `+Z`, `+Y` up, `+X` avatar left).
#[derive(Debug, Clone)]
pub struct MotionSample {
    /// Normalized local bone rotations indexed by canonical `vrm::BONES` index (`0..55`).
    pub bones: [Option<Quat>; BONE_COUNT],
    /// Root `hips` translation delta from rest in VRM 1.0 meters (scaled to target avatar height).
    pub hips_offset: V3,
    /// Optional expression weights driven by a `.vrma` clip.
    pub expressions: BTreeMap<String, f64>,
    /// Optional head-local lookAt `(yaw_deg, pitch_deg)` (`+yaw` = avatar left `+X`, `+pitch` = down `-Y`).
    pub look_at: Option<(f64, f64)>,
    /// Whether the camera should softly follow large horizontal/depth `hips_offset` displacements.
    pub follow_root: bool,
}

impl Default for MotionSample {
    fn default() -> Self {
        Self {
            bones: [None; BONE_COUNT],
            hips_offset: V3::ZERO,
            expressions: BTreeMap::new(),
            look_at: None,
            follow_root: false,
        }
    }
}

/// How horizontal/depth `hips` root translation in a motion clip is framed by the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MotionRootMode {
    /// Camera softly follows large horizontal/depth root displacements so the avatar stays in view.
    #[default]
    Follow,
    /// Strip horizontal X/Z root translation (keep vertical Y bounce/crouch) so the avatar stays centered.
    InPlace,
    /// Apply raw root translation without camera follow.
    Raw,
}

impl MotionRootMode {
    pub fn from_str(mode: &str) -> Self {
        match mode {
            "in-place" | "inplace" => Self::InPlace,
            "raw" => Self::Raw,
            _ => Self::Follow,
        }
    }
}

impl MotionSample {
    /// Whether this motion sample explicitly authors blink expression tracks.
    #[inline]
    pub fn has_blink_track(&self) -> bool {
        self.expressions.contains_key("blink")
            || self.expressions.contains_key("blinkLeft")
            || self.expressions.contains_key("blinkRight")
    }

    /// Converts a VRM 1.0 normalized quaternion `[x, y, z, w]` to the target avatar's normalized space
    /// (`flip == 1.0` for VRM 1.0, `flip == -1.0` for VRM 0.x whose rest rig faces `-Z`).
    #[inline]
    pub fn convert_quat(q: Quat, flip: f64) -> Quat {
        if flip < 0.0 {
            Quat([-q.0[0], q.0[1], -q.0[2], q.0[3]])
        } else {
            q
        }
    }

    /// Converts a VRM 1.0 world-space translation delta to the target avatar's model space.
    #[inline]
    pub fn convert_offset(v: V3, flip: f64) -> V3 {
        if flip < 0.0 {
            V3::new(-v.x(), v.y(), -v.z())
        } else {
            v
        }
    }

    /// Smoothly blends from `from` to `to` by factor `t` in `0..=1`.
    pub fn blend(from: &MotionSample, to: &MotionSample, t: f64) -> MotionSample {
        let t = t.clamp(0.0, 1.0);
        if t <= 0.0 {
            return from.clone();
        }
        if t >= 1.0 {
            return to.clone();
        }
        let mut bones = [None; BONE_COUNT];
        for i in 0..BONE_COUNT {
            bones[i] = match (from.bones[i], to.bones[i]) {
                (Some(qa), Some(qb)) => Some(qa.slerp(qb, t)),
                (Some(qa), None) => Some(qa.slerp(Quat::IDENTITY, t)),
                (None, Some(qb)) => Some(Quat::IDENTITY.slerp(qb, t)),
                (None, None) => None,
            };
        }
        let hips_offset = from.hips_offset.lerp(to.hips_offset, t);
        let mut expressions = BTreeMap::new();
        for (name, &wa) in &from.expressions {
            let wb = to.expressions.get(name).copied().unwrap_or(0.0);
            expressions.insert(name.clone(), wa + (wb - wa) * t);
        }
        for (name, &wb) in &to.expressions {
            expressions.entry(name.clone()).or_insert(wb * t);
        }
        let look_at = match (from.look_at, to.look_at) {
            (Some((y0, p0)), Some((y1, p1))) => Some((y0 + (y1 - y0) * t, p0 + (p1 - p0) * t)),
            (Some((y0, p0)), None) => Some((y0 * (1.0 - t), p0 * (1.0 - t))),
            (None, Some((y1, p1))) => Some((y1 * t, p1 * t)),
            (None, None) => None,
        };
        MotionSample {
            bones,
            hips_offset,
            expressions,
            look_at,
            follow_root: from.follow_root || to.follow_root,
        }
    }
}

/// Active motion source on a `VrmBody`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveMotion {
    BuiltIn(BuiltInMotion),
    Vrma(String),
}

/// A loaded `.vrma` clip stored in `MotionPlayer`'s multi-clip library.
#[derive(Debug, Clone)]
pub struct LoadedVrma {
    pub id: String,
    pub clip: VrmaClip,
}

/// One step in a frame-accurate full-body motion choreography queue.
#[derive(Debug, Clone)]
pub struct MotionStep {
    pub motion: ActiveMotion,
    pub duration: Option<f64>,
    /// `0` means loop/hold this step indefinitely; `>= 1` plays that many cycles before advancing.
    pub repeat: u32,
    pub blend: f64,
    pub speed: f64,
}

/// Live full-body motion & choreography queue state (`motionState`).
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct VrmMotionState {
    pub active: Option<String>,
    pub time: f64,
    pub duration: Option<f64>,
    pub sequence_index: Option<u32>,
    pub sequence_length: u32,
    pub sequence_loop: bool,
}

/// Manages active `.vrma` or built-in full-body motion playback, multi-clip library, choreography queue, and crossfading.
#[derive(Debug, Clone)]
pub struct MotionPlayer {
    pub vrmas: Vec<LoadedVrma>,
    pub last_vrma_id: Option<String>,
    pub active: Option<ActiveMotion>,
    pub time: f64,
    pub speed: f64,
    pub root_mode: MotionRootMode,
    queue: Vec<MotionStep>,
    queue_index: usize,
    queue_loop: bool,
    /// Crossfade from previous pose over `blend_duration` seconds.
    blend_from: Option<MotionSample>,
    blend_elapsed: f64,
    blend_duration: f64,
    last_sample: Option<MotionSample>,
}

impl Default for MotionPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl MotionPlayer {
    pub fn new() -> Self {
        Self {
            vrmas: Vec::new(),
            last_vrma_id: None,
            active: None,
            time: 0.0,
            speed: 1.0,
            root_mode: MotionRootMode::default(),
            queue: Vec::new(),
            queue_index: 0,
            queue_loop: false,
            blend_from: None,
            blend_elapsed: 0.0,
            blend_duration: 0.25,
            last_sample: None,
        }
    }

    pub fn active_id(&self) -> Option<&str> {
        match &self.active {
            Some(ActiveMotion::BuiltIn(m)) => Some(m.id()),
            Some(ActiveMotion::Vrma(id)) if self.vrmas.iter().any(|v| &v.id == id) => Some(id.as_str()),
            _ => None,
        }
    }

    pub fn vrma_list(&self) -> Vec<VrmMotionInfo> {
        self.vrmas.iter().map(|v| v.clip.info(v.id.clone())).collect()
    }

    pub fn resolve_motion(&self, id: &str) -> Option<ActiveMotion> {
        if id == "vrma" {
            return self.last_vrma_id.clone().map(ActiveMotion::Vrma);
        }
        if let Some(found) = self.vrmas.iter().find(|v| v.id == id || v.clip.name == id) {
            return Some(ActiveMotion::Vrma(found.id.clone()));
        }
        BuiltInMotion::from_id(id).map(ActiveMotion::BuiltIn)
    }

    fn switch_to(&mut self, motion: Option<ActiveMotion>, blend: f64) {
        self.blend_duration = blend.clamp(0.0, 2.0);
        if let Some(prev) = self.last_sample.take() {
            self.blend_from = Some(prev);
        }
        self.blend_elapsed = 0.0;
        self.active = motion;
        self.time = 0.0;
    }

    pub fn add_vrma(&mut self, mut clip: VrmaClip, play_now: bool) -> VrmMotionInfo {
        let base_slug = slugify_clip_id(&clip.name);
        let mut id = format!("vrma:{base_slug}");
        let mut suffix = 2u32;
        while self.vrmas.iter().any(|v| v.id == id) {
            id = format!("vrma:{base_slug}-{suffix}");
            suffix += 1;
        }
        let base_name = clip.name.clone();
        if self.vrmas.iter().any(|v| v.clip.name == clip.name) {
            let mut n = 2u32;
            loop {
                let candidate = format!("{base_name} #{n}");
                if !self.vrmas.iter().any(|v| v.clip.name == candidate) {
                    clip.name = candidate;
                    break;
                }
                n += 1;
            }
        }
        let info = clip.info(id.clone());
        self.vrmas.push(LoadedVrma { id: id.clone(), clip });
        self.last_vrma_id = Some(id.clone());
        if play_now {
            self.queue.clear();
            self.queue_index = 0;
            self.switch_to(Some(ActiveMotion::Vrma(id)), 0.25);
        }
        info
    }

    pub fn remove_vrma(&mut self, id: &str) -> bool {
        let Some(pos) = self.vrmas.iter().position(|v| v.id == id) else {
            return false;
        };
        self.vrmas.remove(pos);
        self.queue.retain(|s| !matches!(&s.motion, ActiveMotion::Vrma(sid) if sid == id));
        if self.queue_index >= self.queue.len() {
            self.queue_index = 0;
        }
        if self.last_vrma_id.as_deref() == Some(id) {
            self.last_vrma_id = self.vrmas.last().map(|v| v.id.clone());
        }
        if matches!(&self.active, Some(ActiveMotion::Vrma(aid)) if aid == id) {
            self.switch_to(None, 0.25);
        }
        true
    }

    pub fn set_motion(&mut self, id: Option<&str>) -> bool {
        let Some(id) = id else {
            self.stop();
            return true;
        };
        let Some(resolved) = self.resolve_motion(id) else {
            return false;
        };
        self.queue.clear();
        self.queue_index = 0;
        self.switch_to(Some(resolved), 0.25);
        true
    }

    pub fn play_sequence(&mut self, steps: Vec<MotionStep>, loop_sequence: bool) -> bool {
        if steps.is_empty() {
            return false;
        }
        self.queue = steps;
        self.queue_index = 0;
        self.queue_loop = loop_sequence;
        let (blend, motion) = (self.queue[0].blend, self.queue[0].motion.clone());
        self.switch_to(Some(motion), blend);
        true
    }

    pub fn stop(&mut self) {
        self.queue.clear();
        self.queue_index = 0;
        if self.active.is_some() {
            self.switch_to(None, 0.25);
        }
    }

    pub fn state(&self) -> VrmMotionState {
        let duration = match &self.active {
            Some(ActiveMotion::Vrma(id)) => self.vrmas.iter().find(|v| &v.id == id).map(|v| v.clip.duration),
            Some(ActiveMotion::BuiltIn(m)) => Some(m.default_cycle()),
            None => None,
        };
        let sequence_index = if !self.queue.is_empty() && self.active.is_some() {
            Some(self.queue_index as u32)
        } else {
            None
        };
        VrmMotionState {
            active: self.active_id().map(str::to_string),
            time: self.time,
            duration,
            sequence_index,
            sequence_length: self.queue.len() as u32,
            sequence_loop: self.queue_loop,
        }
    }

    fn step_limit(&self, idx: usize) -> Option<f64> {
        let step = self.queue.get(idx)?;
        if let Some(d) = step.duration {
            return Some(d.max(0.05));
        }
        if step.repeat == 0 {
            return None;
        }
        match &step.motion {
            ActiveMotion::Vrma(id) => self
                .vrmas
                .iter()
                .find(|v| &v.id == id)
                .map(|v| v.clip.duration.max(1e-3) * f64::from(step.repeat)),
            ActiveMotion::BuiltIn(m) => Some(m.default_cycle() * f64::from(step.repeat)),
        }
    }

    /// Advances playback by `dt` seconds and returns the active normalized full-body pose, if any.
    pub fn update(&mut self, dt: f64, target_hips_y: f64) -> Option<&MotionSample> {
        let step_speed = self.queue.get(self.queue_index).map_or(1.0, |s| s.speed.clamp(0.0, 4.0));
        if dt > 0.0 {
            self.time += dt * (self.speed.clamp(0.0, 4.0) * step_speed);
            if self.blend_from.is_some() {
                self.blend_elapsed += dt;
                if self.blend_elapsed >= self.blend_duration {
                    self.blend_from = None;
                }
            }
        }

        if let Some(limit) = self.step_limit(self.queue_index)
            && self.time >= limit
        {
            if self.queue_index + 1 < self.queue.len() {
                self.queue_index += 1;
                let (blend, motion) = (self.queue[self.queue_index].blend, self.queue[self.queue_index].motion.clone());
                self.switch_to(Some(motion), blend);
            } else if self.queue_loop {
                self.queue_index = 0;
                let (blend, motion) = (self.queue[0].blend, self.queue[0].motion.clone());
                self.switch_to(Some(motion), blend);
            } else {
                self.queue.clear();
                self.queue_index = 0;
                self.switch_to(None, 0.25);
            }
        }

        let in_queue_loop = self
            .queue
            .get(self.queue_index)
            .is_some_and(|s| s.repeat == 0 || s.repeat > 1 || s.duration.is_some());
        let target = match &self.active {
            Some(ActiveMotion::BuiltIn(m)) => Some(m.sample(self.time, target_hips_y)),
            Some(ActiveMotion::Vrma(id)) => self.vrmas.iter().find(|v| &v.id == id).map(|loaded| {
                let dur = loaded.clip.duration.max(1e-3);
                let should_loop = if !self.queue.is_empty() { in_queue_loop } else { true };
                let t = if should_loop {
                    self.time.rem_euclid(dur)
                } else {
                    self.time.min(dur)
                };
                loaded.clip.sample(t, target_hips_y)
            }),
            None => None,
        };

        let blend_smooth = || {
            let k = if self.blend_duration > 1e-6 {
                (self.blend_elapsed / self.blend_duration).clamp(0.0, 1.0)
            } else {
                1.0
            };
            k * k * (3.0 - 2.0 * k)
        };

        let mut out = match (&self.blend_from, target) {
            (Some(from), Some(to)) => Some(MotionSample::blend(from, &to, blend_smooth())),
            (Some(from), None) => {
                let rest = default_rest_sample();
                Some(MotionSample::blend(from, &rest, blend_smooth()))
            }
            (None, Some(to)) => Some(to),
            (None, None) => None,
        };

        if let Some(sample) = out.as_mut() {
            match self.root_mode {
                MotionRootMode::InPlace => {
                    sample.hips_offset = V3::new(0.0, sample.hips_offset.y(), 0.0);
                    sample.follow_root = false;
                }
                MotionRootMode::Follow => {
                    sample.follow_root = true;
                }
                MotionRootMode::Raw => {
                    sample.follow_root = false;
                }
            }
        }

        self.last_sample = out;
        self.last_sample.as_ref()
    }
}

/// Default standing pose (arms lowered, shared with `Rig::reset_to_rest`) used as blend target when stopping a motion.
fn default_rest_sample() -> MotionSample {
    let mut bones = [None; BONE_COUNT];
    for &(idx, [x, y, z]) in &REST_ARMS {
        bones[idx] = Some(Quat::from_euler(x, y, z));
    }
    MotionSample {
        bones,
        hips_offset: V3::ZERO,
        expressions: BTreeMap::new(),
        look_at: None,
        follow_root: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrm_vrma::synth_vrma_glb;

    #[test]
    fn vrma_library_supports_multiple_clips_and_choreography_queue() {
        let mut mp = MotionPlayer::new();
        let glb = synth_vrma_glb();
        let c1 = VrmaClip::load(&glb, "a.vrma").unwrap();
        let c2 = VrmaClip::load(&glb, "b.vrma").unwrap();
        let m1 = mp.add_vrma(c1, true);
        let m2 = mp.add_vrma(c2, false);
        assert_ne!(m1.id, m2.id);
        assert_ne!(m1.name, m2.name);
        assert_eq!(mp.vrma_list().len(), 2);

        let steps = vec![
            MotionStep {
                motion: ActiveMotion::Vrma(m1.id.clone()),
                duration: None,
                repeat: 1,
                blend: 0.1,
                speed: 1.0,
            },
            MotionStep {
                motion: ActiveMotion::BuiltIn(BuiltInMotion::Walk),
                duration: Some(0.5),
                repeat: 1,
                blend: 0.1,
                speed: 1.0,
            },
        ];
        assert!(mp.play_sequence(steps, false));
        assert_eq!(mp.active_id(), Some(m1.id.as_str()));
        // Advance past m1 duration (1.0s) -> transitions to Walk
        let _ = mp.update(0.6, 0.9);
        assert_eq!(mp.active_id(), Some(m1.id.as_str()));
        let _ = mp.update(0.5, 0.9);
        assert_eq!(mp.active_id(), Some("walk"));
        // Advance past Walk step duration (0.5s) -> stops cleanly
        let _ = mp.update(0.6, 0.9);
        assert_eq!(mp.active_id(), None);

        assert!(mp.remove_vrma(&m1.id));
        assert_eq!(mp.vrma_list().len(), 1);
        assert!(mp.remove_vrma(&m2.id));
        assert!(mp.vrma_list().is_empty());
    }
}
