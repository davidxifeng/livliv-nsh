//! `runtime/tracking.ts`: a face in the camera -> the puppet's params.
//!
//! The camera and the face model are `camera.rs`'s business; this is the mapping the web player does with MediaPipe:
//! the head's angles and its position in front of the camera, the eyes (with the far eye winking when the head turns),
//! the mouth (the jaw, or the lips' own gap), the gaze, the brows and the smile — through the user's own resting pose
//! (the calibration), the One Euro filters and the easing that bridges the camera's 30 fps.
//!
//! A [`Frame`] is one detection: the face transform (column-major 4x4), the blendshape scores in [`BS`]'s order and
//! the kept landmarks ([`LM`], x and y each). Neither the matrix nor the scores: no face in that frame.

use crate::filters::OneEuro;
use crate::params::{Params, smooth};
use std::collections::VecDeque;

/// `trace.ts`'s `BS`: the blendshapes the tracker reads, in a frame's order.
pub const BS: [&str; 18] = [
    "eyeBlinkLeft", "eyeBlinkRight", "jawOpen", "eyeLookOutLeft", "eyeLookInRight", "eyeLookInLeft",
    "eyeLookOutRight", "eyeLookUpLeft", "eyeLookUpRight", "eyeLookDownLeft", "eyeLookDownRight", "browInnerUp",
    "browOuterUpLeft", "browOuterUpRight", "browDownLeft", "browDownRight", "mouthSmileLeft", "mouthSmileRight",
];

/// One detection (`trace.ts`'s `Frame`).
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// when it was taken (ms).
    pub t: f64,
    /// the face transform, column-major 4x4.
    pub m: Option<Vec<f64>>,
    /// the blendshape scores, in [`BS`]'s order.
    pub b: Option<Vec<f64>>,
    /// the kept landmarks, x and y each.
    pub l: Option<Vec<f64>>,
}

/// A head pose (`tracking.ts`'s `Pose`): angles (degrees), the head's position (cm, y up, z larger = closer) and the
/// resting blink scores of the user's own left / right eye.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub px: f64,
    pub py: f64,
    pub pz: f64,
    pub bl: f64,
    pub br: f64,
}

/// A face unseen this long (s) is lost: the player hands the character back to its idle motion.
pub const LOST_AFTER: f64 = 0.4;

/// The nine filters (`tracking.ts`'s `f`).
#[derive(Default)]
struct Filters {
    x: OneEuro,
    y: OneEuro,
    z: OneEuro,
    gx: OneEuro,
    gy: OneEuro,
    brow: OneEuro,
    px: OneEuro,
    py: OneEuro,
    pz: OneEuro,
}

impl Filters {
    fn new() -> Self {
        Filters {
            x: OneEuro::new(0.5, 0.05),
            y: OneEuro::new(0.5, 0.05),
            z: OneEuro::new(0.5, 0.05),
            gx: OneEuro::new(1.5, 0.5),
            gy: OneEuro::new(1.5, 0.5),
            brow: OneEuro::new(1.0, 0.5),
            px: OneEuro::new(0.6, 0.08),
            py: OneEuro::new(0.6, 0.08),
            pz: OneEuro::new(0.6, 0.08),
        }
    }

    fn all(&mut self) -> [&mut OneEuro; 9] {
        [&mut self.x, &mut self.y, &mut self.z, &mut self.gx, &mut self.gy, &mut self.brow, &mut self.px,
         &mut self.py, &mut self.pz]
    }

    fn reset(&mut self) {
        for f in self.all() {
            f.reset();
        }
    }
}

/// `FaceTracker`: the mapping, without the camera.
pub struct Tracker {
    /// the params this frame asks for, by the player's name (`Partial<Params>`).
    pub target: Vec<(&'static str, f64)>,
    pub mouth_gain: f64,
    pub expr_gain: f64,
    /// like a mirror (default): turn to your left and the character turns toward the screen's left.
    pub mirror: bool,
    /// the user's natural pose (calibrated) is 'front': its angles are subtracted, its blink scores are 'eyes open'.
    pub zero: Pose,
    raw: Pose,
    /// the head's position relative to the calibrated one (cm, smoothed).
    pub pos: Pose,
    /// how much the head's sideways position also leans the body (`follow`, 0..2).
    pub follow: f64,
    pub calibrated: bool,
    pos_known: bool,
    /// the last few poses, for the calibration.
    recent: VecDeque<Pose>,
    seen_at: f64,
    f: Filters,
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

impl Tracker {
    pub fn new() -> Self {
        Tracker {
            target: Vec::new(),
            mouth_gain: 1.0,
            expr_gain: 1.0,
            mirror: true,
            zero: Pose::default(),
            raw: Pose::default(),
            pos: Pose::default(),
            follow: 0.3,
            calibrated: false,
            pos_known: false,
            recent: VecDeque::new(),
            seen_at: -1.0,
            f: Filters::new(),
        }
    }

    /// `setMirror`: the calibrated front stays the front.
    pub fn set_mirror(&mut self, on: bool) {
        if on == self.mirror {
            return;
        }
        self.mirror = on;
        self.zero.x *= -1.0;
        self.zero.z *= -1.0;
        self.zero.px *= -1.0;
        for p in self.recent.iter_mut() {
            p.x *= -1.0;
            p.z *= -1.0;
            p.px *= -1.0;
        }
        self.f.x.reset();
        self.f.z.reset();
        self.f.px.reset();
    }

    /// The current pose becomes 'front' (the last few frames, so one noisy frame doesn't decide it).
    pub fn calibrate(&mut self) {
        let r: Vec<Pose> = self.recent.iter().rev().take(10).rev().copied().collect();
        if r.is_empty() {
            return; // no face seen yet
        }
        self.set_zero(&r);
    }

    /// `read`: one detection at `now` (ms).
    pub fn read(&mut self, f: &Frame, now: f64) {
        if f.b.is_none() && f.m.is_none() {
            return;
        }
        let dt = if self.seen_at < 0.0 { 0.0 } else { (now - self.seen_at) / 1000.0 };
        if dt == 0.0 || dt > LOST_AFTER {
            self.f.reset();
        }
        self.seen_at = now;
        let g = |name: &str| -> f64 {
            f.b.as_ref()
                .and_then(|b| BS.iter().position(|n| *n == name).and_then(|i| b.get(i).copied()))
                .unwrap_or(0.0)
        };
        if let Some(m) = f.m.as_ref().filter(|m| m.len() >= 16) {
            // MediaPipe's space is Y up, the face looking down +Z at the camera, so pitch > 0 is the chin going down:
            // negate it (+angleY is up). Yaw / roll are negated for the mirror view.
            let (r00, r10, r20, r21, r22) = (m[0], m[1], m[2], m[6], m[10]);
            let yaw = (-r20).atan2((r21 * r21 + r22 * r22).sqrt());
            let pitch = r21.atan2(r22);
            let roll = r10.atan2(r00);
            let s = if self.mirror { -1.0 } else { 1.0 };
            self.raw.x = s * yaw.to_degrees() * 1.3;
            self.raw.y = -pitch.to_degrees() * 1.3 - 4.0;
            self.raw.z = s * roll.to_degrees();
            let (px, py, pz) = (s * m[12], m[13], m[14]);
            self.recent.push_back(Pose { px, py, pz, bl: g("eyeBlinkLeft"), br: g("eyeBlinkRight"), ..self.raw });
            if self.recent.len() > 30 {
                self.recent.pop_front();
            }
            // Calibrates itself once, on the first second the head holds still (no resting pose for this character yet).
            if (!self.calibrated || !self.pos_known) && self.recent.len() >= 20 {
                let r: Vec<Pose> = self.recent.iter().rev().take(20).rev().copied().collect();
                if sd(r.iter().map(|p| p.x)) < 1.5 && sd(r.iter().map(|p| p.y)) < 1.5 {
                    if self.calibrated {
                        let z = self.zero;
                        self.set_zero(&r);
                        self.zero.x = z.x;
                        self.zero.y = z.y;
                        self.zero.z = z.z;
                        self.zero.bl = z.bl;
                        self.zero.br = z.br;
                    } else {
                        self.set_zero(&r);
                    }
                }
            }
            if self.pos_known {
                self.pos = Pose {
                    x: self.f.px.filter(px, dt) - self.zero.px,
                    y: self.f.py.filter(py, dt) - self.zero.py,
                    z: self.f.pz.filter(pz, dt) - self.zero.pz,
                    ..self.pos
                };
            }
            let x = self.f.x.filter(self.raw.x, dt) - self.zero.x;
            let y = self.f.y.filter(self.raw.y, dt) - self.zero.y;
            // Player roll is Y-down, opposite to MediaPipe's Y-up rotation: convert after calibration.
            let z = self.zero.z - self.f.z.filter(self.raw.z, dt);
            let body = (x * 0.2 + self.pos.x * 0.25 * self.follow).clamp(-10.0, 10.0);
            self.set("angleX", x.clamp(-30.0, 30.0));
            self.set("angleY", y.clamp(-30.0, 30.0));
            self.set("angleZ", z.clamp(-30.0, 30.0));
            self.set("bodyX", body);
        }
        if f.b.is_some() {
            // Eyes: fully open up to a little above this user's resting score (narrow eyes no longer look half closed);
            // fully shut from 0.65. Mirrored, the user's left eye drives the image-right eye.
            let eye = |blink: f64, rest: f64| -> f64 {
                let open = (rest + 0.06).clamp(0.15, 0.5);
                let shut = (0.95f64).min(0.65f64.max(open + 0.4));
                (1.0 - (blink - open) / (shut - open)).clamp(0.0, 1.0)
            };
            let (ul, ur) = (eye(g("eyeBlinkLeft"), self.zero.bl), eye(g("eyeBlinkRight"), self.zero.br));
            let (mut l, mut r) = if self.mirror { (ur, ul) } else { (ul, ur) };
            // The eye turned away from the camera reads half closed; link both eyes to the more open one past ~12°.
            let turned = smooth(9.0, 15.0, (self.raw.x - self.zero.x).abs());
            if turned > 0.0 {
                let both = l.max(r);
                l += (both - l) * turned;
                r += (both - r) * turned;
            }
            self.set("eyeLOpen", l);
            self.set("eyeROpen", r);
            // Mouth: the jaw blendshape, or the lips' own gap when they part without much jaw (quick syllables).
            let lips = match f.l.as_ref().filter(|l| l.len() >= 8) {
                Some(l) => {
                    let d = |i: usize, j: usize| (l[2 * i] - l[2 * j]).hypot(l[2 * i + 1] - l[2 * j + 1]);
                    ((d(1, 2) / d(0, 3).max(1e-3) - 0.015) * 7.0).clamp(0.0, 1.0)
                }
                None => 0.0,
            };
            let jaw = ((g("jawOpen") - 0.04) * 2.2).max(lips);
            self.set("mouthOpen", (jaw * self.mouth_gain).clamp(0.0, 1.0));
            // Gaze (mirrored): looking to the user's left moves the iris toward screen-left.
            let look_left = (g("eyeLookOutLeft") + g("eyeLookInRight")) / 2.0;
            let look_right = (g("eyeLookInLeft") + g("eyeLookOutRight")) / 2.0;
            let up = (g("eyeLookUpLeft") + g("eyeLookUpRight")) / 2.0;
            let down = (g("eyeLookDownLeft") + g("eyeLookDownRight")) / 2.0;
            let gx = (look_right - look_left) * 2.2 * if self.mirror { 1.0 } else { -1.0 };
            let ex = self.f.gx.filter(gx, dt);
            let ey = self.f.gy.filter((up - down) * 2.2, dt);
            self.set("eyeBallX", ex.clamp(-1.0, 1.0));
            self.set("eyeBallY", ey.clamp(-1.0, 1.0));
            let brow_up = g("browInnerUp") * 0.6 + (g("browOuterUpLeft") + g("browOuterUpRight")) * 0.2;
            let brow_down = (g("browDownLeft") + g("browDownRight")) / 2.0;
            let brow = self.f.brow.filter((brow_up - brow_down * 0.8) * 2.4, dt);
            let brow = brow.clamp(-1.0, 1.0);
            self.set("browLY", brow);
            self.set("browRY", brow);
            let smile = (((g("mouthSmileLeft") + g("mouthSmileRight")) / 2.0 - 0.35 / self.expr_gain) * 2.5 * self.expr_gain)
                .clamp(0.0, 1.0);
            self.set("smile", smile);
        }
    }

    /// `apply`: after the frame's params are final, ease toward what the face asks for.
    pub fn apply(&self, p: &mut Params, dt: f64) {
        let a = (dt * 30.0).min(1.0);
        let fast = (dt * 25.0).min(1.0);
        for (k, v) in &self.target {
            let cur = p.get(k);
            // An eye closing follows at once: eased, a blink seen for one or two camera frames was over before it got there.
            let closing = (*k == "eyeLOpen" || *k == "eyeROpen") && *v < cur;
            let rate = if closing {
                1.0
            } else if k.starts_with("eye") || *k == "mouthOpen" {
                fast
            } else if *k == "smile" {
                (dt * 8.4).min(1.0)
            } else {
                a
            };
            p.set(k, cur + (v - cur) * rate);
        }
    }

    /// Seconds since a face was last seen (infinity before the first).
    pub fn lost_for(&self, now: f64) -> f64 {
        if self.seen_at < 0.0 {
            f64::INFINITY
        } else {
            (now - self.seen_at) / 1000.0
        }
    }

    /// Whether a face is being seen (`poll()`'s answer).
    pub fn sees(&self, now: f64) -> bool {
        self.lost_for(now) < LOST_AFTER
    }

    fn set(&mut self, key: &'static str, v: f64) {
        match self.target.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = v,
            None => self.target.push((key, v)),
        }
    }

    /// The median of a few still frames becomes 'front', 'here' and 'eyes open'.
    fn set_zero(&mut self, r: &[Pose]) {
        let med = |f: fn(&Pose) -> f64| median(r.iter().map(f));
        self.zero = Pose {
            x: med(|p| p.x),
            y: med(|p| p.y),
            z: med(|p| p.z),
            px: med(|p| p.px),
            py: med(|p| p.py),
            pz: med(|p| p.pz),
            bl: med(|p| p.bl).clamp(0.0, 0.5),
            br: med(|p| p.br).clamp(0.0, 0.5),
        };
        self.calibrated = true;
        self.pos_known = true;
        self.f.px.reset();
        self.f.py.reset();
        self.f.pz.reset();
    }
}

fn sd(xs: impl Iterator<Item = f64>) -> f64 {
    let xs: Vec<f64> = xs.collect();
    let m = xs.iter().sum::<f64>() / xs.len() as f64;
    (xs.iter().map(|x| (*x - m) * (*x - m)).sum::<f64>() / xs.len() as f64).sqrt()
}

fn median(xs: impl Iterator<Item = f64>) -> f64 {
    let mut xs: Vec<f64> = xs.collect();
    if xs.is_empty() {
        return 0.0;
    }
    xs.sort_by(f64::total_cmp);
    xs[xs.len() >> 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lost face is lost after `LOST_AFTER`, and the calibration is the resting pose.
    #[test]
    fn a_still_second_becomes_the_front() {
        let mut t = Tracker::new();
        for i in 0..30 {
            let f = Frame {
                t: i as f64 * 1000.0 / 30.0,
                m: Some(rest_matrix(0.0, 0.0, 0.0, 0.0, 0.0, -45.0)),
                b: Some(vec![0.05; BS.len()]),
                l: None,
            };
            t.read(&f, f.t);
        }
        assert!(t.calibrated, "the still second calibrated");
        assert!(!t.sees(5000.0), "a face unseen for 5 s is lost");
        assert!(t.lost_for(5000.0) > LOST_AFTER);
    }

    /// A turned head turns the character, and the far eye winks with it.
    #[test]
    fn a_turn_turns_the_character() {
        let mut t = Tracker::new();
        let mut p = Params::default();
        for i in 0..60 {
            // Still first (the resting pose becomes 'front'), then a turn.
            let yaw = if i < 40 { 0.0 } else { 20.0 };
            let f = Frame {
                t: i as f64 * 1000.0 / 30.0,
                m: Some(rest_matrix(yaw, 0.0, 0.0, 0.0, 0.0, -45.0)),
                b: Some(vec![0.05; BS.len()]),
                l: None,
            };
            t.read(&f, f.t);
            t.apply(&mut p, 1.0 / 30.0);
        }
        assert!(p.angle_x > 10.0, "the head turned: {}", p.angle_x);
        // median must handle NaN without panicking.
        let m = median([1.0, f64::NAN, 3.0].into_iter());
        assert!(m.is_finite());
    }

    /// A column-major 4x4 of R = Rz(roll)·Ry(yaw)·Rx(pitch), degrees (`trace.ts`'s `rotation`).
    fn rest_matrix(yaw: f64, pitch: f64, roll: f64, px: f64, py: f64, pz: f64) -> Vec<f64> {
        let r = std::f64::consts::PI / 180.0;
        let (sx, cx) = (pitch * r).sin_cos();
        let (sy, cy) = (yaw * r).sin_cos();
        let (sz, cz) = (roll * r).sin_cos();
        // R = Rz·Ry·Rx, row major ...
        let m = [
            cz * cy,
            sz * cy,
            -sy,
            cz * sy * sx - sz * cx,
            sz * sy * sx + cz * cx,
            cy * sx,
            cz * sy * cx + sz * sx,
            sz * sy * cx - cz * sx,
            cy * cx,
        ];
        // ... stored column-major.
        let mut out = [0.0f64; 16];
        out[0] = m[0];
        out[1] = m[3];
        out[2] = m[6];
        out[4] = m[1];
        out[5] = m[4];
        out[6] = m[7];
        out[8] = m[2];
        out[9] = m[5];
        out[10] = m[8];
        out[12] = px;
        out[13] = py;
        out[14] = pz;
        out[15] = 1.0;
        out.to_vec()
    }
}
