//! `fullbody.ts`: a full-body model's geometry — the hips' midpoint (the upper body turns about it), the higher
//! ankle's height (below it the feet stay), the ankles' midpoint (the figure sways about it), the ground line, the
//! face width (the unit of every band) and the knees' height (the knee shot). The motion is `pose()` and `step()`.

use crate::model::Anchors;

/// A full-body model's geometry (`FullBody`), worked out once at load.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FullBody {
    /// The hips' midpoint.
    pub hx: f64,
    pub hy: f64,
    /// The higher ankle's height.
    pub ankle_y: f64,
    /// The ankles' midpoint.
    pub ax: f64,
    pub ay: f64,
    /// The face's width, the unit of every band.
    pub fw: f64,
    /// The head-and-chest frame's size, the unit of the moves.
    pub uw: f64,
    pub uh: f64,
    /// The knees' height.
    pub knee_y: f64,
}

/// `fullBody`: the model's geometry, `None` when it has no body.
pub fn full_body(a: &Anchors, canvas: [f64; 2]) -> Option<FullBody> {
    let b = a.body.as_ref()?;
    let fw = (a.face[2] - a.face[0]).max(1.0);
    let (hx, hy) = ((b.hip_l[0] + b.hip_r[0]) / 2.0, (b.hip_l[1] + b.hip_r[1]) / 2.0);
    let ankle_y = (hy + 1.0).max(b.ankle_l[1].min(b.ankle_r[1]));
    let (ax, ay) = ((b.ankle_l[0] + b.ankle_r[0]) / 2.0, (b.ankle_l[1] + b.ankle_r[1]) / 2.0);
    let f = a.frame.unwrap_or([0.0, 0.0, canvas[0], canvas[1]]);
    let knees: Vec<f64> = [b.knee_l, b.knee_r]
        .iter()
        .flatten()
        .filter(|k| k[2] >= 0.3 && k[1] > hy && k[1] < ankle_y)
        .map(|k| k[1])
        .collect();
    let knee_y = if knees.is_empty() {
        hy + 0.5 * (ankle_y - hy)
    } else {
        knees.iter().sum::<f64>() / knees.len() as f64
    };
    Some(FullBody { hx, hy, ankle_y, ax, ay, fw, uw: f[2] - f[0], uh: f[3] - f[1], knee_y })
}

/// The lean the whole figure takes as a sway from the ankles (`FB_ANKLE`): a rigid turn about the ankles' midpoint.
pub const ANKLE: f64 = 0.5;
/// The half-body follow (the lean, the turn-follow slide) is tuned on a chest-up picture; a whole figure takes this
/// share of it (`FB_GAIN`).
pub const GAIN: f64 = 0.7;
/// The waist band, in face widths either side of the hips' midpoint (`FB_WAIST`).
pub const WAIST: f64 = 0.5;
/// The ankle band, in face widths above the higher ankle (`FB_ANKLE_BAND`).
pub const ANKLE_BAND: [f64; 2] = [0.0, 0.3];
/// How far the webcam's sideways move may sway the figure, in degrees (`FB_CAM_SWAY`).
pub const CAM_SWAY: f64 = 3.0;
/// The hips' spring (`FB_HIP_*`): they follow the upper body, shift their weight, and tilt with how far off centre.
pub const HIP_SLIDE: f64 = 0.7;
pub const HIP_BACK: f64 = 0.35;
pub const HIP_IDLE: f64 = 0.035;
pub const HIP_K: f64 = 9.0;
pub const HIP_C: f64 = 4.2;
pub const HIP_REACH: f64 = 0.11;
pub const HIP_TILT: f64 = 2.2 * std::f64::consts::PI / 180.0;
pub const SHOULDER_ANSWER: f64 = 0.5;
/// The hem's spring (`FB_HEM_*`): it hangs behind the hips and the sway, with a little wind.
pub const HEM_LAG: f64 = 0.4;
pub const HEM_K: f64 = 16.0;
pub const HEM_C: f64 = 3.2;
pub const HEM_WIND: f64 = 0.018;
pub const HEM_MAX: f64 = 0.3;

/// A full-body model's pose (`pv`): the waist's and the ankles' turns, and the shifts, in model px and rad.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    pub aw: f64,
    pub cw: f64,
    pub sw: f64,
    pub aa: f64,
    pub ca: f64,
    pub sa: f64,
    pub x: f64,
    pub y: f64,
    pub dip: f64,
}

/// A full-body model's springs (`fbm`): the hips' shift and tilt, the hem's lag, and the pose they make.
#[derive(Clone, Copy, Debug, Default)]
pub struct Motion {
    pub hs: f64,
    pub hv: f64,
    pub tilt: f64,
    pub tan_tilt: f64,
    pub hem: f64,
    pub hem_v: f64,
    pub breath: f64,
    pub pose: Pose,
    /// What `pose` was made of (`fbPose`'s cache): roll, crouch, dip, move.x, hs, tilt.
    made: (f64, f64, f64, f64, f64, f64),
}

/// What a full-body model's motion needs of a frame: `this.fb` and `this.fbm`.
#[derive(Clone, Copy)]
pub struct Fb<'a> {
    /// The model's geometry.
    pub fb: &'a FullBody,
    /// Its springs, as they stand now.
    pub m: &'a Motion,
}

impl<'a> Fb<'a> {
    /// How far the body is turned at height y (rad) (`fbTurn`).
    pub fn turn(&self, y: f64) -> f64 {
        self.fb.turn(y, &self.m.pose)
    }
}

impl FullBody {
    /// `fbWaist`: the weight of the waist's turn (and the talking dip) at height y: 0 below the band, 1 above.
    pub fn waist(&self, y: f64) -> f64 {
        crate::params::smooth(self.hy + WAIST * self.fw, self.hy - WAIST * self.fw, y)
    }

    /// `fbAnkle`: the weight of the sway from the ankles at height y: 0 at the ankles, 1 above the band.
    pub fn ankle(&self, y: f64) -> f64 {
        crate::params::smooth(self.ankle_y - ANKLE_BAND[0] * self.fw, self.ankle_y - ANKLE_BAND[1] * self.fw, y)
    }

    /// `fbTurn`: how far the body is turned at height y (rad).
    pub fn turn(&self, y: f64, p: &Pose) -> f64 {
        p.aw * self.waist(y) + p.aa * self.ankle(y)
    }

}

/// `fbPose`: the pose the springs and the params make, worked out again only when what it is made of changed.
pub fn pose(fb: &FullBody, roll: f64, crouch: f64, dip: f64, move_x: f64, neck_y: f64, m: &mut Motion) -> Pose {
    if m.made == (roll, crouch, dip, move_x, m.hs, m.tilt) {
        return m.pose;
    }
    let lean = roll * GAIN * std::f64::consts::PI / 180.0;
    let lim = CAM_SWAY * std::f64::consts::PI / 180.0;
    // a soft limit: a hard one stopped the sway dead at 3 degrees while the head still turned
    let cam = lim * (move_x * fb.uw).atan2((fb.ankle_y - neck_y).max(1.0)).tanh();
    let aw = lean * (1.0 - ANKLE) - SHOULDER_ANSWER * m.tilt;
    let aa = lean * ANKLE + cam;
    m.made = (roll, crouch, dip, move_x, m.hs, m.tilt);
    m.pose = Pose { aw, cw: aw.cos(), sw: aw.sin(), aa, ca: aa.cos(), sa: aa.sin(), x: m.hs, y: -crouch * fb.uh, dip: -dip * fb.uh };
    m.pose
}

/// `stepFb`: one sub-step of the hips' and the hem's springs (`physics` scales all of it; 0: they rest).
#[allow(clippy::too_many_arguments)]
pub fn step(m: &mut Motion, dt: f64, fb: &FullBody, body_yaw: f64, time: f64, neck_y: f64, idle: f64, physics: f64, has_hem: bool, p: &Pose) {
    let fw = fb.fw;
    let slide = (body_yaw / 30.0) * GAIN * 1.4 * fw * 0.16;
    let lean_move = p.aw.sin() * (fb.hy - neck_y);
    let sway = (time * 2.0 * std::f64::consts::PI / 8.6).sin() * 0.75 + (time * 2.0 * std::f64::consts::PI / 3.9 + 1.1).sin() * 0.25;
    let target = physics * (HIP_SLIDE * slide - HIP_BACK * lean_move + idle * HIP_IDLE * fw * sway);
    m.hv += (-HIP_K * (m.hs - target) - HIP_C * m.hv) * dt;
    m.hs += m.hv * dt;
    m.tilt = -HIP_TILT * (m.hs / (HIP_REACH * fw)).clamp(-1.2, 1.2);
    m.tan_tilt = m.tilt.tan();
    if !has_hem {
        return;
    }
    m.breath = (time * 1.7).sin() * physics; // the hem's slow breath across its width
    let push = -physics * HEM_LAG * (m.hs + (fb.ankle_y - fb.hy) * p.aa.sin() * 0.6);
    let wind = physics * HEM_WIND * fw * ((time * 1.3).sin() + 0.5 * (time * 2.9 + 0.6).sin());
    m.hem_v += (-HEM_K * (m.hem - push - wind) - HEM_C * m.hem_v) * dt;
    m.hem = (m.hem + m.hem_v * dt).clamp(-HEM_MAX * fw, HEM_MAX * fw);
}

/// What a view fits of a full-body model (`Fit`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// The head-and-chest frame.
    Frame,
    /// The whole canvas.
    Whole,
    /// The frame's top down to a little below the knees.
    Knee,
}

/// `fitBox`: the box a view shows, `None` for the whole canvas.
pub fn fit_box(fit: Fit, a: &Anchors, canvas: [f64; 2], fb: Option<FullBody>) -> Option<[f64; 4]> {
    let f = a.frame?;
    if fit == Fit::Whole {
        return None;
    }
    if fit == Fit::Frame || fb.is_none() {
        return Some(f);
    }
    let fb = fb?;
    let y0 = f[1];
    let y1 = canvas[1].min(fb.knee_y + 0.18 * (fb.ankle_y - fb.knee_y));
    // Knees inside the frame (an odd model): the frame, never a flipped box.
    if !(y1 - y0 > f[3] - f[1]) {
        return Some(f);
    }
    let cx = (f[0] + f[2]) / 2.0;
    let w = (y1 - y0) * (f[2] - f[0]) / (f[3] - f[1]);
    Some([cx - w / 2.0, y0, cx + w / 2.0, y1])
}
