//! JSON manifest parsing and validation for `rig.parts`.

use serde_json::Value;

use super::{Cheek, Cut, Ear, Mask, Mass, Part, Pin, Shared};

/// Default cheek reach as a share of its horizontal radius.
const CHEEK_REACH: f64 = 0.16;
/// Maximum spine points or lobes per part.
const PART_POINTS: usize = 64;
const PART_LOBES: usize = 2;
/// Default ear twitch interval range (s) and allowed bounds.
pub(super) const EAR_EVERY: (f64, f64) = (5.0, 10.0);
const EVERY_RANGE: (f64, f64) = (1.0, 120.0);
/// Default mass outer band (up, side, down) and allowed range.
const MASS_BAND: (f64, f64, f64) = (1.2, 0.9, 0.9);
const BAND_RANGE: (f64, f64) = (0.2, 3.0);
/// Default second-lobe spring ratios.
const MASS_PAIR_HZ: f64 = 0.92;
const MASS_PAIR_GAIN: f64 = 0.9;
/// Canvas-scaled caps for mass head/breath/talk response.
const MASS_SCALED_HEAD: f64 = 1.0 / 50.0;
const MASS_SCALED_BREATH: f64 = 1.0 / 50.0;
const MASS_SCALED_TALK: f64 = 1.0 / 2.0;

/// Reads and validates `rig.parts` from a model JSON value, reporting skipped entries through `warn`.
pub fn read_parts(model: &Value, warn: &mut dyn FnMut(String)) -> Vec<Part> {
    let Some(parts) = model.get("rig").and_then(|r| r.get("parts")).and_then(Value::as_array) else {
        return Vec::new();
    };
    let canvas = model.get("canvas").and_then(Value::as_array);
    let side = canvas
        .map(|c| c[0].as_f64().unwrap_or(0.0).max(c[1].as_f64().unwrap_or(0.0)))
        .unwrap_or(0.0);
    let inside = |q: (f64, f64)| match canvas {
        Some(c) => {
            let (w, h) = (c[0].as_f64().unwrap_or(0.0), c[1].as_f64().unwrap_or(0.0));
            q.0 >= 0.0 && q.1 >= 0.0 && q.0 <= w && q.1 <= h
        }
        None => false,
    };
    let mut out = Vec::new();
    for p in parts {
        let Some(d) = p.as_object() else { continue };
        let kind = d.get("kind").and_then(Value::as_str).unwrap_or("");
        let id = d.get("id").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() || !id.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            warn(format!("part {id:?} is not played: its id is not a name"));
            continue;
        }
        match kind {
            "cheek" => match read_cheek(d, id, side, inside) {
                Some(c) => out.push(Part::Cheek(c)),
                None => warn(format!("part {id} is not played: its fields are not numbers")),
            },
            "ear" => match read_ear(d, id, side, inside) {
                Some(e) => out.push(Part::Ear(e)),
                None => warn(format!("part {id} is not played: its fields are not numbers")),
            },
            "mass" => match read_mass(d, id, side, inside) {
                Some(m) => out.push(Part::Mass(m)),
                None => warn(format!("part {id} is not played: its fields are not numbers")),
            },
            _ => {
                warn(format!("part {id} is not played: {kind} is not a kind"));
                out.push(Part::Other { id: id.to_string(), kind: kind.to_string() });
            }
        }
    }
    out
}

fn num(d: &serde_json::Map<String, Value>, key: &str, dflt: f64, range: (f64, f64)) -> Option<f64> {
    match d.get(key) {
        None | Some(Value::Null) => Some(dflt),
        Some(v) => v.as_f64().filter(|v| v.is_finite()).map(|v| v.clamp(range.0, range.1)),
    }
}

fn point(v: Option<&Value>) -> Option<(f64, f64)> {
    let a = v?.as_array()?;
    if a.len() < 2 {
        return None;
    }
    Some((a[0].as_f64()?, a[1].as_f64()?))
}

fn read_cheek(
    d: &serde_json::Map<String, Value>,
    id: &str,
    side: f64,
    inside: impl Fn((f64, f64)) -> bool,
) -> Option<Cheek> {
    let center = point(d.get("center"))?;
    if !inside(center) {
        return None;
    }
    let radius = point(d.get("radius"))?;
    if radius.0 <= 0.0 || radius.1 <= 0.0 {
        return None;
    }
    let radius = (radius.0.clamp(1.0, side), radius.1.clamp(1.0, side));
    let reach = match d.get("reach") {
        None | Some(Value::Null) => CHEEK_REACH * radius.0,
        Some(v) => {
            let v = v.as_f64().filter(|v| v.is_finite() && *v > 0.0)?;
            v.min(side)
        }
    };
    Some(Cheek {
        id: id.to_string(),
        center,
        radius,
        core: num(d, "core", 0.4, (0.05, 0.95))?,
        reach,
        hz: num(d, "hz", 5.0, (0.5, 20.0))?,
        damp: num(d, "damp", 0.3, (0.05, 2.0))?,
        inward: num(d, "inward", 0.4, (0.0, 1.0))?,
        squish: num(d, "squish", 0.5, (0.0, 1.0))?,
        press: num(d, "press", 0.45, (0.0, 1.0))?,
        shared: read_shared(d),
    })
}

fn read_ear(
    d: &serde_json::Map<String, Value>,
    id: &str,
    side: f64,
    inside: impl Fn((f64, f64)) -> bool,
) -> Option<Ear> {
    let spine = d.get("spine").and_then(Value::as_array)?;
    if spine.len() < 2 || spine.len() > PART_POINTS {
        return None;
    }
    let mut points = Vec::with_capacity(spine.len());
    for p in spine {
        let q = point(Some(p))?;
        if !inside(q) {
            return None;
        }
        points.push(q);
    }
    let mut len = 0.0;
    for i in 1..points.len() {
        len += ((points[i].0 - points[i - 1].0).powi(2) + (points[i].1 - points[i - 1].1).powi(2)).sqrt();
    }
    if len < 4.0 {
        return None;
    }
    let width = point(d.get("width"))?;
    if width.0 <= 0.0 || width.1 <= 0.0 {
        return None;
    }
    let twitch_every = match d.get("twitch_every") {
        None | Some(Value::Null) => EAR_EVERY,
        Some(v) => {
            let ev = point(Some(v))?;
            let a = ev.0.clamp(EVERY_RANGE.0, EVERY_RANGE.1);
            (a, ev.1.clamp(a, EVERY_RANGE.1))
        }
    };
    Some(Ear {
        id: id.to_string(),
        spine: points,
        width: (width.0.min(side), width.1.min(side)),
        feather: num(d, "feather", 0.35, (0.0, 2.0))?,
        bend: num(d, "bend", 1.0, (0.05, 1.0))?,
        hz: num(d, "hz", 5.0, (0.5, 20.0))?,
        damp: num(d, "damp", 0.5, (0.0, 2.0))?,
        drive: num(d, "drive", 4.0, (0.0, 20.0))?,
        max_angle: num(d, "max_angle", 12.0, (0.0, 45.0))?,
        hang: num(d, "hang", 0.0, (0.0, 1.0))?,
        twitch: num(d, "twitch", 7.0, (0.0, 30.0))?,
        twitch_every,
        shared: read_shared(d),
    })
}

fn read_mass(
    d: &serde_json::Map<String, Value>,
    id: &str,
    side: f64,
    inside: impl Fn((f64, f64)) -> bool,
) -> Option<Mass> {
    let list = d.get("lobes").and_then(Value::as_array)?;
    if list.is_empty() || list.len() > PART_LOBES {
        return None;
    }
    let mut lobes = Vec::with_capacity(list.len());
    for l in list {
        let o = l.as_object()?;
        let center = point(o.get("center"))?;
        if !inside(center) {
            return None;
        }
        let radius = point(o.get("radius"))?;
        if radius.0 <= 0.0 || radius.1 <= 0.0 {
            return None;
        }
        lobes.push((center.0, center.1, radius.0.clamp(1.0, side), radius.1.clamp(1.0, side)));
    }
    // Left first: the second follows the pair's spring.
    lobes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let max = d.get("max").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0)?.min(side);
    let scaled = |key: &str, share: f64| -> Option<f64> {
        match d.get(key) {
            None | Some(Value::Null) => Some(0.0),
            Some(v) => v.as_f64().filter(|v| v.is_finite()).map(|v| v.clamp(0.0, share * side)),
        }
    };
    let (breath, talk) = (scaled("breath", MASS_SCALED_BREATH)?, scaled("talk", MASS_SCALED_TALK)?);
    let head = match d.get("head") {
        None | Some(Value::Null) => (0.0, 0.0, 0.0),
        Some(v) => {
            let a = v.as_array()?;
            if a.len() < 3 {
                return None;
            }
            let cap = MASS_SCALED_HEAD * side;
            (
                a[0].as_f64()?.clamp(0.0, cap),
                a[1].as_f64()?.clamp(0.0, cap),
                a[2].as_f64()?.clamp(0.0, cap),
            )
        }
    };
    let band = match d.get("band") {
        None | Some(Value::Null) => MASS_BAND,
        Some(v) => {
            let a = v.as_array()?;
            if a.len() < 3 {
                return None;
            }
            (
                a[0].as_f64()?.clamp(BAND_RANGE.0, BAND_RANGE.1),
                a[1].as_f64()?.clamp(BAND_RANGE.0, BAND_RANGE.1),
                a[2].as_f64()?.clamp(BAND_RANGE.0, BAND_RANGE.1),
            )
        }
    };
    let pair = |key: &str, dflt: f64, range: (f64, f64)| -> Option<f64> {
        match d.get("pair") {
            None | Some(Value::Null) => Some(dflt),
            Some(p) => match p.get(key) {
                None | Some(Value::Null) => Some(dflt),
                Some(v) => v.as_f64().filter(|v| v.is_finite()).map(|v| v.clamp(range.0, range.1)),
            },
        }
    };
    Some(Mass {
        id: id.to_string(),
        lobes,
        band,
        hz: num(d, "hz", 2.0, (0.5, 6.0))?,
        damp: num(d, "damp", 0.3, (0.05, 1.5))?,
        pair_hz: pair("hz", MASS_PAIR_HZ, (0.7, 1.0))?,
        pair_gain: pair("gain", MASS_PAIR_GAIN, (0.5, 1.0))?,
        swing: num(d, "swing", 0.12, (0.0, 0.5))?,
        squash: num(d, "squash", 0.15, (0.0, 0.5))?,
        drive: num(d, "drive", 0.5, (0.0, 3.0))?,
        side: num(d, "side", 1.0, (0.0, 1.5))?,
        lag: num(d, "lag", 0.05, (0.0, 0.3))?,
        head,
        breath,
        talk,
        max,
        shared: read_shared(d),
    })
}

fn read_shared(d: &serde_json::Map<String, Value>) -> Shared {
    let mut s = Shared::default();
    if let Some(cuts) = d.get("cuts").and_then(Value::as_array) {
        for c in cuts {
            let axis_x = c.get("axis").and_then(Value::as_str) == Some("x");
            let (Some(from), Some(to)) = (c.get("from").and_then(Value::as_f64), c.get("to").and_then(Value::as_f64)) else {
                continue;
            };
            s.cuts.push(Cut { axis_x, from, to });
        }
    }
    if let Some(pins) = d.get("pins").and_then(Value::as_array) {
        for p in pins {
            let Some(line) = p.get("line").and_then(Value::as_array) else { continue };
            let mut pts = Vec::new();
            for q in line {
                let Some(q) = q.as_array() else { continue };
                if q.len() < 2 {
                    continue;
                }
                if let (Some(x), Some(y)) = (q[0].as_f64(), q[1].as_f64()) {
                    pts.push((x, y));
                }
            }
            let (Some(near), Some(far)) = (p.get("near").and_then(Value::as_f64), p.get("far").and_then(Value::as_f64)) else {
                continue;
            };
            if pts.len() > 1 {
                s.pins.push(Pin { line: pts, near, far });
            }
        }
    }
    if let Some(m) = d.get("mask") {
        let (Some(x0), Some(y0), Some(step), Some(w), Some(h)) = (
            m.get("x0").and_then(Value::as_f64),
            m.get("y0").and_then(Value::as_f64),
            m.get("step").and_then(Value::as_f64),
            m.get("w").and_then(Value::as_u64),
            m.get("h").and_then(Value::as_u64),
        ) else {
            return s;
        };
        if !x0.is_finite()
            || !y0.is_finite()
            || !step.is_finite()
            || step <= 0.0
            || w == 0
            || h == 0
            || w > 4096
            || h > 4096
        {
            return s;
        }
        let Some(len) = (w as usize).checked_mul(h as usize) else {
            return s;
        };
        let data: Vec<f64> = match m.get("data") {
            Some(Value::Array(a)) => a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect(),
            Some(Value::Object(o)) => (0..len)
                .map(|i| o.get(&i.to_string()).and_then(Value::as_f64).unwrap_or(0.0))
                .collect(),
            _ => return s,
        };
        if data.len() < len {
            return s;
        }
        s.mask = Some(Mask { x0, y0, step, w: w as usize, h: h as usize, data });
    }
    s
}
