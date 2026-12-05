//! Soft-part spring physics, ear twitches, cheek touch interaction, and vertex deformation.

use crate::params::Rng;

use super::{Part, field::cheek_at, read::EAR_EVERY};

/// Cheek spring while held by a pointer.
const HOLD_HZ: f64 = 9.0;
const HOLD_DAMP: f64 = 0.85;
/// Cheek dent press spring.
const PRESS_IN_HZ: f64 = 14.0;
const PRESS_IN_DAMP: f64 = 0.9;
/// Minimum press duration (s) so quick taps visibly dent.
const MIN_PRESS: f64 = 0.09;
/// Movement threshold (model px) distinguishing a drag from a tap.
const DRAG_SLOP: f64 = 4.0;
/// Dent Gaussian radius (share of cheek's smaller radius) and max strength.
const DENT_R: f64 = 0.4;
const DENT_MAX: f64 = 0.9;
/// Ear twitch timings and amplitudes.
const TWITCH_FIRST: f64 = 2.0;
const TWITCH_FIRST_SPREAD: f64 = 4.0;
const TWITCH_PUSH: f64 = 0.07;
const TWITCH_BOTH: f64 = 0.35;
const TWITCH_LAG: f64 = 0.06;
const TWITCH_LAG_SPREAD: f64 = 0.03;
const PULSES: usize = 4;
/// Rest-snapping thresholds.
const REST_ANGLE: f64 = 1e-5;
const REST_SPEED: f64 = 1e-4;
const REST_PX: f64 = 1e-4;
const REST_PX_SPEED: f64 = 1e-3;
/// Pointer held this long (s) with no movement updates auto-cancels.
const HOLD_LOST: f64 = 10.0;

/// One part's active spring state (`SoftRun`).
#[derive(Clone, Debug)]
pub enum Run {
    Turn(TurnRun),
    Shift(ShiftRun),
}

impl Run {
    fn part(&self) -> &Part {
        match self {
            Run::Turn(r) => &r.part,
            Run::Shift(r) => &r.part,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Pulse {
    t0: f64,
    k: f64,
}

#[derive(Clone, Debug)]
pub struct TurnRun {
    part: Part,
    ax: (f64, f64),
    reach: f64,
    out: f64,
    theta: f64,
    omega: f64,
    pulses: Vec<Pulse>,
    unit: f64,
    p: (f64, f64),
    v: (f64, f64),
    a: (f64, f64),
    started: bool,
}

#[derive(Clone, Debug)]
pub struct ShiftRun {
    part: Part,
    dir: (f64, f64),
    lobes: usize,
    x: [f64; 4],
    u: [f64; 4],
    shown: [f64; 4],
    mouth: f64,
    hold: Hold,
    press: f64,
    pv: f64,
    press_at: (f64, f64),
    p: (f64, f64),
    v: (f64, f64),
    a: (f64, f64),
    started: bool,
}

#[derive(Clone, Debug)]
struct Hold {
    on: bool,
    drag: (f64, f64),
    moved: bool,
    t0: f64,
    up: f64,
    cancel: bool,
    last: f64,
}

impl Hold {
    fn free() -> Self {
        Self {
            on: false,
            drag: (0.0, 0.0),
            moved: false,
            t0: f64::NEG_INFINITY,
            up: f64::NEG_INFINITY,
            cancel: false,
            last: f64::NEG_INFINITY,
        }
    }
}

#[derive(Clone, Debug)]
struct Pending {
    t: f64,
    run: usize,
    deg: f64,
}

#[derive(Clone, Debug)]
struct Twitches {
    next: f64,
    pending: Vec<Pending>,
    rng: Rng,
}

impl Twitches {
    fn new(seed: u64, now: f64) -> Self {
        let mut rng = Rng::new(seed);
        let next = now + TWITCH_FIRST + rng.next() * TWITCH_FIRST_SPREAD;
        Self { next, pending: Vec::new(), rng }
    }

    fn frame(&mut self, turns: &[usize], runs: &[Run], time: f64, gain: f64) {
        if gain <= 0.0 {
            self.pending.clear();
        }
        if time < self.next {
            return;
        }
        let ears: Vec<usize> = turns
            .iter()
            .copied()
            .filter(|i| matches!(&runs[*i], Run::Turn(r) if matches!(&r.part, Part::Ear(e) if e.twitch > 0.0)))
            .collect();
        if gain > 0.0 && !ears.is_empty() {
            let both = self.rng.next() < TWITCH_BOTH;
            let first = (self.rng.next() * ears.len() as f64).floor() as usize;
            for (k, i) in ears.iter().enumerate() {
                if !both && k != first {
                    continue;
                }
                let deg = ear_twitch(runs[*i].part()) * (0.8 + 0.4 * self.rng.next()) * gain;
                let t = time + if both && k != first { TWITCH_LAG + TWITCH_LAG_SPREAD * self.rng.next() } else { 0.0 };
                self.pending.push(Pending { t, run: *i, deg });
            }
        }
        let every = turns.first().map(|i| ear_every(runs[*i].part())).unwrap_or(EAR_EVERY);
        self.next = time + every.0 + self.rng.next() * (every.1 - every.0);
    }

    fn force(&mut self, run: usize, r: &mut TurnRun, time: f64) -> f64 {
        for q in self.pending.iter_mut().filter(|q| q.run == run && q.t <= time) {
            r.pulses.push(Pulse { t0: q.t, k: r.out * r.unit * q.deg * std::f64::consts::PI / 180.0 });
            q.t = f64::INFINITY;
        }
        if r.pulses.len() > PULSES {
            r.pulses.drain(0..r.pulses.len() - PULSES);
        }
        let mut push = 0.0;
        for q in &r.pulses {
            let u = time - q.t0;
            if u > 0.0 && u < TWITCH_PUSH {
                push += q.k * (std::f64::consts::PI * u / TWITCH_PUSH).sin().powi(2);
            }
        }
        if !r.pulses.is_empty() && time - r.pulses[0].t0 > TWITCH_PUSH {
            r.pulses.retain(|q| time - q.t0 <= TWITCH_PUSH);
        }
        push
    }

    fn settle(&mut self) {
        self.pending.retain(|q| q.t != f64::INFINITY);
    }
}

fn ear_twitch(p: &Part) -> f64 {
    match p {
        Part::Ear(e) => e.twitch,
        _ => 0.0,
    }
}

fn ear_every(p: &Part) -> (f64, f64) {
    match p {
        Part::Ear(e) => e.twitch_every,
        _ => EAR_EVERY,
    }
}

struct Input {
    dt: f64,
    time: f64,
    gain: f64,
    root: (f64, f64),
    roll: f64,
    mouth: f64,
    breath: f64,
}

/// Last touch-press timestamps (`SoftRig['touchT']`).
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub down: f64,
    pub up: f64,
    pub cancel: bool,
}

impl Default for Touch {
    fn default() -> Self {
        Self { down: f64::NEG_INFINITY, up: f64::NEG_INFINITY, cancel: false }
    }
}

/// Soft parts simulation rig (`SoftRig`).
pub struct Soft {
    pub runs: Vec<Run>,
    turns: Vec<usize>,
    shifts: Vec<usize>,
    twitches: Twitches,
    pub has_cheeks: bool,
    pub touch: Touch,
}

impl Soft {
    pub fn new(parts: Vec<Part>, mid_x: f64, seed: u64) -> Self {
        let mut runs = Vec::with_capacity(parts.len());
        for def in parts {
            match &def {
                Part::Ear(e) => {
                    let (root, tip) = (*e.spine.first().expect("a spine of 2"), *e.spine.last().expect("a spine of 2"));
                    let reach = ((tip.0 - root.0).powi(2) + (tip.1 - root.1).powi(2)).sqrt().max(1.0);
                    let ax = ((tip.0 - root.0) / reach, (tip.1 - root.1) / reach);
                    let out = (-ax.1 * (tip.0 - mid_x)).signum();
                    let unit = pulse_unit(e.hz, e.damp);
                    runs.push(Run::Turn(TurnRun {
                        part: def,
                        ax,
                        reach,
                        out: if out == 0.0 { 1.0 } else { out },
                        theta: 0.0,
                        omega: 0.0,
                        pulses: Vec::new(),
                        unit,
                        p: (0.0, 0.0),
                        v: (0.0, 0.0),
                        a: (0.0, 0.0),
                        started: false,
                    }));
                }
                Part::Cheek(c) => {
                    let center = c.center;
                    let dir = ((mid_x - center.0).signum(), 0.0);
                    runs.push(Run::Shift(ShiftRun {
                        part: def,
                        dir,
                        lobes: 1,
                        x: [0.0; 4],
                        u: [0.0; 4],
                        shown: [0.0; 4],
                        mouth: 0.0,
                        hold: Hold::free(),
                        press: 0.0,
                        pv: 0.0,
                        press_at: center,
                        p: (0.0, 0.0),
                        v: (0.0, 0.0),
                        a: (0.0, 0.0),
                        started: false,
                    }));
                }
                Part::Mass(m) => {
                    let lobes = m.lobes.len();
                    let anchor = m.anchor();
                    runs.push(Run::Shift(ShiftRun {
                        part: def,
                        dir: (0.0, 0.0),
                        lobes,
                        x: [0.0; 4],
                        u: [0.0; 4],
                        shown: [0.0; 4],
                        mouth: 0.0,
                        hold: Hold::free(),
                        press: 0.0,
                        pv: 0.0,
                        press_at: anchor,
                        p: (0.0, 0.0),
                        v: (0.0, 0.0),
                        a: (0.0, 0.0),
                        started: false,
                    }));
                }
                Part::Other { .. } => {}
            }
        }
        let turns: Vec<usize> = runs.iter().enumerate().filter(|(_, r)| matches!(r, Run::Turn(_))).map(|(i, _)| i).collect();
        let shifts: Vec<usize> = runs.iter().enumerate().filter(|(_, r)| matches!(r, Run::Shift(_))).map(|(i, _)| i).collect();
        let has_cheeks = shifts.iter().any(|i| matches!(&runs[*i], Run::Shift(r) if r.part.kind() == "cheek"));
        Self { runs, turns, shifts, twitches: Twitches::new(seed, 0.0), has_cheeks, touch: Touch::default() }
    }

    pub fn frame(&mut self, time: f64, gain: f64) {
        if !self.turns.is_empty() {
            self.twitches.frame(&self.turns, &self.runs, time, gain);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        dt: f64,
        time: f64,
        gains: (f64, f64, f64),
        mouth: f64,
        breath: f64,
        roll: f64,
        mut root: impl FnMut(&Part) -> (f64, f64),
    ) {
        let Soft { runs, twitches, touch, .. } = self;
        for (i, run) in runs.iter_mut().enumerate() {
            let gain = match run.part() {
                Part::Ear(_) => gains.0,
                Part::Cheek(_) => gains.1,
                _ => gains.2,
            };
            let input = Input { dt, time, gain, root: root(run.part()), roll, mouth, breath };
            match run {
                Run::Turn(r) => step_turn(twitches, i, r, input),
                Run::Shift(r) => step_shift(r, touch, input),
            }
        }
    }

    pub fn holding(&self) -> bool {
        self.shifts
            .iter()
            .any(|&i| matches!(&self.runs[i], Run::Shift(r) if r.hold.on))
    }

    pub fn down(&mut self, at: (f64, f64), time: f64) -> bool {
        if !at.0.is_finite() || !at.1.is_finite() {
            return false;
        }
        if let Some(i) = self.shifts.iter().copied().find(|i| matches!(&self.runs[*i], Run::Shift(r) if r.hold.on))
            && let Run::Shift(r) = &mut self.runs[i]
        {
            up(r, time, true, &mut self.touch);
        }
        let mut best: Option<(usize, f64)> = None;
        for &i in &self.shifts {
            if let Run::Shift(r) = &self.runs[i]
                && let Part::Cheek(c) = &r.part
            {
                let w = cheek_at(c, at.0, at.1);
                if w > 0.0 && best.is_none_or(|(_, bw)| w > bw) {
                    best = Some((i, w));
                }
            }
        }
        let Some((i, _)) = best else { return false };
        if let Run::Shift(r) = &mut self.runs[i] {
            r.hold = Hold { on: true, drag: (0.0, 0.0), moved: false, t0: time, up: f64::NEG_INFINITY, cancel: false, last: time };
            r.press_at = at;
        }
        self.touch = Touch { down: time, up: f64::NEG_INFINITY, cancel: false };
        true
    }

    pub fn move_to(&mut self, dx: f64, dy: f64, time: f64) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let Some(i) = self.shifts.iter().copied().find(|i| matches!(&self.runs[*i], Run::Shift(r) if r.hold.on)) else {
            return false;
        };
        if let Run::Shift(r) = &mut self.runs[i] {
            r.hold.drag = (dx, dy);
            r.hold.last = time;
            if !r.hold.moved && (dx * dx + dy * dy).sqrt() > DRAG_SLOP {
                r.hold.moved = true;
            }
        }
        true
    }

    pub fn release(&mut self, time: f64) -> bool {
        self.release_with(time, false)
    }

    pub fn release_with(&mut self, time: f64, cancel: bool) -> bool {
        let Some(i) = self.shifts.iter().copied().find(|i| matches!(&self.runs[*i], Run::Shift(r) if r.hold.on)) else {
            return false;
        };
        if let Run::Shift(r) = &mut self.runs[i] {
            up(r, time, cancel, &mut self.touch);
        }
        true
    }

    pub fn settle(&mut self) {
        self.twitches.settle();
    }
}

fn step_turn(twitches: &mut Twitches, index: usize, r: &mut TurnRun, k: Input) {
    if !(k.gain > 0.0) || !k.root.0.is_finite() || !k.root.1.is_finite() {
        rest_turn(r);
        return;
    }
    if !(k.dt > 0.0) {
        return;
    }
    follow(&mut r.p, &mut r.v, &mut r.a, &mut r.started, k.root.0, k.root.1, k.dt);
    let (hz, damp, hang, drive, max_angle) = match &r.part {
        Part::Ear(e) => (e.hz, e.damp, e.hang, e.drive, e.max_angle),
        _ => return,
    };
    let w = 2.0 * std::f64::consts::PI * hz;
    let rest = -hang.min(1.0) * k.gain * k.roll;
    let f0 = ear_inertia(r, drive, k.gain, k.roll);
    let f1 = twitches.force(index, r, k.time);
    let n = substeps(w, damp, k.dt);
    let h = k.dt / n as f64;
    for _ in 0..n {
        let alpha = -w * w * (r.theta - rest) - 2.0 * damp * w * r.omega + f0 + f1;
        r.omega += alpha * h;
        r.theta += r.omega * h;
    }
    let m = max_angle * std::f64::consts::PI / 180.0;
    if r.theta > m + rest {
        r.theta = m + rest;
        r.omega = r.omega.min(0.0);
    }
    if r.theta < -m + rest {
        r.theta = -m + rest;
        r.omega = r.omega.max(0.0);
    }
    if !r.theta.is_finite() || !r.omega.is_finite() || !r.a.0.is_finite() || !r.a.1.is_finite() {
        rest_turn(r);
    } else if rest.abs() < REST_ANGLE && r.theta.abs() < REST_ANGLE && r.omega.abs() < REST_SPEED && r.pulses.is_empty() {
        r.theta = 0.0;
        r.omega = 0.0;
    }
}

fn step_shift(r: &mut ShiftRun, touch: &mut Touch, k: Input) {
    if !(k.gain > 0.0) {
        rest_shift(r, touch);
        return;
    }
    if !(k.dt > 0.0) || !k.root.0.is_finite() || !k.root.1.is_finite() {
        return;
    }
    enum Params {
        Cheek { reach: f64, hz: f64, damp: f64, inward: f64, squish: f64 },
        Mass { hz: f64, damp: f64, pair_hz: f64, drive: f64, side: f64, lag: f64, talk: f64, breath: f64, max: f64 },
    }
    let params = match &r.part {
        Part::Cheek(c) => Params::Cheek { reach: c.reach, hz: c.hz, damp: c.damp, inward: c.inward, squish: c.squish },
        Part::Mass(m) => Params::Mass {
            hz: m.hz,
            damp: m.damp,
            pair_hz: m.pair_hz,
            drive: m.drive,
            side: m.side,
            lag: m.lag,
            talk: m.talk,
            breath: m.breath,
            max: m.max,
        },
        Part::Ear(_) | Part::Other { .. } => return,
    };
    match params {
        Params::Cheek { reach: reach0, hz, damp, inward, squish } => {
            if r.hold.on && k.time - r.hold.last > HOLD_LOST {
                up(r, k.time, true, touch);
            }
            let h = r.hold.clone();
            let held = h.on || (k.time - h.t0 < MIN_PRESS && h.up >= h.t0 && !h.cancel);
            let press_t = if held && !h.moved { 1.0 } else { 0.0 };
            if !held && r.x.iter().all(|v| *v == 0.0) && r.u.iter().all(|v| *v == 0.0) && r.press == 0.0 && r.pv == 0.0 {
                show_shift(r, k.gain);
                return;
            }
            let reach = k.gain * reach0;
            let (dx, dy) = if h.on && h.moved { drag_cap(h.drag.0, h.drag.1, r.dir, reach, inward) } else { (0.0, 0.0) };
            let tx = dx + press_t * squish * reach * r.dir.0;
            let ty = dy + press_t * squish * reach * r.dir.1;
            spring(
                r,
                0,
                2.0 * std::f64::consts::PI * if held { HOLD_HZ } else { hz },
                if held { HOLD_DAMP } else { damp },
                0.0,
                0.0,
                tx,
                ty,
                k.dt,
            );
            let wp = 2.0 * std::f64::consts::PI * if press_t > 0.0 { PRESS_IN_HZ } else { hz * 1.3 };
            let zp = if press_t > 0.0 { PRESS_IN_DAMP } else { damp };
            let m = substeps(wp, zp, k.dt);
            let hp = k.dt / m as f64;
            for _ in 0..m {
                r.pv += (-wp * wp * (r.press - press_t) - 2.0 * zp * wp * r.pv) * hp;
                r.press += r.pv * hp;
            }
            if !held
                && r.x.iter().all(|v| v.abs() < REST_PX)
                && r.u.iter().all(|v| v.abs() < REST_PX_SPEED)
                && r.press.abs() < 1e-5
                && r.pv.abs() < 1e-4
            {
                r.x = [0.0; 4];
                r.u = [0.0; 4];
                r.press = 0.0;
                r.pv = 0.0;
            }
        }
        Params::Mass { hz, damp, pair_hz, drive, side, lag, talk, breath, max } => {
            let mouth = k.mouth.clamp(0.0, 1.0);
            if !r.started {
                r.mouth = mouth;
            }
            follow(&mut r.p, &mut r.v, &mut r.a, &mut r.started, k.root.0, k.root.1, k.dt);
            let g = k.gain;
            let w = 2.0 * std::f64::consts::PI * hz;
            let w2 = w * w;
            let lm = 0.5 * max;
            let inv = 1.0 / k.dt.max(1e-4);
            let dm = (mouth - r.mouth).max(0.0) * inv;
            r.mouth = mouth;
            let fx = g * (-drive * side * r.a.0 - w2 * soft_limit(lag * r.v.0, lm));
            let fy = g * (-drive * r.a.1 - w2 * soft_limit(lag * r.v.1, lm) + talk * dm);
            let by = -g * breath * k.breath;
            spring(r, 0, w, damp, fx, fy, 0.0, by, k.dt);
            if r.lobes > 1 {
                spring(r, 1, w * pair_hz, damp, fx, fy, 0.0, by, k.dt);
            }
            if by == 0.0 && r.x.iter().all(|v| v.abs() < REST_PX) && r.u.iter().all(|v| v.abs() < REST_PX_SPEED) {
                r.x = [0.0; 4];
                r.u = [0.0; 4];
            }
        }
    }
    if !r.x.iter().all(|v| v.is_finite()) || !r.u.iter().all(|v| v.is_finite()) {
        rest_shift(r, touch);
        return;
    }
    show_shift(r, k.gain);
}

fn pulse_unit(hz: f64, damp: f64) -> f64 {
    let w = 2.0 * std::f64::consts::PI * hz;
    let h = 1.0 / 960.0;
    let (mut th, mut om, mut peak) = (0.0f64, 0.0f64, 0.0f64);
    let mut t = 0.0;
    while t < 0.6 {
        let f = if t < TWITCH_PUSH { (std::f64::consts::PI * t / TWITCH_PUSH).sin().powi(2) } else { 0.0 };
        om += (-w * w * th - 2.0 * damp * w * om + f) * h;
        th += om * h;
        peak = peak.max(th);
        t += h;
    }
    if peak > 0.0 { 1.0 / peak } else { 0.0 }
}

fn ear_inertia(r: &TurnRun, drive: f64, gain: f64, roll: f64) -> f64 {
    let (s, c) = roll.sin_cos();
    let (ex, ey) = (r.ax.0 * c - r.ax.1 * s, r.ax.0 * s + r.ax.1 * c);
    let across = -(r.a.0 * -ey + r.a.1 * ex) / r.reach;
    drive * gain * across
}

fn follow(p: &mut (f64, f64), v: &mut (f64, f64), a: &mut (f64, f64), started: &mut bool, wx: f64, wy: f64, dt: f64) {
    let inv = 1.0 / dt.max(1e-4);
    if !*started {
        *p = (wx, wy);
        *v = (0.0, 0.0);
        *a = (0.0, 0.0);
        *started = true;
    }
    let ks = (dt * 25.0).min(1.0);
    let vx = v.0 + ((wx - p.0) * inv - v.0) * ks;
    let vy = v.1 + ((wy - p.1) * inv - v.1) * ks;
    a.0 += ((vx - v.0) * inv - a.0) * ks;
    a.1 += ((vy - v.1) * inv - a.1) * ks;
    *p = (wx, wy);
    *v = (vx, vy);
}

#[allow(clippy::too_many_arguments)]
fn spring(r: &mut ShiftRun, j: usize, w: f64, z: f64, fx: f64, fy: f64, tx: f64, ty: f64, dt: f64) {
    let n = substeps(w, z, dt);
    let h = dt / n as f64;
    let (i, w2, c) = (2 * j, w * w, 2.0 * z * w);
    for _ in 0..n {
        r.u[i] += (-w2 * (r.x[i] - tx) - c * r.u[i] + fx) * h;
        r.u[i + 1] += (-w2 * (r.x[i + 1] - ty) - c * r.u[i + 1] + fy) * h;
        r.x[i] += r.u[i] * h;
        r.x[i + 1] += r.u[i + 1] * h;
    }
}

fn show_shift(r: &mut ShiftRun, cheek_gain: f64) {
    match &r.part {
        Part::Mass(m) => {
            r.shown[0] = soft_limit(r.x[0], m.max);
            r.shown[1] = soft_limit(r.x[1], m.max);
            if r.lobes > 1 {
                r.shown[2] = soft_limit(m.pair_gain * r.x[2], m.max);
                r.shown[3] = soft_limit(m.pair_gain * r.x[3], m.max);
            }
        }
        Part::Cheek(c) => {
            r.shown[0] = r.x[0];
            r.shown[1] = r.x[1];
            r.shown[3] = 0.0;
            r.shown[2] = if r.press == 0.0 { 0.0 } else { (r.press * c.press * cheek_gain).clamp(-DENT_MAX, DENT_MAX) };
        }
        Part::Ear(_) | Part::Other { .. } => {}
    }
}

fn soft_limit(v: f64, m: f64) -> f64 {
    m * (v / m).tanh()
}

fn rest_turn(r: &mut TurnRun) {
    r.theta = 0.0;
    r.omega = 0.0;
    r.started = false;
    r.pulses.clear();
}

fn rest_shift(r: &mut ShiftRun, touch: &mut Touch) {
    r.x = [0.0; 4];
    r.u = [0.0; 4];
    r.shown = [0.0; 4];
    r.started = false;
    r.mouth = 0.0;
    r.press = 0.0;
    r.pv = 0.0;
    if r.hold.on {
        touch.up = f64::NEG_INFINITY;
        touch.cancel = true;
    }
    r.hold = Hold::free();
}

fn up(r: &mut ShiftRun, time: f64, cancel: bool, touch: &mut Touch) {
    if r.hold.on {
        r.hold.on = false;
        r.hold.up = time;
        r.hold.cancel = cancel;
        touch.up = time;
        touch.cancel = cancel;
    }
}

/// Applies one soft part's current displacement to a layer's vertices (`moveVertices`).
pub fn move_vertices(r: &Run, idx: &[u32], d: &[f32], out: &mut [f32], rc: f64, rs: f64) {
    match r {
        Run::Turn(t) => {
            if t.theta == 0.0 {
                return;
            }
            for (k, v) in idx.iter().enumerate() {
                let a = t.theta * d[3 * k] as f64;
                if a == 0.0 {
                    continue;
                }
                let (s, c0) = a.sin_cos();
                let c = c0 - 1.0;
                let (qx, qy) = (d[3 * k + 1] as f64, d[3 * k + 2] as f64);
                let (dx, dy) = (c * qx - s * qy, s * qx + c * qy);
                let v = *v as usize;
                out[2 * v] += (dx * rc - dy * rs) as f32;
                out[2 * v + 1] += (dx * rs + dy * rc) as f32;
            }
        }
        Run::Shift(s) => match &s.part {
            Part::Cheek(c) => {
                if s.shown[0] == 0.0 && s.shown[1] == 0.0 && s.shown[2] == 0.0 {
                    return;
                }
                let rp = DENT_R * c.radius.0.min(c.radius.1);
                let inv_rp2 = 1.0 / (rp * rp);
                let (px, py) = s.press_at;
                for (k, v) in idx.iter().enumerate() {
                    let j = 4 * k;
                    let w = d[j] as f64;
                    let mut ux = s.shown[0] * w;
                    let mut uy = s.shown[1] * w;
                    if s.shown[2] != 0.0 {
                        let qx = d[j + 2] as f64 - px;
                        let qy = d[j + 3] as f64 - py;
                        let g = (-(qx * qx + qy * qy) * inv_rp2).exp() * d[j + 1] as f64 * s.shown[2];
                        ux -= g * qx;
                        uy -= g * qy;
                    }
                    if ux == 0.0 && uy == 0.0 {
                        continue;
                    }
                    let v = *v as usize;
                    out[2 * v] += (ux * rc - uy * rs) as f32;
                    out[2 * v + 1] += (ux * rs + uy * rc) as f32;
                }
            }
            Part::Mass(m) => {
                if s.shown[0] == 0.0 && s.shown[1] == 0.0 && s.shown[2] == 0.0 && s.shown[3] == 0.0 {
                    return;
                }
                let (x, y) = (s.shown[0], s.shown[1]);
                let two = s.lobes > 1;
                let (x2, y2) = if two { (s.shown[2], s.shown[3]) } else { (x, y) };
                let sq = m.squash;
                for (k, v) in idx.iter().enumerate() {
                    let j = 6 * k;
                    let (ka, kb, pa, pb) = (d[j] as f64, d[j + 1] as f64, d[j + 2] as f64, d[j + 3] as f64);
                    let ox = ka * (x * pa - sq * y * d[j + 4] as f64) + kb * (x2 * pb - sq * y2 * d[j + 5] as f64);
                    let oy = ka * y * pa + kb * y2 * pb;
                    let v = *v as usize;
                    out[2 * v] += ox as f32;
                    out[2 * v + 1] += oy as f32;
                }
            }
            Part::Ear(_) | Part::Other { .. } => {}
        },
    }
}

fn substeps(w: f64, z: f64, dt: f64) -> usize {
    let a = w * w * dt * dt;
    let b = 2.0 * z * w * dt;
    let mut n = 1;
    while a / (n * n) as f64 + 2.0 * b / n as f64 > 1.0 && n < 32 {
        n += 1;
    }
    n
}

fn drag_cap(dx: f64, dy: f64, dir: (f64, f64), reach: f64, inward: f64) -> (f64, f64) {
    let k = inward.max(1e-3);
    let a = dx * dir.0 + dy * dir.1;
    let tx = dx - a * dir.0;
    let ty = dy - a * dir.1;
    let ia = if a > 0.0 { a / k } else { a };
    let l = (ia * ia + tx * tx + ty * ty).sqrt();
    if !(l > 1e-6) || !(reach > 0.0) {
        return (0.0, 0.0);
    }
    let c = reach * (l / reach).tanh() / l;
    let ca = ia * c * if a > 0.0 { k } else { 1.0 };
    (ca * dir.0 + tx * c, ca * dir.1 + ty * c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::{Cheek, Shared};

    fn dent(r: &Run) -> f64 {
        match r {
            Run::Shift(s) if s.part.kind() == "cheek" => s.shown[2],
            _ => 0.0,
        }
    }

    #[test]
    fn a_press_dents_a_cheek_and_lets_go() {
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
        let mut soft = Soft::new(vec![Part::Cheek(c)], 128.0, 7);
        let dt = 1.0 / 120.0;
        let is_still = |soft: &Soft| {
            soft.runs.iter().all(|r| match r {
                Run::Turn(t) => t.theta == 0.0,
                Run::Shift(s) => s.shown.iter().all(|v| *v == 0.0),
            })
        };
        for i in 0..60 {
            soft.step(dt, i as f64 * dt, (0.0, 1.0, 0.0), 0.0, 0.0, 0.0, |_| (100.0, 100.0));
        }
        assert!(is_still(&soft), "at rest it is still");
        soft.down((100.0, 100.0), 0.5);
        for i in 0..60 {
            soft.step(dt, 0.5 + i as f64 * dt, (0.0, 1.0, 0.0), 0.0, 0.0, 0.0, |_| (100.0, 100.0));
        }
        assert!(dent(&soft.runs[0]) > 0.0, "the press dents it");
        soft.release(1.0);
        for i in 0..240 {
            soft.step(dt, 1.0 + i as f64 * dt, (0.0, 1.0, 0.0), 0.0, 0.0, 0.0, |_| (100.0, 100.0));
        }
        assert!(is_still(&soft), "let go, it comes back");
    }
}
