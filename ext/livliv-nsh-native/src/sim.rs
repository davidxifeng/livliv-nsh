//! The simulation: the torso's lag behind the head, the hair's spring chains, the
//! long hair's swing, the mouth's frame and the jaw drop it asks for. A direct
//! port of the player's `puppet.ts` `stepBody()`, `stepPhysics()`, `stepSway()`,
//! `stepMouth()` and `update()`'s sub-stepping.

use crate::{
    deform::{body_offset, head_xform},
    model::{Anchors, Group, Rig},
    params::{smooth, Params, Tuning},
    weights::{Built, SWAY},
};

/// The mouth's frames: where each level starts, the hysteresis and the hold (`MOUTH_AT` and friends).
const MOUTH_AT: [f64; 2] = [0.12, 0.5];
const MOUTH_HYST: f64 = 0.04;
const MOUTH_HOLD: f64 = 0.055;
const VOWEL_IN: f64 = 0.65;
const VOWEL_OUT: f64 = 0.35;
/// How long after the last open frame the character still counts as talking (`TALK_LATCH`).
const TALK_LATCH: f64 = 0.4;

/// Active vowel shape cue during speech.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MouthShape {
    #[default]
    Neutral,
    Round,
    Wide,
}

/// One two-segment chain's state (`Spring`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Spring {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
}

/// The hair groups' chains (`Puppet.chains`): the bangs', long hair's, and the side hair's.
#[derive(Debug, Clone, Copy, Default)]
pub struct Chains {
    pub front: [Spring; 2],
    pub back: [Spring; 2],
    pub side: [Spring; 2],
}

impl Chains {
    pub fn group_mut(&mut self, group: Group) -> &mut [Spring; 2] {
        match group {
            Group::HairFront => &mut self.front,
            Group::HairBack => &mut self.back,
            _ => &mut self.side,
        }
    }
}

/// The long hair's swing (`SwayState`): `x` is model px at the hair's tips.
#[derive(Debug, Clone, Default)]
pub struct Sway {
    pub x: f64,
    pub vx: f64,
    pub px: f64,
    pub pvx: f64,
    pub ax: f64,
    pub started: bool,
}

/// The head's own acceleration, low-passed (`Puppet.drive`), which throws the hair.
#[derive(Debug, Clone, Default)]
pub struct Drive {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub ax: f64,
    pub ay: f64,
    pub started: bool,
}

/// The torso's smoothed pose, in degrees (`Puppet.body`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Body {
    pub yaw: f64,
    pub roll: f64,
}

/// The chest spring (`Puppet.bust`), relative to the chest anchor's rigid motion.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bust {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub px: f64,
    pub py: f64,
}

/// Everything the simulation carries from frame to frame.
#[derive(Debug, Clone)]
pub struct Sim {
    pub chains: Chains,
    pub sway: Sway,
    pub drive: Drive,
    pub body: Body,
    pub bust: Bust,
    /// The full-body model's geometry, where the model has one (`this.fb`).
    pub fb: Option<crate::fullbody::FullBody>,
    /// Its springs (`this.fbm`).
    pub fbm: crate::fullbody::Motion,
    /// The head's place last frame, and its roll.
    pub last_head: (f64, f64, f64),
    pub time: f64,
    /// The webcam's sideways move (frame widths), which sways a full-body figure from the ankles.
    pub move_x: f64,
    /// How far the figure crouches (frame heights, <= 0) and dips as it talks (`setMove`).
    pub crouch: f64,
    pub dip: f64,
    /// The model's swinging pieces (`rig.chains`), simulated in `step_chains`.
    pub runs: Vec<ChainRun>,
    /// `physicsScale`: 0 makes every spring rest.
    pub physics: f64,
    /// The mouth's frame and each frame's weight (`mouthW`), and how long it has been talking.
    pub mouth_frame: usize,
    pub mouth_w: Vec<f64>,
    pub mouth_held: f64,
    pub mouth_amp: f64,
    /// The active vowel shape cue.
    pub mouth_shape: MouthShape,
    pub talk_left: f64,
    /// The displayed smile, which eases toward the params'.
    pub smile_shown: f64,
}

impl Sim {
    pub fn new(frame_count: usize) -> Self {
        Self {
            chains: Chains::default(),
            fb: None,
            fbm: crate::fullbody::Motion::default(),
            move_x: 0.0,
            crouch: 0.0,
            dip: 0.0,
            runs: Vec::new(),
            physics: 1.0,
            sway: Sway::default(),
            drive: Drive::default(),
            body: Body::default(),
            bust: Bust::default(),
            last_head: (0.0, 0.0, 0.0),
            time: 0.0,
            mouth_frame: 0,
            mouth_w: vec![0.0; frame_count],
            mouth_held: 1.0,
            mouth_amp: 0.0,
            mouth_shape: MouthShape::Neutral,
            talk_left: 0.0,
            smile_shown: 0.0,
        }
    }

    /// One frame: the sub-stepped physics, then the mouth (`update()`).
    pub fn step(&mut self, dt: f64, p: &Params, a: &Anchors, built: &Built, rig: &Rig, tuning: &Tuning, expr: &std::collections::BTreeMap<String, f64>) {
        self.time += dt;
        self.smile_shown += (p.smile - self.smile_shown) * (dt * 7.0).min(1.0);
        self.step_mouth(dt, p, built);
        let steps = (dt / (1.0 / 120.0)).ceil().max(1.0) as usize;
        for _ in 0..steps {
            let sub = dt / steps as f64;
            self.step_body(sub, p, a, rig, tuning);
            self.step_physics(sub, p, a, rig, tuning);
            self.step_fb(sub, a);
            self.step_chains(sub, p, a, rig, tuning, expr);
        }
    }

    /// The torso lags the head; the chest spring lags the torso (`stepBody`).
    fn step_body(&mut self, dt: f64, p: &Params, a: &Anchors, rig: &Rig, tuning: &Tuning) {
        let b = rig.body;
        let tt = tuning.turn;
        let (ty, tr) = (p.body_x + p.angle_x * b.yaw * tt, p.body_z + p.angle_z * b.roll * tt);
        let k = (dt * 5.0).min(1.0);
        self.body.yaw += (ty - self.body.yaw) * k;
        self.body.roll += (tr - self.body.roll) * k;
        let Some(c) = a.chest else {
            self.bust.x = 0.0;
            self.bust.y = 0.0;
            return;
        };
        if b.bust <= 0.0 {
            self.bust.x = 0.0;
            self.bust.y = 0.0;
            return;
        }
        let mut o = [0.0; 2];
        body_offset(a, rig, tuning, p, &self.body, &self.bust, self.fb().as_ref(), false, c.cx, c.cy, false, &mut o);
        let inv = 1.0 / dt.max(1e-4);
        let (ax, ay) = ((o[0] - self.bust.px) * inv, (o[1] - self.bust.py) * inv); // the chest anchor's velocity
        self.bust.px = o[0];
        self.bust.py = o[1];
        let s = b.bust;
        let (k, d) = (70.0, 7.0); // ~1.3 Hz, a few soft overshoots
        self.bust.vx += (-k * self.bust.x - d * self.bust.vx - ax * 3.2 * s) * dt;
        self.bust.vy += (-k * self.bust.y - d * self.bust.vy - ay * 4.2 * s) * dt;
        self.bust.x += self.bust.vx * dt;
        self.bust.y += self.bust.vy * dt;
        let lim = 0.035 * a.head.ry * (0.5 + s);
        self.bust.x = self.bust.x.clamp(-lim, lim);
        self.bust.y = self.bust.y.clamp(-lim, lim);
    }

    /// The full-body model's motion, where the model has one (`this.fb`, `this.fbm`).
    pub fn fb(&self) -> Option<crate::fullbody::Fb<'_>> {
        Some(crate::fullbody::Fb { fb: self.fb.as_ref()?, m: &self.fbm })
    }

    /// `stepFb`: one sub-step of a full-body model's hips and hem.
    fn step_fb(&mut self, dt: f64, a: &Anchors) {
        let Some(fb) = self.fb else {
            return;
        };
        let has_hem = a.body.as_ref().is_some_and(|b| b.hem_y.is_some());
        let v = crate::fullbody::pose(&fb, self.body.roll, self.crouch, self.dip, self.move_x, a.neck_y, &mut self.fbm);
        crate::fullbody::step(&mut self.fbm, dt, &fb, self.body.yaw, self.time, a.neck_y, 1.0, self.physics, has_hem, &v);
    }

    /// The hair's chains and the long hair's swing (`stepPhysics`, `stepSway`).
    fn step_physics(&mut self, dt: f64, p: &Params, a: &Anchors, rig: &Rig, tuning: &Tuning) {
        let mut ht = [0.0; 2];
        head_xform(a, rig, tuning, p, a.head.cx, a.hair_root_y, 0.0, &mut ht);
        let inv = 1.0 / dt.max(1e-4);
        let (vx, vy) = ((ht[0] - self.last_head.0) * inv, (ht[1] - self.last_head.1) * inv);
        self.last_head = (ht[0], ht[1], p.angle_z);
        let d = rig.hair_drive.as_deref();
        if d.is_some() {
            // The pivot's acceleration, low-passed (~40 ms) so a tracked face's jitter does not shake the hair.
            let mut fp = [0.0; 2];
            head_xform(a, rig, tuning, p, a.head.cx, a.head.cy, 0.0, &mut fp);
            if !self.drive.started {
                self.drive = Drive { x: fp[0], y: fp[1], started: true, ..Drive::default() };
            }
            let ks = (dt * 25.0).min(1.0);
            let (svx, svy) = (
                self.drive.vx + ((fp[0] - self.drive.x) * inv - self.drive.vx) * ks,
                self.drive.vy + ((fp[1] - self.drive.y) * inv - self.drive.vy) * ks,
            );
            self.drive.ax += ((svx - self.drive.vx) * inv - self.drive.ax) * ks;
            self.drive.ay += ((svy - self.drive.vy) * inv - self.drive.ay) * ks;
            self.drive.x = fp[0];
            self.drive.y = fp[1];
            self.drive.vx = svx;
            self.drive.vy = svy;
        }
        let groups = [Group::HairFront, Group::HairBack, Group::HairSide];
        let count = if rig.hair.side.is_some() { 3 } else { 2 };
        let lim = a.head.ry * rig.hair_limit;
        for key in groups.into_iter().take(count) {
            let (k1, c1, g, k2, c2) = match key {
                Group::HairFront => chain_of(&rig.hair.front),
                Group::HairBack => chain_of(&rig.hair.back),
                _ => chain_of(rig.hair.side.as_ref().expect("the side chain")),
            };
            // The feel settings' two hair sliders: the side hair goes with the bangs'.
            let s = tuning.hair_back.filter(|_| key == Group::HairBack).or(tuning.hair_front).unwrap_or(tuning.hair);
            let wind = if key == Group::HairSide {
                (self.time * 1.5 + 0.7).sin() * 1.2 * s * rig.wind
            } else {
                let (rate, amount) = if key == Group::HairFront { (1.9, 0.6) } else { (1.15, 1.8) };
                (self.time * rate).sin() * amount * s * rig.wind
            };
            let gravity = -p.angle_z * 0.2 * s;
            let [x, y] = self.chains.group_mut(key);
            let mut ax = -k1 * (x.x - wind - gravity) - c1 * x.vx - vx * g * k1 * 0.06 * s;
            let mut ay = -k1 * x.y - c1 * x.vy - vy * g * k1 * 0.04 * s;
            if let Some(d) = d {
                let m = match key {
                    Group::HairFront => d[0],
                    Group::HairBack => d.get(1).copied().unwrap_or(d[0]),
                    _ => d.get(2).copied().unwrap_or(d[0]),
                } * s;
                ax -= self.drive.ax * m;
                ay -= self.drive.ay * m;
            }
            x.vx += ax * dt;
            x.vy += ay * dt;
            x.x += x.vx * dt;
            x.y += x.vy * dt;
            let (bx, by) = (-k2 * (y.x - x.x * 1.6) - c2 * y.vx, -k2 * (y.y - x.y * 1.4) - c2 * y.vy);
            y.vx += bx * dt;
            y.vy += by * dt;
            y.x += y.vx * dt;
            y.y += y.vy * dt;
            for q in [x, y] {
                q.x = q.x.clamp(-lim, lim);
                q.y = q.y.clamp(-lim * 0.6, lim * 0.6);
            }
        }
        self.step_sway(dt, p, a, rig, tuning);
    }

    /// The long hair's swing one step (`stepSway`).
    fn step_sway(&mut self, dt: f64, p: &Params, a: &Anchors, rig: &Rig, tuning: &Tuning) {
        let s = tuning.hair_back.unwrap_or(tuning.hair) * tuning.hair_sway.unwrap_or(1.0);
        let mut hp = [0.0; 2];
        let mut bp = [0.0; 2];
        head_xform(a, rig, tuning, p, a.head.cx, a.hair_root_y, 0.0, &mut hp);
        body_offset(a, rig, tuning, p, &self.body, &self.bust, self.fb().as_ref(), false, a.head.cx, a.neck_y, true, &mut bp);
        let px = 0.5 * hp[0] + 0.5 * (a.head.cx + bp[0]);
        let face = a.face[2] - a.face[0];
        // A number that is none would stay in the pendulum for good: such a step is skipped.
        if !px.is_finite() || !dt.is_finite() || !s.is_finite() || !face.is_finite() {
            return;
        }
        if ![self.sway.x, self.sway.vx, self.sway.px, self.sway.pvx, self.sway.ax].iter().all(|v| v.is_finite()) {
            self.sway = Sway::default();
        }
        let inv = 1.0 / dt.max(1e-4);
        let ks = (dt * 25.0).min(1.0);
        if !self.sway.started {
            self.sway.px = px;
            self.sway.pvx = 0.0;
            self.sway.ax = 0.0;
            self.sway.started = true;
        }
        let vx = self.sway.pvx + ((px - self.sway.px) * inv - self.sway.pvx) * ks;
        self.sway.ax += ((vx - self.sway.pvx) * inv - self.sway.ax) * ks;
        self.sway.px = px;
        self.sway.pvx = vx;
        if s == 0.0 && self.sway.x.abs() < 1e-3 && self.sway.vx.abs() < 1e-2 {
            self.sway.x = 0.0;
            self.sway.vx = 0.0;
            return;
        }
        let w = 2.0 * std::f64::consts::PI * SWAY[2];
        let a = -w * w * self.sway.x - 2.0 * SWAY[3] * w * self.sway.vx - SWAY[4] * s * self.sway.ax;
        self.sway.vx += a * dt;
        self.sway.x += self.sway.vx * dt;
        let lim = SWAY[5] * face * s.max(1.0);
        if self.sway.x.abs() > lim {
            self.sway.x = self.sway.x.signum() * lim;
            self.sway.vx = 0.0;
        }
    }

    /// The mouth's frame and its weights (`stepMouth`).
    fn step_mouth(&mut self, dt: f64, p: &Params, built: &Built) {
        let m = p.mouth_open.clamp(0.0, 1.0);
        let v = p.vowel.clamp(-1.0, 1.0);
        let (t1, t2) = (MOUTH_AT[0], MOUTH_AT[1]);
        let h = MOUTH_HYST;
        self.mouth_held += dt;
        // Loudness: closed / half / open, each step from the level shown.
        let mut amp = self.mouth_amp;
        if amp == 0.0 && m > t1 + h {
            amp = if m > t2 + h { 2.0 } else { 1.0 };
        } else if amp == 1.0 && (m < t1 - h || m > t2 + h) {
            amp = if m < t1 - h { 0.0 } else { 2.0 };
        } else if amp == 2.0 && m < t2 - h {
            amp = if m < t1 - h { 0.0 } else { 1.0 };
        }
        // Vowel: an open mouth takes the round / wide frame while the cue holds.
        let mut shape = self.mouth_shape;
        let release_vowel = match shape {
            MouthShape::Neutral => true,
            MouthShape::Round => v > -VOWEL_OUT,
            MouthShape::Wide => v < VOWEL_OUT,
        };
        if release_vowel {
            shape = if v < -VOWEL_IN {
                MouthShape::Round
            } else if v > VOWEL_IN {
                MouthShape::Wide
            } else {
                MouthShape::Neutral
            };
        }
        let vis = match shape {
            MouthShape::Neutral => None,
            MouthShape::Round => built.mouth_round,
            MouthShape::Wide => built.mouth_wide,
        };
        let shut = built.mouth_shut;
        let mut want = if amp > 0.0 { vis.unwrap_or(amp as usize) } else { amp as usize };
        if want == 0 && self.talk_left > 0.0 && let Some(shut) = shut {
            want = shut;
        }
        if want == self.mouth_frame {
            self.mouth_amp = amp;
            self.mouth_shape = shape;
        } else if self.mouth_held >= MOUTH_HOLD {
            self.mouth_frame = want;
            self.mouth_amp = amp;
            self.mouth_shape = shape;
            self.mouth_held = 0.0;
        }
        let f = self.mouth_frame;
        self.talk_left = if f > 0 && Some(f) != shut { TALK_LATCH } else { (self.talk_left - dt).max(0.0) };
        let k = (dt * 28.0).min(1.0);
        for (i, w) in self.mouth_w.iter_mut().enumerate() {
            *w += (f64::from(i == f) - *w) * k;
        }
    }

    /// The jaw drop the mouth's frames ask for (`deform()`'s `jawDrop`).
    pub fn jaw_drop(&self, p: &Params, built: &Built) -> f64 {
        let mo = p.mouth_open.clamp(0.0, 1.0);
        let mut drop = 0.0;
        for (i, w) in self.mouth_w.iter().enumerate() {
            let jaw = built.frame_jaw.get(i).copied().unwrap_or(0.0);
            if *w > 0.0 && jaw > 0.0 {
                let kind = built.frame_kind.get(i).map(|k| k.as_str()).unwrap_or("");
                let ease = match kind {
                    "half" => smooth(MOUTH_AT[0], MOUTH_AT[1], mo),
                    "open" => smooth(MOUTH_AT[1], 1.0, mo),
                    _ => smooth(MOUTH_AT[0], 1.0, mo),
                };
                let k = if kind == "half" { 0.6 + 0.4 * ease } else { 0.75 + 0.25 * ease };
                drop += *w * jaw * k;
            }
        }
        drop
    }
}

/// A chain's `[k1, c1, gain, k2, c2]` as its two springs' constants.
fn chain_of(v: &[f64]) -> (f64, f64, f64, f64, f64) {
    (v[0], v[1], v[2], v[3], v[4])
}

/// A chain's state between frames (`chainRun`): the drawn shape, where it is now, and how its root moved.
#[derive(Debug, Clone)]
pub struct ChainRun {
    /// Its definition (`rig.chains`).
    pub def: crate::model::ChainDef,
    /// The drawn shape, `m` points of `x, y`.
    pub r: Vec<f64>,
    /// Where the points are now, and a frame ago.
    pub p: Vec<f64>,
    pub q: Vec<f64>,
    /// Each segment's length, and the arc length at each point (0..1).
    pub len: Vec<f64>,
    pub s: Vec<f64>,
    /// Where each point is now from where it was drawn, and how far each segment turned.
    pub disp: Vec<f64>,
    pub beta: Vec<f64>,
    /// The root's place last frame, its velocity, and its acceleration (low-passed).
    pub w: [f64; 2],
    pub v: [f64; 2],
    pub acc: [f64; 2],
    /// The root's turn (rad) and its precomputed cos/sin for per-vertex skinning.
    pub rho: f64,
    pub cos_rho: f64,
    pub sin_rho: f64,
    pub started: bool,
    /// The wind's phase, from the id's hash.
    pub phase: f64,
    /// Whether it is moving at all this frame.
    pub moving: bool,
}

/// `chainRun`: a chain from its definition, at rest.
pub fn chain_run(def: &crate::model::ChainDef) -> ChainRun {
    let m = def.points.len();
    let mut r = Vec::with_capacity(2 * m);
    for p in &def.points {
        r.extend([p[0], p[1]]);
    }
    let mut len = vec![0.0; m];
    let mut s = vec![0.0; m];
    for j in 1..m {
        len[j] = ((r[2 * j] - r[2 * j - 2]).powi(2) + (r[2 * j + 1] - r[2 * j - 1]).powi(2)).sqrt();
        s[j] = s[j - 1] + len[j];
    }
    let total = if s[m - 1] == 0.0 { 1.0 } else { s[m - 1] };
    for j in 1..m {
        s[j] /= total;
    }
    let mut h = 0u32;
    for ch in def.id.chars() {
        h = (h.wrapping_mul(31).wrapping_add(ch as u32)) % 997;
    }
    ChainRun {
        def: def.clone(),
        p: r.clone(),
        q: r.clone(),
        r,
        len,
        s,
        disp: vec![0.0; 2 * m],
        beta: vec![0.0; m],
        w: [0.0; 2],
        v: [0.0; 2],
        acc: [0.0; 2],
        rho: 0.0,
        cos_rho: 1.0,
        sin_rho: 0.0,
        started: false,
        phase: (f64::from(h) / 997.0) * 2.0 * std::f64::consts::PI,
        moving: false,
    }
}

/// Each vertex's place on the chains it is bound to (`skinOf`): the nearest point on each chain's line, its offset
/// from there, and a weight by distance (a Gaussian of sigma, normalised over the chains).
#[derive(Debug, Clone)]
pub struct Skin {
    pub b: usize,
    pub c: Vec<u16>,
    pub seg: Vec<u16>,
    pub t: Vec<f64>,
    pub ux: Vec<f64>,
    pub uy: Vec<f64>,
    pub w: Vec<f64>,
    pub sum: Vec<f64>,
}

/// `skinOf`: `None` when the layer names no chain the model has.
pub fn skin_of(ids: Option<&Vec<String>>, rest: &[f32], runs: &[ChainRun]) -> Option<Skin> {
    let cs: Vec<usize> = ids.into_iter().flatten().filter_map(|id| runs.iter().position(|r| &r.def.id == id)).collect();
    if cs.is_empty() {
        return None;
    }
    let n = rest.len() / 2;
    let b = cs.len();
    let mut skin = Skin { b, c: vec![0; n * b], seg: vec![0; n * b], t: vec![0.0; n * b], ux: vec![0.0; n * b], uy: vec![0.0; n * b], w: vec![0.0; n * b], sum: vec![0.0; n] };
    for i in 0..n {
        let (x, y) = (f64::from(rest[2 * i]), f64::from(rest[2 * i + 1]));
        let mut sum = 0.0;
        for (bi, &ci) in cs.iter().enumerate() {
            let run = &runs[ci];
            let m = run.r.len() / 2;
            let (mut best, mut bk, mut bt) = (f64::INFINITY, 0usize, 0.0f64);
            for k in 0..m - 1 {
                let (ax, ay) = (run.r[2 * k], run.r[2 * k + 1]);
                let (dx, dy) = (run.r[2 * k + 2] - ax, run.r[2 * k + 3] - ay);
                let l2 = if dx * dx + dy * dy == 0.0 { 1.0 } else { dx * dx + dy * dy };
                let mut t = ((x - ax) * dx + (y - ay) * dy) / l2;
                // before the root and past the tip the line goes on straight
                if k > 0 {
                    t = t.max(0.0);
                }
                if k < m - 2 {
                    t = t.min(1.0);
                }
                let (px, py) = (ax + dx * t, ay + dy * t);
                let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
                if d < best {
                    best = d;
                    bk = k;
                    bt = t;
                }
            }
            let j = i * b + bi;
            let tt = bt.clamp(0.0, 1.0);
            let (px, py) = (run.r[2 * bk] + (run.r[2 * bk + 2] - run.r[2 * bk]) * tt, run.r[2 * bk + 1] + (run.r[2 * bk + 3] - run.r[2 * bk + 1]) * tt);
            let sg = run.def.sigma.unwrap_or(40.0);
            skin.c[j] = ci as u16;
            skin.seg[j] = bk as u16;
            skin.t[j] = bt;
            skin.ux[j] = x - px;
            skin.uy[j] = y - py;
            skin.w[j] = (-((best / sg).powi(2))).exp() + 1e-6;
            sum += skin.w[j];
        }
        // reach: a vertex beyond it keeps less of the chains
        let (mut near, mut reach) = (f64::INFINITY, f64::INFINITY);
        for bi in 0..b {
            let j = i * b + bi;
            skin.w[j] /= sum;
            let run = &runs[skin.c[j] as usize];
            if let Some(r) = run.def.reach {
                reach = reach.min(r);
            }
            near = near.min((skin.ux[j].powi(2) + skin.uy[j].powi(2)).sqrt());
        }
        if reach < f64::INFINITY {
            let k = 1.0 - smooth(reach, 1.6 * reach, near);
            for bi in 0..b {
                skin.w[i * b + bi] *= k;
            }
        }
        for bi in 0..b {
            skin.sum[i] += skin.w[i * b + bi];
        }
    }
    Some(skin)
}

/// `skinOffset`: a vertex's offset from the chains bending it (world px).
pub fn skin_offset(skin: &Skin, i: usize, runs: &[ChainRun], out: &mut [f64; 2]) {
    let (mut ox, mut oy) = (0.0, 0.0);
    if skin.sum[i] < 1e-4 {
        out[0] = 0.0;
        out[1] = 0.0;
        return;
    }
    for b in 0..skin.b {
        let j = i * skin.b + b;
        let run = &runs[skin.c[j] as usize];
        if !run.moving {
            continue;
        }
        let k = skin.seg[j] as usize;
        let t = skin.t[j];
        // before the root the rope has not moved; past the tip it goes on as the last segment does
        let e = if t < 0.0 { 0.0 } else { 1.0 };
        let tt = t.clamp(0.0, 1.0);
        let dx = (run.disp[2 * k] + (run.disp[2 * k + 2] - run.disp[2 * k]) * tt) * e;
        let dy = (run.disp[2 * k + 1] + (run.disp[2 * k + 3] - run.disp[2 * k + 1]) * tt) * e;
        let be = (run.beta[k] + (run.beta[k + 1] - run.beta[k]) * tt) * e;
        let (c, s) = (be.cos(), be.sin());
        let (ux, uy) = (skin.ux[j], skin.uy[j]);
        let lx = dx + ux * c - uy * s - ux;
        let ly = dy + ux * s + uy * c - uy;
        let (cr, sr) = (run.cos_rho, run.sin_rho); // the root's frame is turned with the head / torso
        ox += skin.w[j] * (lx * cr - ly * sr);
        oy += skin.w[j] * (lx * sr + ly * cr);
    }
    out[0] = ox;
    out[1] = oy;
}

/// `chainRoot`: where a chain's root is in the world and how far its frame is turned (rad), into `out`.
#[allow(clippy::too_many_arguments)]
fn chain_root(
    def: &crate::model::ChainDef,
    p: &Params,
    a: &Anchors,
    rig: &Rig,
    tuning: &Tuning,
    body: &Body,
    bust: &Bust,
    nb: [f64; 2],
    fb: Option<&crate::fullbody::Fb>,
    out: &mut [f64; 3],
) {
    let (rx, ry) = (def.points[0][0], def.points[0][1]);
    if def.attach.as_deref() == Some("body") {
        let mut b = [0.0; 2];
        body_offset(a, rig, tuning, p, body, bust, fb, false, rx, ry, true, &mut b);
        out[0] = rx + b[0];
        out[1] = ry + b[1];
        // the torso's lean there, as bodyOffset turns it (a full-body model: the waist's and the ankles' turns)
        out[2] = fb.map_or(body.roll * std::f64::consts::PI / 180.0 * smooth(a.bottom_y, a.neck_y, ry), |f| f.turn(ry));
    } else {
        let mut h = [0.0; 2];
        head_xform(a, rig, tuning, p, rx, ry, def.depth.unwrap_or(0.0), &mut h);
        out[0] = h[0] + nb[0];
        out[1] = h[1] + nb[1];
        out[2] = p.angle_z * std::f64::consts::PI / 180.0 * rig.roll * tuning.turn;
    }
}

impl Sim {
    /// `stepChains`: every chain one step — a verlet rope pulled toward its drawn shape, thrown by its root's
    /// acceleration, its segments kept at length.
    pub fn step_chains(&mut self, dt: f64, p: &Params, a: &Anchors, rig: &Rig, tuning: &Tuning, expr: &std::collections::BTreeMap<String, f64>) {
        if self.runs.is_empty() || dt <= 0.0 {
            return;
        }
        let mut nb = [0.0; 2];
        body_offset(a, rig, tuning, p, &self.body, &self.bust, self.fb().as_ref(), false, a.head.cx, a.neck_y, true, &mut nb);
        let g = self.physics * tuning.hair_back.unwrap_or(tuning.hair);
        let (body, bust) = (self.body, self.bust);
        let fb = self.fb.as_ref().map(|fb| crate::fullbody::Fb { fb, m: &self.fbm });
        let time = self.time;
        let smile = self.smile_shown;
        let runs = &mut self.runs;
        let mut r = [0.0; 3];
        for i in 0..runs.len() {
            let run = &mut runs[i];
            let def = &run.def;
            let m = run.r.len() / 2;
            chain_root(def, p, a, rig, tuning, &body, &bust, nb, fb.as_ref(), &mut r);
            if !run.started {
                run.w = [r[0], r[1]];
                run.v = [0.0; 2];
                run.acc = [0.0; 2];
                run.started = true;
            }
            let (vx, vy) = ((r[0] - run.w[0]) / dt, (r[1] - run.w[1]) / dt);
            let (ax, ay) = ((vx - run.v[0]) / dt, (vy - run.v[1]) / dt);
            run.w = [r[0], r[1]];
            run.v = [vx, vy];
            run.rho = r[2];
            let (sr_pos, cr_pos) = run.rho.sin_cos();
            run.cos_rho = cr_pos;
            run.sin_rho = sr_pos;
            let ks = (dt * 30.0).min(1.0); // one frame's jitter in the root is not a throw
            run.acc[0] += (ax - run.acc[0]) * ks;
            run.acc[1] += (ay - run.acc[1]) * ks;
            let (cr, sr) = (cr_pos, -sr_pos);
            let (lax, lay) = (run.acc[0] * cr - run.acc[1] * sr, run.acc[0] * sr + run.acc[1] * cr);
            let mut bias = 0.0;
            for (k, v) in def.bias.iter().flatten() {
                bias += v * if k == "smile" { smile } else { expr.get(k).copied().unwrap_or(0.0) };
            }
            let turn = -run.rho * def.hang + bias * std::f64::consts::PI / 180.0;
            let (ct, st) = (turn.cos(), turn.sin());
            let wt = 2.0 * std::f64::consts::PI * def.freq.unwrap_or(0.5) * time + run.phase;
            let wind = def.wind * g * rig.wind * (wt.sin() + 0.4 * (1.7 * wt + 2.0 * run.phase).sin());
            let damp = (1.0 - def.damp * dt).max(0.0);
            for j in 1..m {
                let k = def.k[0] + (def.k[1] - def.k[0]) * run.s[j];
                let (tx, ty) = (run.r[2 * j] - run.r[0], run.r[2 * j + 1] - run.r[1]);
                let (gx, gy) = (run.r[0] + tx * ct - ty * st + wind * run.s[j], run.r[1] + tx * st + ty * ct);
                let (fx, fy) = (k * (gx - run.p[2 * j]) - def.drive * g * lax, k * (gy - run.p[2 * j + 1]) - def.drive * g * lay);
                let (nx, ny) = (run.p[2 * j] + (run.p[2 * j] - run.q[2 * j]) * damp + fx * dt * dt, run.p[2 * j + 1] + (run.p[2 * j + 1] - run.q[2 * j + 1]) * damp + fy * dt * dt);
                run.q[2 * j] = run.p[2 * j];
                run.q[2 * j + 1] = run.p[2 * j + 1];
                run.p[2 * j] = nx;
                run.p[2 * j + 1] = ny;
            }
            // the segments keep their length, the root pinned; no joint wanders further than limit
            let lim = def.limit.unwrap_or(f64::INFINITY);
            for j in 1..m {
                let (dx, dy) = (run.p[2 * j] - run.p[2 * j - 2], run.p[2 * j + 1] - run.p[2 * j - 1]);
                let l = if dx * dx + dy * dy == 0.0 { 1.0 } else { (dx * dx + dy * dy).sqrt() };
                run.p[2 * j] = run.p[2 * j - 2] + (dx / l) * run.len[j];
                run.p[2 * j + 1] = run.p[2 * j - 1] + (dy / l) * run.len[j];
                let (ex, ey) = (run.p[2 * j] - run.r[2 * j], run.p[2 * j + 1] - run.r[2 * j + 1]);
                let e = (ex * ex + ey * ey).sqrt();
                if e > lim {
                    run.p[2 * j] = run.r[2 * j] + (ex * lim) / e;
                    run.p[2 * j + 1] = run.r[2 * j + 1] + (ey * lim) / e;
                }
            }
            let mut mv = 0.0f64;
            for j in 0..m {
                run.disp[2 * j] = run.p[2 * j] - run.r[2 * j];
                run.disp[2 * j + 1] = run.p[2 * j + 1] - run.r[2 * j + 1];
                mv = mv.max(run.disp[2 * j].abs()).max(run.disp[2 * j + 1].abs());
            }
            run.moving = mv > 1e-3;
            // how far each segment turned, then per joint; the root joint does not turn
            run.beta[0] = 0.0;
            let mut prev_al = 0.0;
            for k in 0..m - 1 {
                let (rx, ry) = (run.r[2 * k + 2] - run.r[2 * k], run.r[2 * k + 3] - run.r[2 * k + 1]);
                let (cx, cy) = (run.p[2 * k + 2] - run.p[2 * k], run.p[2 * k + 3] - run.p[2 * k + 1]);
                let cur_al = (rx * cy - ry * cx).atan2(rx * cx + ry * cy);
                if k > 0 {
                    run.beta[k] = 0.5 * (prev_al + cur_al);
                }
                prev_al = cur_al;
            }
            run.beta[m - 1] = prev_al;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn built() -> Built {
        let def = crate::load::tests::test_model_def("T", 64.0);
        Built {
            soft: Vec::new(),
            chain_runs: Vec::new(),
            chain_skin: Vec::new(),
            soft_parts: Vec::new(),
            def,
            meshes: Vec::new(),
            bangs_depth: 0.0,
            frame_jaw: vec![0.0, 1.0, 2.0],
            frame_kind: vec!["closed".into(), "half".into(), "open".into()],
            mouth_round: None,
            mouth_wide: None,
            mouth_shut: None,
            draw: Vec::new(),
            nasal: Default::default(),
        }
    }

    #[test]
    fn a_mouth_opens_through_the_levels_and_holds_its_frame() {
        let built = built();
        let mut sim = Sim::new(3);
        let p = Params { mouth_open: 1.0, ..Default::default() };
        sim.step_mouth(0.016, &p, &built);
        assert_eq!(sim.mouth_frame, 2); // the hold is already spent: the frame comes at once
        for _ in 0..10 {
            sim.step_mouth(0.016, &p, &built);
        }
        assert_eq!(sim.mouth_frame, 2);
        assert!(sim.mouth_w[2] > 0.9);
        assert!(sim.jaw_drop(&p, &built) > 1.0);
    }

    #[test]
    fn the_jaw_is_still_while_the_mouth_is_shut() {
        let built = built();
        let sim = Sim::new(3);
        let p = Params::default();
        assert_eq!(sim.jaw_drop(&p, &built), 0.0);
    }
}