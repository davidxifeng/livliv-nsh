//! Spatial weight fields and rest-vertex precomputation for soft parts.

use crate::params::smooth;

use super::{Cheek, Ear, Mask, Mass, Part, Shared};

/// A field's bounding box and per-vertex evaluation cost (`SoftField`).
#[derive(Clone, Copy, Debug)]
struct Field {
    bounds: [f64; 4],
    cost: f64,
}

/// Ascending smoothstep preserving `e1 <= e0` step semantics for part fields/cuts/pins.
fn smooth_asc(e0: f64, e1: f64, x: f64) -> f64 {
    if !(e1 > e0) {
        return if x < e0 { 0.0 } else { 1.0 };
    }
    smooth(e0, e1, x)
}

/// Bilinear lookup in a weight mask grid, clamped to edges.
fn mask_at(m: &Mask, x: f64, y: f64) -> f64 {
    if m.w == 0 || m.h == 0 || m.data.len() < m.w * m.h {
        return 1.0;
    }
    let fx = ((x - m.x0) / m.step).clamp(0.0, m.w as f64 - 1.0);
    let fy = ((y - m.y0) / m.step).clamp(0.0, m.h as f64 - 1.0);
    let i = (fx.floor() as usize).min(m.w.saturating_sub(2));
    let j = (fy.floor() as usize).min(m.h.saturating_sub(2));
    let u = if m.w > 1 { fx - i as f64 } else { 0.0 };
    let v = if m.h > 1 { fy - j as f64 } else { 0.0 };
    let i2 = (i + 1).min(m.w - 1);
    let j2 = (j + 1).min(m.h - 1);
    let d = &m.data;
    let a = d[j * m.w + i];
    let b = d[j * m.w + i2];
    let c = d[j2 * m.w + i];
    let e = d[j2 * m.w + i2];
    ((a * (1.0 - u) + b * u) * (1.0 - v) + (c * (1.0 - u) + e * u) * v) / 255.0
}

fn shared_at(s: &Shared, x: f64, y: f64) -> f64 {
    let mut w = 1.0;
    for c in &s.cuts {
        let v = if c.axis_x { x } else { y };
        w *= if c.from < c.to { smooth_asc(c.from, c.to, v) } else { 1.0 - smooth_asc(c.to, c.from, v) };
        if w <= 0.0 {
            return 0.0;
        }
    }
    for p in &s.pins {
        w *= smooth_asc(p.near, p.far, line_dist(x, y, &p.line));
        if w <= 0.0 {
            return 0.0;
        }
    }
    if let Some(m) = &s.mask {
        w *= mask_at(m, x, y);
    }
    w
}

fn cheek_field(c: &Cheek) -> Field {
    let r = c.radius;
    Field { bounds: [c.center.0 - r.0, c.center.1 - r.1, c.center.0 + r.0, c.center.1 + r.1], cost: 1.0 + pin_cost(&c.shared) }
}

/// How far a press's dent reaches (the ellipse's rim and shared blocks, not the core).
fn cheek_env(c: &Cheek, x: f64, y: f64) -> f64 {
    let q = (((x - c.center.0) / c.radius.0).powi(2) + ((y - c.center.1) / c.radius.1).powi(2)).sqrt();
    if q >= 1.0 {
        return 0.0;
    }
    let w = 1.0 - smooth_asc(0.8, 1.0, q);
    if w > 0.0 { w * shared_at(&c.shared, x, y) } else { 0.0 }
}

/// Cheek weight at `(x, y)` (shared with `spring::Soft::down` hit testing).
pub(super) fn cheek_at(c: &Cheek, x: f64, y: f64) -> f64 {
    let q = (((x - c.center.0) / c.radius.0).powi(2) + ((y - c.center.1) / c.radius.1).powi(2)).sqrt();
    if q >= 1.0 {
        return 0.0;
    }
    let w = 1.0 - smooth_asc(c.core, 1.0, q);
    if w > 0.0 { w * shared_at(&c.shared, x, y) } else { 0.0 }
}

fn spine_field(e: &Ear) -> Field {
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for (x, y) in &e.spine {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }
    let pad = e.width.0.max(e.width.1) + e.feather * e.width.0 + 1.0;
    Field { bounds: [x0 - pad, y0 - pad, x1 + pad, y1 + pad], cost: (e.spine.len() - 1) as f64 + pin_cost(&e.shared) }
}

fn spine_at(e: &Ear, x: f64, y: f64) -> f64 {
    let n = e.spine.len() - 1;
    let mut len = 0.0;
    let mut lens = Vec::with_capacity(n);
    for i in 0..n {
        let (ax, ay) = e.spine[i];
        let (vx, vy) = (e.spine[i + 1].0 - ax, e.spine[i + 1].1 - ay);
        let l = (vx * vx + vy * vy).sqrt();
        lens.push((ax, ay, vx, vy, l));
        len += l;
    }
    let (mut best, mut along) = (f64::INFINITY, 0.0);
    let mut acc = 0.0;
    for (ax, ay, vx, vy, l) in &lens {
        let l2 = vx * vx + vy * vy;
        if l2 > 0.0 {
            let t = (((x - ax) * vx + (y - ay) * vy) / l2).clamp(0.0, 1.0);
            let d = ((x - ax - t * vx).powi(2) + (y - ay - t * vy).powi(2)).sqrt();
            if d < best {
                best = d;
                along = acc + t * l;
            }
        }
        acc += l;
    }
    if len <= 0.0 {
        return 0.0;
    }
    let u = along / len;
    let hw = e.width.0 + (e.width.1 - e.width.0) * u;
    let w = smooth_asc(0.0, e.bend, u) * (1.0 - smooth_asc(hw, hw + e.feather * e.width.0, best));
    if w <= 0.0 { w } else { w * shared_at(&e.shared, x, y) }
}

fn lobe_at(l: (f64, f64, f64, f64), band: (f64, f64, f64), x: f64, y: f64) -> (f64, (f64, f64)) {
    let ux = (x - l.0) / l.2;
    let uy = (y - l.1) / l.3;
    let d = (ux * ux + uy * uy).sqrt();
    if d <= 1.0 {
        return (1.0, (ux, uy));
    }
    let v = if uy < 0.0 { band.0 } else { band.2 };
    let b = band.1 + (v - band.1) * uy * uy / (d * d);
    (1.0 - smooth_asc(1.0, 1.0 + b, d), (ux, uy))
}

fn mass_field(m: &Mass) -> Field {
    let reach = 1.0 + m.band.0.max(m.band.1).max(m.band.2);
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for l in &m.lobes {
        x0 = x0.min(l.0 - l.2 * reach);
        x1 = x1.max(l.0 + l.2 * reach);
        y0 = y0.min(l.1 - l.3 * reach);
        y1 = y1.max(l.1 + l.3 * reach);
    }
    Field { bounds: [x0, y0, x1, y1], cost: m.lobes.len() as f64 + pin_cost(&m.shared) }
}

fn mass_at(m: &Mass, x: f64, y: f64) -> f64 {
    let mut rest = 1.0;
    for l in &m.lobes {
        rest *= 1.0 - lobe_at(*l, m.band, x, y).0;
    }
    let w = 1.0 - rest;
    if w > 0.0 { w * shared_at(&m.shared, x, y) } else { 0.0 }
}

fn field_of(p: &Part) -> Field {
    match p {
        Part::Ear(e) => spine_field(e),
        Part::Cheek(c) => cheek_field(c),
        Part::Mass(m) => mass_field(m),
        Part::Other { .. } => Field { bounds: [0.0; 4], cost: 1.0 },
    }
}

fn lattice_box(b: (f64, f64, f64, f64), cell: f64) -> [f64; 4] {
    [
        (b.0 / cell).floor() * cell,
        (b.1 / cell).floor() * cell,
        ((b.0 + b.2) / cell).ceil() * cell,
        ((b.1 + b.3) / cell).ceil() * cell,
    ]
}

/// Filters `parts` to those that fit within vertex and work budgets (`withinBudget`).
pub fn within_budget(
    parts: &[Part],
    boxes: &[(f64, f64, f64, f64)],
    cell: f64,
    warn: &mut dyn FnMut(String),
) -> Vec<Part> {
    const PART_VERTICES: f64 = 20000.0;
    const PART_WORK: f64 = 400000.0;
    let mut vertices = 0.0;
    let mut work = 0.0;
    let mut kept = Vec::new();
    for p in parts {
        let f = field_of(p);
        let mut v = 0.0;
        for b in boxes {
            let l = lattice_box(*b, cell);
            let x0 = f.bounds[0].max(l[0]);
            let y0 = f.bounds[1].max(l[1]);
            let x1 = f.bounds[2].min(l[2]);
            let y1 = f.bounds[3].min(l[3]);
            if x1 < x0 || y1 < y0 {
                continue;
            }
            v += ((x1 / cell).floor() - (x0 / cell).ceil() + 1.0)
                * ((y1 / cell).floor() - (y0 / cell).ceil() + 1.0);
        }
        if vertices + v > PART_VERTICES || work + v * (f.cost + 1.0) > PART_WORK {
            warn(format!("part {} is not played: its field would cover more than this player weighs", p.id()));
            continue;
        }
        vertices += v;
        work += v * (f.cost + 1.0);
        kept.push(p.clone());
    }
    kept
}

/// Evaluates a part's field weight at `(x, y)` (`fieldOf(...).at`).
pub fn part_at(p: &Part, x: f64, y: f64) -> f64 {
    match p {
        Part::Ear(e) => spine_at(e, x, y),
        Part::Cheek(c) => cheek_at(c, x, y),
        Part::Mass(m) => mass_at(m, x, y),
        Part::Other { .. } => 0.0,
    }
}

/// Precomputed per-vertex data for `move_vertices` (`vertexData`).
pub fn vertex_data(p: &Part, x: f64, y: f64, w: f64) -> Vec<f32> {
    match p {
        Part::Ear(e) => {
            let root = e.spine[0];
            vec![w as f32, (x - root.0) as f32, (y - root.1) as f32]
        }
        Part::Cheek(c) => vec![w as f32, cheek_env(c, x, y) as f32, x as f32, y as f32],
        Part::Mass(m) => {
            let (a, (ua, va)) = lobe_at(m.lobes[0], m.band, x, y);
            let (b, (ub, vb)) = if m.lobes.len() > 1 { lobe_at(m.lobes[1], m.band, x, y) } else { (0.0, (0.0, 0.0)) };
            let n = a + b;
            if !(n > 1e-6) {
                return vec![0.0, 0.0, 1.0, 1.0, 0.0, 0.0];
            }
            let sw = |v: f64| 1.0 + m.swing * v.clamp(-1.0, 1.5);
            vec![
                (a / n * w) as f32,
                (b / n * w) as f32,
                sw(va) as f32,
                sw(vb) as f32,
                ua.clamp(-1.5, 1.5) as f32,
                ub.clamp(-1.5, 1.5) as f32,
            ]
        }
        Part::Other { .. } => Vec::new(),
    }
}

fn line_dist(x: f64, y: f64, line: &[(f64, f64)]) -> f64 {
    let mut best = f64::INFINITY;
    for i in 1..line.len() {
        let (ax, ay) = line[i - 1];
        let (vx, vy) = (line[i].0 - ax, line[i].1 - ay);
        let l2 = vx * vx + vy * vy;
        let t = if l2 > 0.0 { ((x - ax) * vx + (y - ay) * vy) / l2 } else { 0.0 };
        let t = t.clamp(0.0, 1.0);
        let dx = x - ax - t * vx;
        let dy = y - ay - t * vy;
        best = best.min((dx * dx + dy * dy).sqrt());
    }
    best
}

fn pin_cost(s: &Shared) -> f64 {
    s.pins.iter().map(|p| p.line.len() as f64 - 1.0).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cheeks_field_is_full_inside_and_gone_at_the_rim() {
        let c = Cheek {
            id: "cheek".into(),
            center: (100.0, 100.0),
            radius: (20.0, 15.0),
            core: 0.5,
            reach: 6.0,
            hz: 1.6,
            damp: 0.5,
            inward: 0.6,
            squish: 0.1,
            press: 0.5,
            shared: Shared::default(),
        };
        assert_eq!(cheek_at(&c, 100.0, 100.0), 1.0);
        assert_eq!(cheek_at(&c, 100.0, 116.0), 0.0, "past the rim");
        assert!(cheek_at(&c, 100.0, 110.0) > 0.0 && cheek_at(&c, 100.0, 110.0) < 1.0);
        assert_eq!(cheek_env(&c, 100.0, 100.0), 1.0);
        assert_eq!(cheek_env(&c, 100.0, 116.0), 0.0);
        // 1x1 mask must not underflow when sampled.
        let m = Mask { x0: 0.0, y0: 0.0, step: 1.0, w: 1, h: 1, data: vec![255.0] };
        assert_eq!(mask_at(&m, 0.5, 0.5), 1.0);
    }
}
