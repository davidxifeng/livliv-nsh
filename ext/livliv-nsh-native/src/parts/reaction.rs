//! Touch reaction state machine: maps cheek taps, repeated pokes, and holds to eased expressions.

use std::collections::{BTreeMap, BTreeSet};

use crate::{model::Expression, params::Rng};

use super::Touch;

/// Fade-in and fade-out durations for touch reactions (s).
const REACT_IN: f64 = 0.12;
const REACT_OUT: f64 = 0.2;
/// Default press counts for poke/many gestures (`REACT_POKE_FROM`, `REACT_MANY_FROM`).
const REACT_POKE_FROM: usize = 3;
const REACT_MANY_FROM: usize = 6;
const REACT_HOLD_AFTER: f64 = 0.8;
const REACT_GAP: f64 = 2.0;
const REACT_POOL_MAX: usize = 64;
const REACT_SEED: u64 = 0x51ed_2701;

/// Touch reaction configuration (`TouchReaction`).
#[derive(Clone, Debug)]
pub struct TouchReaction {
    pub expression: String,
    pub weight: f64,
    pub tap: f64,
    /// Pool of expressions drawn from on each new run of presses.
    pub pool: Vec<String>,
    /// Expression shown starting from the `from`-th press in a run.
    pub poke: Option<(String, usize)>,
    /// Expression shown starting from the `from`-th press, taking priority over `poke`.
    pub many: Option<(String, usize)>,
    /// Expression shown once a press is held for `after` seconds.
    pub hold: Option<(String, f64)>,
    /// Maximum gap (s) after release for the next press to continue the run.
    pub gap: f64,
}

impl Default for TouchReaction {
    fn default() -> Self {
        TouchReaction {
            expression: "shy".into(),
            weight: 0.8,
            tap: 1.2,
            pool: Vec::new(),
            poke: None,
            many: None,
            hold: None,
            gap: REACT_GAP,
        }
    }
}

/// Model-resolved expression IDs for a touch reaction (`ReactionIds`).
#[derive(Clone, Debug)]
struct ReactionIds {
    tap: Option<String>,
    pool: Vec<String>,
    poke: Option<(String, usize)>,
    many: Option<(String, usize)>,
    hold: Option<(String, f64)>,
    gap: f64,
}

/// One active reaction expression being eased in or out (`ReactFace`).
#[derive(Clone, Debug)]
struct ReactFace {
    id: String,
    shown: f64,
    going: bool,
}

/// Encapsulates all touch-reaction runtime state previously stored directly on `Anim`.
pub struct ReactionState {
    config: TouchReaction,
    ids: Option<ReactionIds>,
    faces: Vec<ReactFace>,
    press_n: usize,
    run_face: Option<String>,
    own_face: Option<String>,
    rng: Rng,
}

impl Default for ReactionState {
    fn default() -> Self {
        Self::new()
    }
}

impl ReactionState {
    pub fn new() -> Self {
        Self {
            config: TouchReaction::default(),
            ids: None,
            faces: Vec::new(),
            press_n: 0,
            run_face: None,
            own_face: None,
            rng: Rng::new(REACT_SEED),
        }
    }

    pub fn config(&self) -> &TouchReaction {
        &self.config
    }

    pub fn look_up(&mut self, expressions: &[Expression]) {
        self.ids = Some(resolve_ids(expressions, &self.config));
    }

    /// Top active reaction expression and its current shown weight.
    pub fn shown(&self) -> Option<(String, f64)> {
        self.faces.last().map(|f| (f.id.clone(), f.shown))
    }

    /// Updates press-run tracking when a cheek captures a pointer-down event.
    pub fn on_touch_down(&mut self, prev_touch: &Touch, time: f64) {
        let gap = self.ids.as_ref().map(|ids| ids.gap).unwrap_or(REACT_GAP);
        if !goes_on(prev_touch, time, gap) {
            let drawn = match &self.ids {
                Some(ids) if !ids.pool.is_empty() => {
                    Some(draw_from_pool(&ids.pool, self.own_face.as_deref(), &mut self.rng))
                }
                _ => None,
            };
            self.own_face = drawn.clone().or_else(|| self.ids.as_ref().and_then(|ids| ids.tap.clone()));
            self.run_face = drawn;
        }
        self.press_n = if goes_on(prev_touch, time, gap) { self.press_n + 1 } else { 1 };
    }

    /// Advances active reaction expression weights for one frame.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        has_cheeks: bool,
        held: bool,
        touch: &Touch,
        time: f64,
        smile_chosen: f64,
        expr: &BTreeMap<String, f64>,
        away_w: f64,
        cheek_gain: f64,
        dt: f64,
    ) {
        if !has_cheeks {
            self.faces.clear();
            return;
        }
        let Some(ids) = self.ids.as_ref() else {
            self.faces.clear();
            return;
        };
        let empty = ids.tap.is_none()
            && ids.pool.is_empty()
            && self.run_face.is_none()
            && ids.poke.is_none()
            && ids.many.is_none()
            && ids.hold.is_none();
        if !(cheek_gain > 0.0) || empty {
            self.faces.clear();
            return;
        }
        let id = pick_expression(ids, self.press_n, touch, held, time, self.run_face.as_deref());
        let other = (smile_chosen > 0.02 && id != Some("smile"))
            || expr.iter().any(|(k, v)| Some(k.as_str()) != id && *v > 0.01);
        let keep = (1.0 - away_w).clamp(0.0, 1.0);
        let on = id
            .map(|_| target_weight(time, touch, held, &self.config, other) * keep)
            .unwrap_or(0.0);
        step_faces(&mut self.faces, id, on, dt);
    }

    /// Merges active reaction weights into the frame's `shown_expr` map without unnecessary cloning.
    pub fn apply_to_shown(&self, shown_expr: &mut BTreeMap<String, f64>) {
        for f in &self.faces {
            if let Some(shown) = shown_expr.get_mut(&f.id) {
                *shown = (*shown).max(f.shown);
            } else {
                shown_expr.insert(f.id.clone(), f.shown);
            }
        }
    }
}

fn is_shy_label(v: &str) -> bool {
    matches!(v.trim().to_lowercase().as_str(), "shy" | "害羞" | "照れ")
}

fn resolve_expression(expressions: &[Expression], name: &str) -> Option<String> {
    if expressions.iter().any(|e| e.id == name) {
        return Some(name.to_string());
    }
    if name != "shy" {
        return None;
    }
    expressions
        .iter()
        .find(|e| e.label.values().any(|v| is_shy_label(v)))
        .map(|e| e.id.clone())
}

fn resolve_ids(expressions: &[Expression], r: &TouchReaction) -> ReactionIds {
    let has = |id: &str| resolve_expression(expressions, id);
    let count = |v: Option<usize>, d: usize| v.filter(|v| *v >= 1).unwrap_or(d);
    let pool: Vec<String> = r
        .pool
        .iter()
        .take(REACT_POOL_MAX)
        .filter_map(|v| resolve_expression(expressions, v))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    ReactionIds {
        tap: has(&r.expression),
        pool,
        poke: r.poke.as_ref().and_then(|(id, from)| has(id).map(|id| (id, count(Some(*from), REACT_POKE_FROM)))),
        many: r.many.as_ref().and_then(|(id, from)| has(id).map(|id| (id, count(Some(*from), REACT_MANY_FROM)))),
        hold: r.hold.as_ref().and_then(|(id, after)| {
            has(id).map(|id| (id, if after.is_finite() && *after > 0.0 { *after } else { REACT_HOLD_AFTER }))
        }),
        gap: if r.gap.is_finite() && r.gap >= 0.0 { r.gap } else { REACT_GAP },
    }
}

fn goes_on(t: &Touch, time: f64, gap: f64) -> bool {
    !t.cancel && t.up >= t.down && time - t.up <= gap
}

fn pick_expression<'a>(
    ids: &'a ReactionIds,
    n: usize,
    t: &Touch,
    held: bool,
    time: f64,
    drawn: Option<&'a str>,
) -> Option<&'a str> {
    if let Some((id, after)) = &ids.hold
        && !t.cancel
        && (if held { time - t.down } else { t.up - t.down }) >= *after
    {
        return Some(id.as_str());
    }
    if let Some((id, from)) = &ids.many
        && n >= *from
    {
        return Some(id.as_str());
    }
    if let Some((id, from)) = &ids.poke
        && n >= *from
    {
        return Some(id.as_str());
    }
    drawn.or(ids.tap.as_deref())
}

fn draw_from_pool(pool: &[String], last: Option<&str>, rng: &mut Rng) -> String {
    let from: Vec<&String> = if pool.len() > 1 && last.is_some_and(|l| pool.iter().any(|p| p == l)) {
        pool.iter().filter(|p| Some(p.as_str()) != last).collect()
    } else {
        pool.iter().collect()
    };
    from[((rng.next() * from.len() as f64).floor() as usize).min(from.len() - 1)].clone()
}

fn target_weight(time: f64, t: &Touch, held: bool, r: &TouchReaction, other: bool) -> f64 {
    let w = if r.weight.is_finite() { r.weight.clamp(0.0, 1.0) } else { 0.0 };
    let tap = t.up >= t.down && !t.cancel && time - t.up < if r.tap.is_finite() { r.tap } else { 0.0 };
    if !other && (held || tap) { w } else { 0.0 }
}

fn step_faces(faces: &mut Vec<ReactFace>, id: Option<&str>, on: f64, dt: f64) {
    if !(dt > 0.0) {
        return;
    }
    let pick = id.filter(|_| on > 0.0);
    if let Some(pick) = pick
        && faces.last().map(|f| f.id.as_str()) != Some(pick)
    {
        if let Some(k) = faces.iter().position(|f| f.id == pick) {
            let mut face = faces.remove(k);
            face.going = false;
            faces.push(face);
        } else {
            faces.push(ReactFace { id: pick.to_string(), shown: 0.0, going: false });
        }
    }
    let mut top = pick.and_then(|pick| faces.iter().position(|f| f.id == pick));
    let now = match top {
        Some(k) => {
            let shown = faces[k].shown;
            if on > shown { on.min(shown + dt / REACT_IN) } else { on.max(shown - dt / REACT_OUT) }
        }
        None => 0.0,
    };
    let full = top.is_none() || now >= on;
    let mut i = 0;
    while i < faces.len() {
        if Some(i) == top {
            faces[i].shown = now;
            faces[i].going = false;
            i += 1;
            continue;
        }
        let going = faces[i].going || full;
        let shown = if going { (faces[i].shown - dt / REACT_OUT).max(0.0) } else { faces[i].shown };
        if shown > 0.0 {
            faces[i].shown = shown;
            faces[i].going = going;
            i += 1;
        } else {
            faces.remove(i);
            if let Some(t) = top.as_mut()
                && i < *t
            {
                *t -= 1;
            }
        }
    }
}
