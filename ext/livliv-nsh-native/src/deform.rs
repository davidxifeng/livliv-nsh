//! Where every vertex is drawn: the head's turn, the torso's lean and breath, the
//! hair's chains and swing, the jaw, the brows, the eyes, the mouth's frame and the
//! keyforms. A direct port of the player's `puppet.ts` `headXform()`,
//! `bodyOffset()` and `deform()`.
//!
//! The hand-rigged chains (`rig.chains`) are skinned here; the soft parts (`rig.parts`)
//! move the vertices after this (`parts::move_vertices`).

use std::collections::BTreeMap;

use crate::{
    fullbody::Fb,
    keyforms::Key,
    model::{Anchors, Group, Rig},
    params::{eye_fade, smooth, Params, Tuning},
    sim::{Body, Bust, Chains},
    weights::Built,
};

/// Where hair at head height takes the side chain instead of the bangs' (`SIDE_AT`).
const SIDE_AT: [f64; 2] = [0.5, 0.85];
/// The deepest the bangs go when `tuning.fringe` pulls them out (`FRINGE_MAX`).
const FRINGE_MAX: f64 = 0.3;
/// Long hair lying on the shoulders goes with the body (`HAIR_REST_DEFAULT`).
const HAIR_REST_DEFAULT: f64 = 1.0;
/// A look toward the nose stops the iris's inner edge at the drawn inner corner (`irisNasal`).
const IRIS_NASAL: bool = true;
/// ... and narrows the iris to this much of its width at most (`irisNasalNarrow`).
const IRIS_NASAL_NARROW: f64 = 0.7;
/// An iris with gaze travel drops a little and squashes only below its pivot (`irisLid`, `irisDrop`).
const IRIS_LID: bool = true;
const IRIS_DROP: f64 = 0.3;

/// Per-frame precomputed head-transform constants (avoids per-vertex trig and Option lookups).
#[derive(Clone, Copy)]
struct HeadXf {
    cy: f64,
    sy: f64,
    cp: f64,
    sp: f64,
    cr: f64,
    sr: f64,
    bulge: f64,
    q: f64,
    drift_x: f64,
    drift_y: f64,
    ext: Option<[f64; 5]>,
    has_lower_ext: bool,
}

impl HeadXf {
    fn new(rig: &Rig, tuning: &Tuning, p: &Params) -> Self {
        let (cy, sy, cp, sp, cr, sr) = head_trig(rig, tuning, p);
        let drift = rig.drift;
        let (ext, has_lower_ext) = match rig.bulge_extent.as_deref() {
            Some(e) => (
                Some([
                    e[0],
                    e[1],
                    e[2],
                    e.get(3).copied().unwrap_or(e[0]),
                    e.get(4).copied().unwrap_or(1.0),
                ]),
                e.len() > 3,
            ),
            None => (None, false),
        };
        Self {
            cy,
            sy,
            cp,
            sp,
            cr,
            sr,
            bulge: rig.bulge,
            q: rig.bulge_shape.unwrap_or(1.0),
            drift_x: drift.map(|d| d[0]).unwrap_or(0.12) * sy,
            drift_y: drift.map(|d| d[1]).unwrap_or(0.08) * sp,
            ext,
            has_lower_ext,
        }
    }
}

/// Per-frame precomputed torso-offset constants.
#[derive(Clone, Copy)]
struct BodyXf {
    br: f64,
    yaw: f64,
    fb_yaw: f64,
    roll_rad: f64,
    bw: f64,
    pivot_y: f64,
    bust_coeff: f64,
}

impl BodyXf {
    fn new(a: &Anchors, rig: &Rig, tuning: &Tuning, p: &Params, body: &Body) -> Self {
        let b = rig.body;
        let br = p.breath * tuning.breath * rig.breath * b.breath;
        let yaw = body.yaw / 30.0;
        let fw = a.face[2] - a.face[0];
        Self {
            br,
            yaw,
            fb_yaw: yaw * crate::fullbody::GAIN,
            roll_rad: body.roll * std::f64::consts::PI / 180.0,
            bw: 1.4 * fw,
            pivot_y: a.bottom_y + 0.4 * (a.bottom_y - a.neck_y),
            bust_coeff: br * 0.012 * a.head.ry * (0.4 + b.bust),
        }
    }
}

/// The head's turn, as sines and cosines (`headTrig`): yaw, pitch and roll's.
pub fn head_trig(rig: &Rig, tuning: &Tuning, p: &Params) -> (f64, f64, f64, f64, f64, f64) {
    let tt = tuning.turn;
    let nd = tuning.nod.unwrap_or(1.0);
    let pe = rig.pitch_ease.unwrap_or(0.25);
    let py = p.angle_y / 30.0;
    let yaw = (p.angle_x / 30.0) * rig.yaw * tt;
    let pitch = py * (1.0 - pe * py * py) * rig.pitch * tt * nd;
    let roll = p.angle_z * std::f64::consts::PI / 180.0 * rig.roll * tt;
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let (sr, cr) = roll.sin_cos();
    (cy, sy, cp, sp, cr, sr)
}

/// Applies the precomputed head transform to point `(x, y)` at layer depth `depth`.
#[inline]
fn head_xform_with(xf: &HeadXf, a: &Anchors, x: f64, y: f64, depth: f64, out: &mut [f64; 2]) {
    let h = a.head;
    let (u, v) = ((x - h.cx) / h.rx, (y - h.cy) / h.ry);
    let (bu, bv) = match xf.ext {
        Some(e) => {
            let mut ex = e[0];
            if xf.has_lower_ext && v > 0.0 {
                let t = (v / (e[2] * e[4])).min(1.0);
                ex += (e[3] - e[0]) * t * t * (3.0 - 2.0 * t);
            }
            (u / ex, v / if v < 0.0 { e[1] } else { e[2] })
        }
        None => (u, v),
    };
    let bulge = xf.bulge
        * (if xf.q == 1.0 { 1.0 - bu * bu - bv * bv } else { 1.0 - (bu * bu + bv * bv).powf(xf.q) }).max(0.0);
    let z = bulge + depth;
    let u2 = u * xf.cy + z * xf.sy + xf.drift_x;
    let z2 = -u * xf.sy + z * xf.cy;
    let v2 = v * xf.cp - z2 * xf.sp - xf.drift_y;
    let x2 = h.cx + u2 * h.rx;
    let y2 = h.cy + v2 * h.ry;
    let (nx, ny) = (h.cx, a.neck_y);
    let (dx, dy) = (x2 - nx, y2 - ny);
    out[0] = nx + dx * xf.cr - dy * xf.sr;
    out[1] = ny + dx * xf.sr + dy * xf.cr;
}

/// Where the head puts the point `(x, y)` of a layer of depth `depth` (`headXform`).
pub fn head_xform(
    a: &Anchors,
    rig: &Rig,
    tuning: &Tuning,
    p: &Params,
    x: f64,
    y: f64,
    depth: f64,
    out: &mut [f64; 2],
) {
    let xf = HeadXf::new(rig, tuning, p);
    head_xform_with(&xf, a, x, y, depth, out);
}

/// Where the head or the body puts a soft part this frame (`stepShift`'s root): an ear's root, a mass's middle.
pub fn part_root(
    part: &crate::parts::Part,
    a: &Anchors,
    rig: &Rig,
    tuning: &Tuning,
    p: &Params,
    sim: &crate::sim::Sim,
) -> (f64, f64) {
    match part {
        crate::parts::Part::Ear(e) => {
            let root = e.spine[0];
            let (mut hp, mut nb) = ([0.0; 2], [0.0; 2]);
            head_xform(a, rig, tuning, p, root.0, root.1, 0.0, &mut hp);
            body_offset(a, rig, tuning, p, &sim.body, &sim.bust, sim.fb().as_ref(), false, root.0, root.1, false, &mut nb);
            (hp[0] + nb[0], hp[1] + nb[1])
        }
        crate::parts::Part::Mass(m) => {
            let c = m.anchor();
            let mut w = [0.0; 2];
            body_offset(a, rig, tuning, p, &sim.body, &sim.bust, sim.fb().as_ref(), false, c.0, c.1, false, &mut w);
            (
                c.0 + w[0] + m.head.0 * p.angle_x + m.head.2 * p.angle_z,
                c.1 + w[1] - m.head.1 * p.angle_y,
            )
        }
        crate::parts::Part::Cheek(c) => c.center,
        crate::parts::Part::Other { .. } => (0.0, 0.0),
    }
}

/// Shared breathing, turn-follow slide, and optional chest/bust motion for both half-body and full-body rigs.
#[inline]
fn torso_breath_turn(a: &Anchors, bx: &BodyXf, yaw: f64, bw: f64, x: f64, t: f64) -> (f64, f64) {
    if t == 0.0 {
        return (0.0, 0.0);
    }
    let h = a.head;
    let mut dx = (x - h.cx) * 0.01 * bx.br * t;
    let dy = if bx.br == 0.0 {
        0.0
    } else {
        let t_br = if t == 1.0 { 1.0 } else { t.powf(1.3) };
        -bx.br * 0.024 * h.ry * t_br
    };
    if yaw != 0.0 {
        let t_yaw = if t == 1.0 { 1.0 } else { t.powf(1.2) };
        let u = ((x - h.cx) / bw).clamp(-1.6, 1.6);
        dx += yaw * bw * 0.16 * t_yaw * (1.0 - 0.18 * u * u) + yaw * (x - h.cx) * -0.04 * js_sign(u) * t;
    }
    (dx, dy)
}

#[inline]
fn apply_chest_offset(a: &Anchors, bx: &BodyXf, bust: &Bust, x: f64, y: f64, dx: &mut f64, dy: &mut f64) {
    if let Some(c) = a.chest {
        let (ux, uy) = ((x - c.cx) / c.rx, (y - c.cy) / c.ry);
        let d = (ux * ux + uy * uy).sqrt();
        let w = 1.0 - smooth(0.2, 1.15, d);
        if w > 0.0 {
            *dy -= bx.bust_coeff * w;
            *dx += bust.x * w;
            *dy += bust.y * w;
        }
    }
}

/// Where the body puts a point (`bodyOffset`), using precomputed per-frame constants.
#[allow(clippy::too_many_arguments)]
fn body_offset_with(
    a: &Anchors,
    bx: &BodyXf,
    bust: &Bust,
    fb: Option<&Fb>,
    parts: bool,
    x: f64,
    y: f64,
    with_bust: bool,
    out: &mut [f64; 2],
) {
    if let Some(fb) = fb {
        full_body_offset_with(a, bx, bust, fb, parts, x, y, with_bust, out);
        return;
    }
    let h = a.head;
    let t = smooth(a.bottom_y, a.neck_y, y); // 0 at the bottom edge, 1 at the neck
    let (mut dx, mut dy) = torso_breath_turn(a, bx, bx.yaw, bx.bw, x, t);
    // Lean: rotate the upper body about a pivot below the hips.
    let angle = bx.roll_rad * t;
    if angle != 0.0 {
        let (rx, ry) = (x - h.cx, y - bx.pivot_y);
        let (s, c) = angle.sin_cos();
        dx += rx * (c - 1.0) - ry * s;
        dy += rx * s + ry * (c - 1.0);
    }
    if with_bust {
        apply_chest_offset(a, bx, bust, x, y, &mut dx, &mut dy);
    }
    out[0] = dx;
    out[1] = dy;
}

/// Where the body puts a point (`bodyOffset`): a half-body model's own motion, or a full-body model's.
#[allow(clippy::too_many_arguments)]
pub fn body_offset(
    a: &Anchors,
    rig: &Rig,
    tuning: &Tuning,
    p: &Params,
    body: &Body,
    bust: &Bust,
    fb: Option<&Fb>,
    parts: bool,
    x: f64,
    y: f64,
    with_bust: bool,
    out: &mut [f64; 2],
) {
    let bx = BodyXf::new(a, rig, tuning, p, body);
    body_offset_with(a, &bx, bust, fb, parts, x, y, with_bust, out);
}

/// `upperOffset`: the upper body's own motion at (x, y), `t` of the way from the hips (0) to the neck (1) and `w`
/// the waist's weight there: breathing and the turn-follow slide, and the waist's turn as one piece above the band.
#[allow(clippy::too_many_arguments)]
fn upper_offset_with(
    a: &Anchors,
    bx: &BodyXf,
    bust: &Bust,
    fb: &Fb,
    x: f64,
    y: f64,
    t: f64,
    w: f64,
    with_bust: bool,
    out: &mut [f64; 2],
) {
    let g = fb.fb;
    let v = &fb.m.pose;
    let (mut dx, mut dy) = torso_breath_turn(a, bx, bx.fb_yaw, 1.4 * g.fw, x, t);
    if v.aw != 0.0 && w > 0.0 {
        let (rx, ry) = (x - g.hx, y - g.hy);
        dx += (rx * (v.cw - 1.0) - ry * v.sw) * w;
        dy += (rx * v.sw + ry * (v.cw - 1.0)) * w;
    }
    if with_bust {
        apply_chest_offset(a, bx, bust, x, y, &mut dx, &mut dy);
    }
    out[0] = dx;
    out[1] = dy;
}

/// `fullBodyOffset`: a full-body model's body motion at (x, y) — the upper body's own, the hips' shift and the
/// crouch by a weight from the hips to the ankles, the talking dip above the band, the body layers' tilt and hem,
/// then the turn about the ankles' midpoint.
#[allow(clippy::too_many_arguments)]
fn full_body_offset_with(
    a: &Anchors,
    bx: &BodyXf,
    bust: &Bust,
    fb: &Fb,
    parts: bool,
    x: f64,
    y: f64,
    with_bust: bool,
    out: &mut [f64; 2],
) {
    let g = fb.fb;
    let v = &fb.m.pose;
    let t = smooth(g.hy, a.neck_y, y);
    let w = g.waist(y);
    upper_offset_with(a, bx, bust, fb, x, y, t, w, with_bust, out);
    if v.x != 0.0 || v.y != 0.0 {
        let wl = ((g.ankle_y - y) / (g.ankle_y - g.hy)).clamp(0.0, 1.0);
        out[0] += v.x * wl;
        out[1] += v.y * wl;
    }
    if v.dip != 0.0 {
        out[1] += v.dip * w;
    }
    if parts {
        parts_offset(a, fb, x, y, out);
    }
    if v.aa != 0.0 {
        let wa = g.ankle(y);
        if wa > 0.0 {
            // the turn's rise and fall builds up from the ankle band's top to the hips: in one go within the band a
            // wide stance had one shin stretched and the other pressed by up to 15 %
            let x0 = x + out[0] - g.ax;
            let y0 = y + out[1] - g.ay;
            let top = g.ankle_y - crate::fullbody::ANKLE_BAND[1] * g.fw;
            let wl = ((top - y) / (top - g.hy).max(1.0)).clamp(0.0, 1.0);
            out[0] += (x0 * (v.ca - 1.0) - y0 * v.sa) * wa;
            out[1] += (x0 * v.sa * wl + y0 * (v.ca - 1.0)) * wa;
        }
    }
}

/// `partsOffset`: what a full-body model's body layers take on top — the hips' tilt (its own band, and down the
/// legs) and the hem (from a little above the hips, most at the hem line), with a slow breath across its width.
fn parts_offset(a: &Anchors, fb: &Fb, x: f64, y: f64, out: &mut [f64; 2]) {
    let g = fb.fb;
    let m = fb.m;
    let Some(b) = a.body.as_ref() else {
        return;
    };
    if m.tilt != 0.0 {
        let below = ((g.ankle_y - y) / (g.ankle_y - g.hy)).clamp(0.0, 1.0);
        let band = if y < g.hy { smooth(g.hy - 1.3 * g.fw, g.hy - 0.2 * g.fw, y) } else { below };
        out[1] += m.tan_tilt * (x - g.hx) * band;
    }
    let top = g.hy - 0.4 * g.fw;
    if let Some(hem) = b.hem_y
        && y > top
    {
        let k = if y <= hem {
            ((y - top) / (hem - top).max(1.0)).clamp(0.0, 1.0).powf(1.6)
        } else {
            1.0 - smooth(hem, hem + 0.45 * g.fw, y)
        };
        if k > 0.0 {
            let hx0 = b.hem_x.map_or(g.hx, |x0| (x0[0] + x0[1]) / 2.0);
            out[0] += (m.hem + (x - hx0) * 0.012 * m.breath) * k;
        }
    }
}

/// How far the brows may move (`browLimits`): the falloff above the brow and the gap to the lash.
pub fn brow_limits(a: &Anchors, amp: f64) -> [f64; 2] {
    let (mut up, mut down) = (amp, amp);
    let mut any = false;
    for (side, brow) in a.brows.as_ref().into_iter().flatten().flatten().enumerate() {
        let Some(line) = a.brow_lines.as_ref().and_then(|l| l.get(side)).and_then(|l| l.as_ref()) else {
            continue;
        };
        any = true;
        up = up.min(0.6 * brow_up(brow));
        for (k, x) in line.x.iter().enumerate() {
            let wx = brow_wx(brow, *x);
            down = down.min((0.6 * (line.lid[k] - line.bottom[k])) / 1e-3_f64.max(wx));
        }
    }
    if any {
        [up, down]
    } else {
        [0.0, 0.0]
    }
}

/// The brow box's height plus a margin (`browUp`).
pub(crate) fn brow_up(b: &[f64; 4]) -> f64 {
    (b[3] - b[1]) * 1.6 + 6.0
}

/// The brow's falloff across (`browWx`).
pub(crate) fn brow_wx(b: &[f64; 4], x: f64) -> f64 {
    1.0 - smooth(0.0, (b[2] - b[0]) * 0.45, (b[0] - x).max(x - b[2]).max(0.0))
}

/// What `tuning.fringe` at `k` does to a layer of depth `d` (`fringeScale`).
pub fn fringe_scale(d: f64, k: Option<f64>) -> f64 {
    let f = k.filter(|k| k.is_finite() && *k >= 0.0).unwrap_or(1.0);
    if f == 1.0 || !(d > 0.0) {
        return 1.0;
    }
    d.max(FRINGE_MAX).min(d * f) / d
}

/// How much long hair resting on the body gives up of the head's motion (`hairRestOf`).
pub fn hair_rest_of(t: &Tuning) -> f64 {
    t.hair_rest.filter(|v| v.is_finite() && *v >= 0.0).map(|v| v.min(1.0)).unwrap_or(HAIR_REST_DEFAULT)
}

/// What one frame deforms with: the params, the rig and the simulation's state.
pub struct Frame<'a> {
    pub params: &'a Params,
    pub tuning: &'a Tuning,
    pub rig: &'a Rig,
    pub body: &'a Body,
    pub bust: &'a Bust,
    pub chains: &'a Chains,
    /// The model's swinging pieces (`rig.chains`), as they stand now.
    pub runs: &'a [crate::sim::ChainRun],
    /// The full-body model's motion, where the model has one (`fullbody`).
    pub fb: Option<&'a Fb<'a>>,
    /// The long hair's swing this frame (model px at the tips).
    pub sway_x: f64,
    /// How far the chin goes sideways from where the torso alone puts it (model px).
    pub chin_dx: f64,
    /// Where the torso puts the neck (model px).
    pub neck_body: [f64; 2],
    /// The head's roll (rad).
    pub roll: f64,
    /// The soft parts in motion (`rig.parts`), if the model has any this player plays.
    pub soft: Option<&'a crate::parts::Soft>,
    /// The jaw drop the mouth's frames ask for (model px).
    pub jaw_drop: f64,
    /// How far each brow may move up and down (model px).
    pub brow_lift: [f64; 2],
    /// Long hair resting on the body.
    pub hold_k: f64,
    /// `tuning.fringe` at the bangs' depth.
    pub fringe_b: f64,
    /// The expressions' weights as the page sets them (`Puppet.expr`).
    pub expr: &'a BTreeMap<String, f64>,
    /// The smile as shown, eased (`Puppet.smileShown`).
    pub smile_shown: f64,
    /// The mouth's frame shown this frame (`Puppet.mouthFrame`).
    pub mouth_frame: usize,
    /// How long the character still counts as talking (`Puppet.talkLeft`).
    pub talk_left: f64,
    /// The keyforms' keys (`Puppet.keys`): a param, its value and the tuning it was measured at.
    pub keys: &'a [Key],
    /// `interp: 'hermite'`: per key, the key on the other side of 0 of the same angle (-1: none).
    pub kf_pair: Option<&'a [i64]>,
    /// The rig alone: no expressions, no swing, no keyforms (measuring the keyforms).
    pub kf_off: bool,
}

/// Every layer's vertices at the current params, springs and torso (`deform`).
pub fn deform(built: &mut Built, f: &Frame) {
    let Built { def, meshes, draw, nasal, soft: soft_layers, chain_skin, frame_kind, .. } = built;
    let kind = frame_kind.get(f.mouth_frame).map(String::as_str).unwrap_or("closed");
    let a = &def.anchors;
    let head_xf = HeadXf::new(f.rig, f.tuning, f.params);
    let body_xf = BodyXf::new(a, f.rig, f.tuning, f.params, f.body);
    let side_on = f.rig.hair.side.is_some();
    let chained = f.rig.chains.is_some();
    let (rs, rc) = f.roll.sin_cos();
    let mut hp = [0.0; 2];
    let mut pt = [0.0; 2];
    // The keyforms' weights: 0 at rest, 1 at the key pose, on along the same side up to the end of the range.
    let kw_len = if f.kf_off { 0 } else { f.keys.len().min(32) };
    let mut kw = [0.0f64; 32];
    for (slot, k) in kw[..kw_len].iter_mut().zip(f.keys.iter()) {
        *slot = if k.param == "diag" {
            0.0
        } else {
            (f.params.get(&k.param) * k.scale / k.value).clamp(0.0, 2.0)
        };
    }
    if let Some(pair) = f.kf_pair.filter(|_| kw_len > 0) {
        // Hermite between 0 and the key (u = 1), its slope at 0 the mean of both sides'.
        let u = kw;
        for k in 0..kw_len {
            let j = pair[k];
            if j < 0 || (j as usize) >= kw_len || u[k] <= 0.0 || u[k] >= 1.0 {
                continue;
            }
            let t = u[k];
            let h10 = t * t * t - 2.0 * t * t + t;
            kw[k] = 3.0 * t * t - 2.0 * t * t * t + 0.5 * h10 + t * t * t - t * t;
            kw[j as usize] -= 0.5 * h10;
        }
    }
    let kw = &kw[..kw_len];
    // The feel settings' eye movement; anything but a share in 0..1 is the full travel.
    let gz = if f.tuning.gaze.is_finite() && (0.0..1.0).contains(&f.tuning.gaze) { f.tuning.gaze } else { 1.0 };
    let mouth_k = {
        let mo = f.params.mouth_open.clamp(0.0, 1.0);
        let ease = match kind {
            "half" => smooth(0.12, 0.5, mo),
            "open" => smooth(0.5, 1.0, mo),
            _ => smooth(0.12, 1.0, mo),
        };
        if kind == "half" { 0.88 + 0.12 * ease } else { 0.9 + 0.1 * ease }
    };
    for (mi, mesh) in meshes.iter_mut().enumerate() {
        let layer = &def.layers[mesh.layer];
        let role = layer.role.as_deref().unwrap_or("");
        let fringe_l = if layer.group == Group::HairFront { fringe_scale(layer.depth, f.tuning.fringe) } else { 1.0 };
        // Whether the layer is drawn this frame, and how opaque (`shown()`, `render()`'s per-layer alpha).
        // An eye is drawn whatever its alpha (the lids' hand-over); only the expressions, the lids, the
        // blush, the moods and the faded brows are gated by their own threshold.
        let mut alpha = 1.0;
        let mut visible = !matches!(role, "hole" | "edge" | "edge_wide");
        if !f.kf_off {
            if (layer.show.is_some() || layer.hide.is_some()) && mood_alpha(f, layer) <= 0.01 {
                visible = false;
            }
            match role {
                "expr" | "expr_brows" => {
                    alpha = expr_alpha(f, layer);
                    if alpha <= 0.01 {
                        visible = false;
                    }
                }
                "blush" => {
                    alpha = blush_of(f, layer);
                    if alpha <= 0.01 {
                        visible = false;
                    }
                }
                _ => {}
            }
            if let Some(side) = role.strip_prefix("lid_") {
                let open = if side == "L" { f.params.eye_l_open } else { f.params.eye_r_open };
                alpha = 1.0 - smooth(0.05, 0.35, open);
                if alpha <= 0.01 {
                    visible = false;
                }
            }
            if layer.id == "brows" {
                // The neutral brows are always moved: an expression that redrew them fades them out at draw time.
                alpha = 1.0 - brows_fade(f, def);
            }
            if role.starts_with("eye_") {
                let open = if role.ends_with("_L") { f.params.eye_l_open } else { f.params.eye_r_open };
                alpha = eye_fade(open, true);
            }
        }
        let side = if role.ends_with("_L") {
            Some('L')
        } else if role.ends_with("_R") {
            Some('R')
        } else {
            None
        };
        let is_eye = role.starts_with("eye_") || role.starts_with("iris_") || role.starts_with("shine_");
        let iris = role.starts_with("iris_");
        let open = match side {
            Some('L') => f.params.eye_l_open,
            Some('R') => f.params.eye_r_open,
            _ => 1.0,
        };
        let squash = 0.12 + 0.88 * open;
        let (mut ix, mut iy) = (0.0, 0.0);
        if (iris || (chained && role.starts_with("shine_"))) && let Some(r) = layer.range {
            ix = f.params.eye_ball_x * r[0] * gz;
            iy = -f.params.eye_ball_y * r[1] * gz;
        }
        // Past its room toward the nose the inner edge stays put and the far edge travels on.
        let (mut nx, mut nk) = (ix, 0.0);
        if IRIS_NASAL
            && iris
            && ix != 0.0
            && let Some(nz) = side.and_then(|s| nasal.get(&s))
            && ix * nz.sign > nz.room
        {
            let far = (ix * nz.sign).min(nz.room + (1.0 - IRIS_NASAL_NARROW) * nz.w);
            nk = -(far - nz.room) / nz.w;
            nx = nz.sign * nz.room - nk * nz.inner;
        }
        let lid_iris = iris && IRIS_LID && layer.pivot.is_some() && layer.range.is_some();
        if lid_iris {
            let piv = mesh.piv_c.map(|v| v as f64).unwrap_or(layer.pivot.expect("checked")[1]);
            iy += IRIS_DROP * (1.0 - squash) * (piv - (layer.y + layer.h / 2.0));
        }
        let mut soft = 0.0;
        if iris {
            soft = (ix * ix + iy * iy).sqrt().min(1.0) + if lid_iris { (1.0 - squash) * layer.h / 2.0 } else { 0.0 };
            soft = soft.min(1.0);
        }
        let mouth = role == "mouth" && !layer.frames.is_empty();
        draw[mi] = crate::weights::LayerDraw {
            visible,
            alpha: alpha as f32,
            frame: f.mouth_frame,
            talk: f.talk_left > 0.0 && layer.talk.is_some(),
            soft: soft as f32,
        };
        if !visible {
            continue;
        }
        let (mut rgx, mut rgy) = (0.0, 0.0);
        if let Some(rigid) = layer.rigid {
            head_xform_with(&head_xf, a, rigid[0], rigid[1], layer.depth, &mut hp);
            rgx = hp[0] + f.neck_body[0];
            rgy = hp[1] + f.neck_body[1];
        }
        let n = mesh.n();
        for i in 0..n {
            // The rest place, as the eye, the brow and the jaw move it; where it is drawn is `x2`, `y2`.
            let mut x = mesh.rest[2 * i] as f64;
            let mut y = mesh.rest[2 * i + 1] as f64;
            let (mut x2, mut y2);
            if is_eye
                && let Some(pivot) = layer.pivot
            {
                let py = mesh.piv_y.as_ref().map(|v| v[i] as f64).unwrap_or(pivot[1]);
                x += nx + nk * x;
                y += iy;
                if !lid_iris || y > py {
                    y = py + (y - py) * squash;
                }
            }
            if mesh.brow_side[i] >= 0 {
                let v = f.brow_lift[mesh.brow_side[i] as usize];
                y -= js_sign(v) * v.abs().min(mesh.brow_cap[i] as f64) * mesh.w_brow[i] as f64;
            }
            if f.jaw_drop > 0.0 && mesh.w_jaw[i] > 0.0 {
                y += f.jaw_drop * mesh.w_jaw[i] as f64;
            }
            let wh = if let Some(w_hold) = mesh.w_hold.as_ref() {
                mesh.w_head[i] as f64 * (1.0 - f.hold_k * w_hold[i] as f64)
            } else {
                mesh.w_head[i] as f64
            };
            if let Some(rigid) = layer.rigid {
                let (vx, vy) = (x - rigid[0], y - rigid[1]);
                x2 = rgx + vx * rc - vy * rs;
                y2 = rgy + vx * rs + vy * rc;
            } else {
                let dep = if fringe_l == 1.0 { mesh.dep[i] as f64 } else { mesh.dep[i] as f64 * fringe_l };
                place(f, a, &head_xf, &body_xf, x, y, wh, dep, mesh.w_phys1[i] as f64, mesh.w_phys2[i] as f64, mesh.w_front[i] as f64, side_on, layer.group == Group::Body, &mut pt);
                x2 = pt[0];
                y2 = pt[1];
                if f.sway_x != 0.0 && mesh.w_sway[i] > 0.0 {
                    x2 += f.sway_x * mesh.w_sway[i] as f64;
                }
            }
            if let Some(skin) = chain_skin[mi].as_ref().filter(|s| s.sum[i] >= 1e-4) {
                let mut so = [0.0; 2];
                crate::sim::skin_offset(skin, i, f.runs, &mut so);
                x2 += so[0];
                y2 += so[1];
            }
            if mesh.w_twist.as_ref().is_some_and(|w| w[i] > 0.0) {
                x2 += f.chin_dx * mesh.w_twist.as_ref().unwrap()[i] as f64;
            }
            if let Some(w_neck) = mesh.w_neck.as_ref().filter(|w| w[i] > 0.0) {
                let (nx, ny) = (a.head.cx + f.neck_body[0], a.neck_y + f.neck_body[1]);
                let (dx, dy) = (x2 - nx, y2 - ny);
                let (c, s) = ((f.roll * w_neck[i] as f64).cos(), (f.roll * w_neck[i] as f64).sin());
                x2 = nx + dx * c - dy * s;
                y2 = ny + dx * s + dy * c;
            }
            let c = mesh.fol.as_ref().map(|v| v[i] as f64).unwrap_or(0.0);
            if c > 0.0
                && let Some(alt) = mesh.alt.as_ref()
            {
                let k = 5 * i;
                let (x0, y0) = (x2, y2);
                let fringe = if f.fringe_b == 1.0 { alt[k] as f64 } else { alt[k] as f64 * f.fringe_b };
                place(f, a, &head_xf, &body_xf, x, y, alt[k + 1] as f64, fringe, alt[k + 2] as f64, alt[k + 3] as f64, alt[k + 4] as f64, side_on, layer.group == Group::Body, &mut pt);
                x2 += (pt[0] - x0) * c;
                y2 += (pt[1] - y0) * c;
            }
            if !kw.is_empty() && !mesh.kf.is_empty() {
                // The measured pose's offsets, turned with the head's roll.
                let (mut dx, mut dy) = (0.0, 0.0);
                for (k, field) in mesh.kf.iter().enumerate() {
                    if let Some(field) = field
                        && kw[k] != 0.0
                    {
                        dx += kw[k] * field[2 * i] as f64;
                        dy += kw[k] * field[2 * i + 1] as f64;
                    }
                }
                if dx != 0.0 || dy != 0.0 {
                    let a = f.roll * wh;
                    let (c, s) = (a.cos(), a.sin());
                    let (ox, oy) = (dx * c - dy * s, dx * s + dy * c);
                    x2 += ox;
                    y2 += oy;
                }
            }
            if mouth && f.mouth_frame > 0 && kind != "shut" {
                // The drawn mouth stretches down from its top edge as the mouth opens (`drawMouth`).
                let py = layer.pivot.map(|p| p[1]).unwrap_or(layer.y);
                y2 += (y - py) * (mouth_k - 1.0) * (1.0 - mesh.w_jaw[i] as f64);
            }
            mesh.out[2 * i] = x2 as f32;
            mesh.out[2 * i + 1] = y2 as f32;
        }
    }
    // The soft parts: every vertex inside a part's field moves by the part's spring, worked out from its place at
    // rest (`parts::move_vertices`). Skip invisible layers so stale `out` does not accumulate.
    if let Some(soft) = f.soft {
        for s in soft_layers {
            if !draw[s.mesh].visible {
                continue;
            }
            let r = &soft.runs[s.run];
            crate::parts::move_vertices(r, &s.idx, &s.data, &mut meshes[s.mesh].out, rc, rs);
        }
    }
}

/// An iris's room toward the nose (`nasalRoom`): the whites' inner corner, where the iris's inner edge stops.
pub struct Nasal {
    /// +1 when the nose lies to the right of the eye, -1 to the left.
    pub sign: f64,
    /// How far the iris's centre may travel toward the nose (model px).
    pub room: f64,
    /// The whites' width at that line (model px).
    pub w: f64,
    /// Where the iris's inner edge sits at rest (model px from the eye's left).
    pub inner: f64,
}

/// Measures an iris's room from its own alpha and its eye's whites (`nasalRoom`).
pub fn nasal_room(iris: &crate::pixels::Pixels, i: &crate::model::LayerDef, mask: &crate::pixels::Pixels, e: &crate::model::LayerDef, sign: f64) -> Option<Nasal> {
    let (a, m) = (level0(iris), level0(mask));
    let (aw, ah) = (a.0 as f64, a.1 as f64);
    let (ux, uy) = (i.w / aw, i.h / ah);
    let white = |x: f64, y: f64| -> bool {
        let u = ((x - e.x) / e.w * m.0 as f64).floor();
        let v = ((y - e.y) / e.h * m.1 as f64).floor();
        u >= 0.0 && v >= 0.0 && u < m.0 as f64 && v < m.1 as f64 && m.2[(v as usize * m.0 as usize + u as usize) * 4 + 3] >= 128
    };
    // y, visible texels, the centres nearest and farthest from the nose.
    let mut rows: Vec<(f64, f64, f64, f64)> = Vec::new();
    for v in 0..ah as usize {
        let y = i.y + (v as f64 + 0.5) * uy;
        let (mut n, mut lo, mut hi) = (0.0f64, f64::INFINITY, f64::NEG_INFINITY);
        for u in 0..aw as usize {
            let x = i.x + (u as f64 + 0.5) * ux;
            if a.2[(v * aw as usize + u) * 4 + 3] < 200 || !white(x, y) {
                continue;
            }
            n += 1.0;
            lo = lo.min(x);
            hi = hi.max(x);
        }
        if n > 0.0 {
            rows.push((y, n, if sign > 0.0 { hi } else { lo }, if sign > 0.0 { lo } else { hi }));
        }
    }
    let top = rows.iter().map(|r| r.1).fold(0.0f64, f64::max);
    let (mut room, mut inner, mut width) = (Vec::new(), Vec::new(), Vec::new());
    for &(y, n, near, far) in &rows {
        if n < 0.9 * top {
            continue;
        }
        let mut k = 0.0;
        while white(near + sign * (k + 1.0) * ux, y) {
            k += 1.0;
        }
        room.push(k * ux);
        inner.push(near + sign * ux / 2.0);
        width.push((near - far).abs() + ux);
    }
    if room.is_empty() {
        return None;
    }
    // The median, as the player takes it.
    let med = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() >> 1]
    };
    Some(Nasal { sign, room: med(&mut room), inner: med(&mut inner), w: med(&mut width) })
}

/// Whether the closed lash line is read (`lidCurveFits`): a front-facing anime or painterly model without glasses.
pub fn lid_curve_fits(def: &crate::model::ModelDef) -> bool {
    let Some(p) = def.profile.as_ref() else { return false };
    let facing = p.facing.as_deref().unwrap_or("");
    (p.id == "anime_half" || p.id == "painterly")
        && facing == "front"
        && p.glasses != Some(true)
        && !def.layers.iter().any(|l| l.id == "glasses")
}

/// The closed lash a lid layer draws, as model y by model x (`closedLashLine`): one smooth arc.
#[derive(Debug, Clone, Copy)]
pub struct Lash {
    x0: f64,
    x1: f64,
    m: f64,
    sc: f64,
    a: f64,
    b: f64,
    c: f64,
}

impl Lash {
    /// The line at `x` (held at both ends).
    pub fn at(&self, x: f64) -> f64 {
        let u = (x.clamp(self.x1.min(self.x0), self.x1.max(self.x0)) - self.m) / self.sc;
        self.a + self.b * u + self.c * u * u
    }
}

/// Reads the lash line from a lid layer's image (`closedLashLine`).
pub fn closed_lash_line(img: &crate::pixels::Pixels, l: &crate::model::LayerDef) -> Option<Lash> {
    let (iw, ih) = (img.width as usize, img.height as usize);
    let d = &img.rgba;
    let mut ys = vec![f64::NAN; iw];
    for x in 0..iw {
        let (mut best, mut by) = (255.0f64, -1.0);
        for y in 0..ih {
            let k = 4 * (y * iw + x);
            if d[k + 3] < 200 {
                continue;
            }
            // The lash is read from the image as it was drawn (`decode_straight`).
            let lum = 0.3 * d[k] as f64 + 0.59 * d[k + 1] as f64 + 0.11 * d[k + 2] as f64;
            if lum < best {
                best = lum;
                by = y as f64;
            }
        }
        if by >= 0.0 && best < 110.0 {
            ys[x] = by;
        }
    }
    let found = ys.iter().filter(|v| !v.is_nan()).count();
    if (found as f64) < 0.2 * iw as f64 {
        return None;
    }
    let pts: Vec<(f64, f64)> = ys
        .iter()
        .enumerate()
        .filter(|(_, v)| !v.is_nan())
        .map(|(x, v)| (l.x + (x as f64 + 0.5) * (l.w / iw as f64), l.y + (v + 0.5) * (l.h / ih as f64)))
        .collect();
    let mut f = fit_parabola(&pts)?;
    let mut res: Vec<f64> = pts.iter().map(|(x, y)| (y - f.at(*x)).abs()).collect();
    res.sort_by(f64::total_cmp);
    let tol = 1.5f64.max(2.5 * res[res.len() >> 1]);
    let kept: Vec<(f64, f64)> = pts.iter().copied().filter(|(x, y)| (y - f.at(*x)).abs() <= tol).collect();
    let used = if (kept.len() as f64) >= 0.6 * pts.len() as f64 {
        if let Some(r) = fit_parabola(&kept) {
            f = r;
        }
        kept
    } else {
        pts
    };
    let (x0, x1) = (used[0].0, used[used.len() - 1].0);
    Some(Lash { x0, x1, m: f.m, sc: f.sc, a: f.a, b: f.b, c: f.c })
}

/// Least squares y = a + b u + c u², u centred and scaled (`fit`).
fn fit_parabola(p: &[(f64, f64)]) -> Option<Lash> {
    if p.len() < 3 {
        return None;
    }
    let m = p.iter().map(|q| q.0).sum::<f64>() / p.len() as f64;
    let sc = 1.0f64.max((p[p.len() - 1].0 - p[0].0) / 2.0);
    let (mut s, mut t) = ([0.0f64; 5], [0.0f64; 3]);
    for &(x, y) in p {
        let u = (x - m) / sc;
        let mut q = 1.0;
        for k in 0..5 {
            s[k] += q;
            if k < 3 {
                t[k] += q * y;
            }
            q *= u;
        }
    }
    let m3 = [[s[0], s[1], s[2]], [s[1], s[2], s[3]], [s[2], s[3], s[4]]];
    let det = |a: &[[f64; 3]; 3]| {
        a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
            - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
    };
    let d = det(&m3);
    if !(d.abs() > 1e-9) {
        return None;
    }
    let mut co = [0.0f64; 3];
    for j in 0..3 {
        let mut a = m3;
        for (i, row) in a.iter_mut().enumerate() {
            row[j] = t[i];
        }
        co[j] = det(&a) / d;
    }
    if !co.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some(Lash { x0: 0.0, x1: 0.0, m, sc, a: co[0], b: co[1], c: co[2] })
}

/// The base level's width, height and RGBA.
fn level0(p: &crate::pixels::Pixels) -> (u32, u32, &[u8]) {
    (p.width, p.height, &p.rgba)
}

/// An expression's weight as shown (`exprOf`).
fn expr_of(f: &Frame, param: &str) -> f64 {
    if param == "smile" {
        f.smile_shown
    } else {
        f.expr.get(param).copied().unwrap_or(0.0)
    }
}

/// How opaque an expression patch (or its brows) is drawn (`exprAlpha`).
fn expr_alpha(f: &Frame, layer: &crate::model::LayerDef) -> f64 {
    let param = layer.param.as_deref().unwrap_or("smile");
    smooth(0.3, 0.7, expr_of(f, param))
}

/// A layer shown only with these expressions, or faded out by them (`moodAlpha`).
fn mood_alpha(f: &Frame, layer: &crate::model::LayerDef) -> f64 {
    let sum = |m: &BTreeMap<String, f64>| m.iter().map(|(k, v)| v * expr_of(f, k)).sum::<f64>().min(1.0);
    let show = layer.show.as_ref().map(&sum).unwrap_or(1.0);
    let hide = layer.hide.as_ref().map(&sum).unwrap_or(0.0);
    show * (1.0 - hide)
}

/// The blush's opacity (`role: blush`).
fn blush_of(f: &Frame, layer: &crate::model::LayerDef) -> f64 {
    layer.blush.as_ref().map(|m| m.iter().map(|(k, v)| v * expr_of(f, k)).sum()).unwrap_or(0.0)
}

/// How far the neutral brows fade out under an expression that redrew them.
fn brows_fade(f: &Frame, def: &crate::model::ModelDef) -> f64 {
    def.layers
        .iter()
        .filter(|l| l.role.as_deref() == Some("expr") && l.brows.as_deref() == Some("redrawn"))
        .map(|l| expr_alpha(f, l))
        .fold(0.0f64, f64::max)
}

/// Where the head, the torso and the hair's chains take the point `(x, y)` (`place`).
#[allow(clippy::too_many_arguments)]
fn place(
    f: &Frame,
    a: &Anchors,
    head_xf: &HeadXf,
    body_xf: &BodyXf,
    x: f64,
    y: f64,
    wh: f64,
    dep: f64,
    w1: f64,
    w2: f64,
    front: f64,
    side_on: bool,
    parts: bool,
    out: &mut [f64; 2],
) {
    let mut bp = [0.0; 2];
    if wh < 1.0 {
        body_offset_with(a, body_xf, f.bust, f.fb, parts, x, y, true, &mut bp);
    }
    let mut x0 = x + bp[0];
    let mut y0 = y + bp[1];
    if wh > 0.0 {
        let mut hp = [0.0; 2];
        head_xform_with(head_xf, a, x, y, dep, &mut hp);
        x0 = x0 * (1.0 - wh) + (hp[0] + f.neck_body[0]) * wh;
        y0 = y0 * (1.0 - wh) + (hp[1] + f.neck_body[1]) * wh;
    }
    if w1 > 0.0 || w2 > 0.0 {
        let (back, bangs, side) = (&f.chains.back, &f.chains.front, &f.chains.side);
        if side_on {
            // The side chain takes the head-height share (`front`) by how far out the point lies.
            let sd = smooth(SIDE_AT[0], SIDE_AT[1], (x - a.head.cx).abs() / a.head.rx);
            let (ff, fs) = (front * (1.0 - sd), front * sd);
            let (c0x, c0y) = (
                bangs[0].x * ff + side[0].x * fs + back[0].x * (1.0 - front),
                bangs[0].y * ff + side[0].y * fs + back[0].y * (1.0 - front),
            );
            let (c1x, c1y) = (
                bangs[1].x * ff + side[1].x * fs + back[1].x * (1.0 - front),
                bangs[1].y * ff + side[1].y * fs + back[1].y * (1.0 - front),
            );
            x0 += c0x * w1 + c1x * w2;
            y0 += c0y * w1 + c1y * w2;
        } else {
            let (c0x, c0y) = (bangs[0].x * front + back[0].x * (1.0 - front), bangs[0].y * front + back[0].y * (1.0 - front));
            let (c1x, c1y) = (bangs[1].x * front + back[1].x * (1.0 - front), bangs[1].y * front + back[1].y * (1.0 - front));
            x0 += c0x * w1 + c1x * w2;
            y0 += c0y * w1 + c1y * w2;
        }
    }
    out[0] = x0;
    out[1] = y0;
}

/// Sign of `v`: `1.0` if positive, `-1.0` if negative, `0.0` for zero or NaN.
fn js_sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fringe_scale_is_one_at_the_usual_setting() {
        assert_eq!(fringe_scale(0.15, Some(1.0)), 1.0);
        assert_eq!(fringe_scale(0.15, None), 1.0);
        assert!(fringe_scale(0.15, Some(2.0)) > 1.0);
        assert_eq!(fringe_scale(0.0, Some(2.0)), 1.0);
    }

    #[test]
    fn head_xform_moves_center_with_yaw_and_pitch() {
        let def = crate::load::tests::test_model_def("Head", 100.0);
        let a = &def.anchors;
        let rig = def.rig();
        let tuning = def.tuning();
        let mut rest = [0.0; 2];
        head_xform(a, &rig, &tuning, &Params::default(), a.head.cx, a.head.cy, 0.0, &mut rest);
        assert!((rest[0] - a.head.cx).abs() < 1e-6 && (rest[1] - a.head.cy).abs() < 1e-6);

        let mut turned = [0.0; 2];
        let p = Params { angle_x: 20.0, angle_y: 15.0, ..Default::default() };
        head_xform(a, &rig, &tuning, &p, a.head.cx, a.head.cy, 0.0, &mut turned);
        assert!(turned[0] > rest[0], "positive yaw shifts face center right: {turned:?}");
        assert!(turned[1] < rest[1], "positive pitch lifts face center up: {turned:?}");
    }

    #[test]
    fn body_offset_lifts_with_breath_and_slides_with_yaw() {
        let def = crate::load::tests::test_model_def("Body", 100.0);
        let a = &def.anchors;
        let rig = def.rig();
        let tuning = def.tuning();
        let p = Params { breath: 1.0, ..Default::default() };
        let body = Body { yaw: 15.0, roll: 0.0 };
        let mut at_bottom = [0.0; 2];
        let mut at_neck = [0.0; 2];
        body_offset(a, &rig, &tuning, &p, &body, &Bust::default(), None, false, a.head.cx, a.bottom_y, false, &mut at_bottom);
        body_offset(a, &rig, &tuning, &p, &body, &Bust::default(), None, false, a.head.cx, a.neck_y, false, &mut at_neck);
        assert_eq!(at_bottom, [0.0, 0.0], "pinned at bottom_y");
        assert!(at_neck[0] > 0.0, "positive body yaw slides neck right: {at_neck:?}");
        assert!(at_neck[1] < 0.0, "positive breath lifts neck upward: {at_neck:?}");
    }
}