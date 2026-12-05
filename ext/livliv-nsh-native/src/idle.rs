//! Idle motion played when nothing else drives the character: breathing, blinks, saccades,
//! pointer attention, and periodic idle moves.

use crate::params::{Params, Rng, blink_open, blink_over, smooth};

/// Soft saturation: `v` up to `k`, then easing smoothly toward `cap`.
fn knee(v: f64, k: f64, cap: f64) -> f64 {
    let a = v.abs();
    if a <= k {
        v
    } else {
        v.signum() * (k + (cap - k) * ((a - k) / (cap - k)).tanh())
    }
}

/// Attack-hold-decay envelope `s` seconds after an event.
fn env(s: f64, a: f64, h: f64, d: f64) -> f64 {
    if s < 0.0 || s > a + h + d {
        0.0
    } else if s < a {
        smooth(0.0, a, s)
    } else {
        1.0 - smooth(a + h, a + h + d, s)
    }
}

/// Smooth 1D value noise in `-1..1` (`noise`).
fn noise(t: f64, seed: f64) -> f64 {
    let h = |n: f64| {
        let x = (n * 127.1 + seed * 311.7).sin() * 43_758.545_3;
        x - x.floor()
    };
    let i = t.floor();
    let f = t - i;
    let u = f * f * (3.0 - 2.0 * f);
    (h(i) * (1.0 - u) + h(i + 1.0) * u) * 2.0 - 1.0
}

/// Two-octave fractal Brownian motion (`fbm`).
fn fbm(t: f64, seed: f64) -> f64 {
    noise(t, seed) * 0.7 + noise(t * 2.3, seed + 17.0) * 0.3
}

/// Keyframed track, cubic Hermite through the keys, flat outside endpoints (`sample`).
fn sample(k: &[[f64; 2]], t: f64) -> f64 {
    if t <= k[0][0] {
        return k[0][1];
    }
    let n = k.len() - 1;
    if t >= k[n][0] {
        return k[n][1];
    }
    let mut i = 0;
    while t > k[i + 1][0] {
        i += 1;
    }
    let slope = |j: usize| -> f64 {
        if j == 0 || j >= n {
            0.0
        } else {
            (k[j + 1][1] - k[j - 1][1]) / (k[j + 1][0] - k[j - 1][0])
        }
    };
    let h = k[i + 1][0] - k[i][0];
    let u = (t - k[i][0]) / h;
    let u2 = u * u;
    let u3 = u2 * u;
    (2.0 * u3 - 3.0 * u2 + 1.0) * k[i][1]
        + (u3 - 2.0 * u2 + u) * slope(i) * h
        + (-2.0 * u3 + 3.0 * u2) * k[i + 1][1]
        + (u3 - u2) * slope(i + 1) * h
}

/// One idle move definition (`Move`).
#[derive(Clone, Copy, Debug)]
struct MoveDef {
    dur: f64,
    tracks: &'static [(&'static str, &'static [[f64; 2]])],
}

/// Built-in idle moves (`IDLE_MOVES`).
const IDLE_MOVES: &[(&str, MoveDef)] = &[
    (
        "glance",
        MoveDef {
            dur: 4.0,
            tracks: &[
                (
                    "eyeBallX",
                    &[[0.0, 0.0], [0.15, 0.8], [2.5, 0.75], [2.8, 0.0]],
                ),
                (
                    "eyeBallY",
                    &[[0.0, 0.0], [0.15, 0.25], [2.5, 0.2], [2.8, 0.0]],
                ),
                (
                    "angleX",
                    &[[0.0, 0.0], [0.6, 11.0], [2.5, 10.0], [3.4, 0.0]],
                ),
                (
                    "angleY",
                    &[[0.0, 0.0], [0.6, 4.0], [2.5, 3.0], [3.4, 0.0]],
                ),
                (
                    "angleZ",
                    &[[0.0, 0.0], [0.7, -4.0], [2.5, -3.0], [3.4, 0.0]],
                ),
                (
                    "bodyX",
                    &[[0.0, 0.0], [1.0, 2.0], [2.6, 1.5], [3.8, 0.0]],
                ),
                (
                    "brow",
                    &[[0.0, 0.0], [0.4, 0.25], [2.5, 0.2], [3.2, 0.0]],
                ),
                (
                    "breath",
                    &[[0.0, 0.1], [0.6, 0.7], [2.6, 0.6], [3.6, 0.0], [4.0, 0.15]],
                ),
            ],
        },
    ),
    (
        "lookAround",
        MoveDef {
            dur: 5.0,
            tracks: &[
                (
                    "eyeBallX",
                    &[
                        [0.0, 0.0],
                        [0.2, -0.8],
                        [1.4, -0.75],
                        [1.7, 0.1],
                        [2.0, 0.8],
                        [3.2, 0.75],
                        [3.5, 0.0],
                    ],
                ),
                (
                    "angleX",
                    &[
                        [0.0, 0.0],
                        [0.7, -15.0],
                        [1.5, -14.0],
                        [2.4, 15.0],
                        [3.3, 14.0],
                        [4.2, 0.0],
                    ],
                ),
                (
                    "angleY",
                    &[[0.0, 0.0], [0.8, 3.0], [2.4, 3.0], [4.2, 0.0]],
                ),
                (
                    "angleZ",
                    &[[0.0, 0.0], [0.8, 3.0], [1.7, 0.0], [2.5, -3.0], [4.2, 0.0]],
                ),
                (
                    "bodyX",
                    &[[0.0, 0.0], [1.0, -3.0], [2.7, 3.0], [4.4, 0.0]],
                ),
                (
                    "brow",
                    &[[0.0, 0.0], [0.5, 0.3], [3.4, 0.25], [4.2, 0.0]],
                ),
                (
                    "breath",
                    &[[0.0, 0.2], [0.6, 0.8], [3.4, 0.7], [4.4, 0.0], [5.0, 0.1]],
                ),
            ],
        },
    ),
    (
        "sway",
        MoveDef {
            dur: 6.0,
            tracks: &[
                (
                    "bodyZ",
                    &[[0.0, 0.0], [1.5, 3.5], [3.0, -3.5], [4.5, 3.0], [6.0, 0.0]],
                ),
                (
                    "bodyX",
                    &[[0.0, 0.0], [1.5, 2.0], [3.0, -2.0], [4.5, 1.5], [6.0, 0.0]],
                ),
                (
                    "angleZ",
                    &[[0.0, 0.0], [1.6, -7.0], [3.1, 7.0], [4.6, -6.0], [6.0, 0.0]],
                ),
                (
                    "angleX",
                    &[[0.0, 0.0], [1.6, 4.0], [3.1, -4.0], [4.6, 3.0], [6.0, 0.0]],
                ),
                (
                    "eyeBallX",
                    &[[0.0, 0.0], [1.6, -0.25], [3.1, 0.25], [4.6, -0.2], [6.0, 0.0]],
                ),
                ("eye", &[[0.0, 1.0], [0.8, 0.88], [5.2, 0.88], [6.0, 1.0]]),
                (
                    "breath",
                    &[
                        [0.0, 0.0],
                        [0.75, 1.0],
                        [1.5, 0.0],
                        [2.25, 1.0],
                        [3.0, 0.0],
                        [3.75, 1.0],
                        [4.5, 0.0],
                        [5.25, 0.8],
                        [6.0, 0.0],
                    ],
                ),
            ],
        },
    ),
    (
        "think",
        MoveDef {
            dur: 4.4,
            tracks: &[
                (
                    "eyeBallX",
                    &[[0.0, 0.0], [0.3, -0.6], [3.4, -0.55], [3.8, 0.0]],
                ),
                (
                    "eyeBallY",
                    &[[0.0, 0.0], [0.3, 0.6], [3.4, 0.55], [3.8, 0.0]],
                ),
                (
                    "angleX",
                    &[[0.0, 0.0], [0.8, -9.0], [3.4, -8.0], [4.2, 0.0]],
                ),
                (
                    "angleY",
                    &[[0.0, 0.0], [0.8, 6.0], [3.4, 5.0], [4.2, 0.0]],
                ),
                (
                    "angleZ",
                    &[[0.0, 0.0], [0.9, 6.0], [3.4, 5.0], [4.2, 0.0]],
                ),
                (
                    "brow",
                    &[[0.0, 0.0], [0.6, 0.35], [3.4, 0.3], [4.2, 0.0]],
                ),
                ("eye", &[[0.0, 1.0], [0.6, 0.92], [3.4, 0.92], [4.0, 1.0]]),
            ],
        },
    ),
    (
        "lookDown",
        MoveDef {
            dur: 2.4,
            tracks: &[
                (
                    "eyeBallY",
                    &[[0.0, 0.0], [0.2, -0.85], [1.4, -0.8], [1.65, 0.0]],
                ),
                (
                    "eyeBallX",
                    &[[0.0, 0.0], [0.2, -0.1], [1.4, -0.1], [1.65, 0.0]],
                ),
                (
                    "angleY",
                    &[[0.0, 0.0], [0.45, -8.0], [1.4, -7.0], [1.9, 1.0], [2.4, 0.0]],
                ),
                (
                    "angleZ",
                    &[[0.0, 0.0], [0.5, 2.0], [1.5, 2.0], [2.4, 0.0]],
                ),
                ("eye", &[[0.0, 1.0], [0.3, 0.8], [1.4, 0.8], [1.65, 1.0]]),
            ],
        },
    ),
];

/// Stiffness and damping ratio per head/body spring (`SPRING`).
const SPRING: [(f64, f64); 5] = [(55.0, 0.72), (55.0, 0.72), (45.0, 0.75), (14.0, 0.9), (12.0, 0.9)];

/// Style settings for the idle motion (`IdleStyle`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct IdleStyle {
    wander: f64,
    look: f64,
    moves: f64,
    body_turn: f64,
    body_tilt: f64,
    smile: f64,
}

const IDLE_STYLE: IdleStyle = IdleStyle {
    wander: 1.0,
    look: 1.0,
    moves: 1.0,
    body_turn: 0.0,
    body_tilt: 0.0,
    smile: 0.4,
};

/// Pointer-attention tuning constants (`ATTEND`).
struct AttendDef {
    yaw: f64,
    yaw_knee: f64,
    yaw_cap: f64,
    pitch: f64,
    pitch_knee: f64,
    pitch_cap: f64,
    roll: f64,
    roll_knee: f64,
    roll_cap: f64,
    lean: f64,
    body_turn: f64,
    eye_x: f64,
    eye_y: f64,
    eye_x_cap: f64,
    eye_y_cap: f64,
    eye_knee: f64,
    hold: f64,
}

const ATTEND: AttendDef = AttendDef {
    yaw: 9.0,
    yaw_knee: 10.0,
    yaw_cap: 13.0,
    pitch: 5.0,
    pitch_knee: 6.0,
    pitch_cap: 10.0,
    roll: 2.0,
    roll_knee: 8.0,
    roll_cap: 12.0,
    lean: 0.0,
    body_turn: 1.5,
    eye_x: 1.0,
    eye_y: 0.8,
    eye_x_cap: 0.78,
    eye_y_cap: 0.55,
    eye_knee: 0.7,
    hold: 2.2,
};

/// Pointer attention target state (`pointer`).
#[derive(Clone, Copy, Debug)]
pub struct PointerState {
    pub x: f64,
    pub y: f64,
    pub d: f64,
    pub on: bool,
    pub keep: Option<bool>,
}

impl Default for PointerState {
    fn default() -> Self {
        PointerState {
            x: 0.0,
            y: 0.0,
            d: 99.0,
            on: false,
            keep: None,
        }
    }
}

/// Pointer attention state (`att`).
#[derive(Clone, Copy, Debug)]
struct AttendState {
    px: f64,
    py: f64,
    on: bool,
    moved: f64,
    speed: f64,
    engaged: bool,
    since: f64,
    x: f64,
    y: f64,
    slow: [f64; 2],
    soft: f64,
    side: f64,
    notice: f64,
    back: f64,
    smile: f64,
    smiled: f64,
    jitter: [f64; 2],
}

impl Default for AttendState {
    fn default() -> Self {
        AttendState {
            px: 0.0,
            py: 0.0,
            on: false,
            moved: -99.0,
            speed: 0.0,
            engaged: false,
            since: 0.0,
            x: 0.0,
            y: 0.0,
            slow: [0.0, 0.0],
            soft: 0.0,
            side: 1.0,
            notice: -99.0,
            back: -99.0,
            smile: -99.0,
            smiled: -99.0,
            jitter: [0.0, 0.0],
        }
    }
}

/// Body follow lag state (`fol`).
#[derive(Clone, Copy, Debug, Default)]
struct FollowState {
    x: f64,
    z: f64,
    x2: f64,
    z2: f64,
}

/// Active idle move playback state (`move`).
#[derive(Clone, Copy, Debug)]
struct MoveState {
    id: &'static str,
    t: f64,
    side: f64,
    fade: f64,
}

/// One second-order spring state.
#[derive(Clone, Copy, Debug)]
struct SpringState {
    x: f64,
    v: f64,
}

/// Idle animation controller (`LivelyIdle`).
pub struct LivelyIdle {
    pub next_blink: f64,
    pub blink_t: f64,
    blink_at: f64,
    pub look: [f64; 2],
    pub blink_rate: f64,
    blink_hold: f64,
    next_saccade: f64,
    gaze: [f64; 2],
    pub busy: bool,
    pub hold: bool,
    moves: f64,
    style: IdleStyle,
    shown: [f64; 2],
    pub pointer: PointerState,
    pub tracked: bool,
    face_free: bool,
    smiling: bool,
    att: AttendState,
    fol: FollowState,
    move_: Option<MoveState>,
    next_move: f64,
    last: Option<&'static str>,
    s: [SpringState; 5],
    aim: Option<[f64; 5]>,
    breath_phase: f64,
    breath_period: f64,
    double: bool,
    seed: f64,
    rng: Rng,
    eased_eye: [f64; 2],
    eased_brow: f64,
}

impl LivelyIdle {
    pub fn new(seed: f64) -> Self {
        let rng = Rng::new(seed as u64);
        LivelyIdle {
            next_blink: 2.0,
            blink_t: -1.0,
            blink_at: -99.0,
            look: [0.0, 0.0],
            blink_rate: 1.0,
            blink_hold: 0.0,
            next_saccade: 1.0,
            gaze: [0.0, 0.0],
            busy: false,
            hold: false,
            moves: 1.0,
            style: IDLE_STYLE,
            shown: [0.0, 0.0],
            pointer: PointerState::default(),
            tracked: false,
            face_free: true,
            smiling: false,
            att: AttendState::default(),
            fol: FollowState::default(),
            move_: None,
            next_move: 6.0,
            last: None,
            s: [SpringState { x: 0.0, v: 0.0 }; 5],
            aim: None,
            breath_phase: 0.0,
            breath_period: 3.8,
            double: false,
            seed,
            rng,
            eased_eye: [0.0, 0.0],
            eased_brow: 0.0,
        }
    }

    /// Breathing cycle phase (`breath`).
    fn breath(&mut self, dt: f64) -> f64 {
        self.breath_phase += dt / self.breath_period;
        if self.breath_phase >= 1.0 {
            self.breath_phase -= 1.0;
            self.breath_period = 3.2 + self.rng.next() * 1.4;
        }
        let x = self.breath_phase;
        if x < 0.4 {
            smooth(0.0, 0.4, x)
        } else if x < 0.88 {
            1.0 - smooth(0.4, 0.88, x)
        } else {
            0.0
        }
    }

    /// Updates pointer-attention engagement and soft-squint/smile timers (`attend`).
    fn attend(&mut self, t: f64, dt: f64) {
        let q = self.pointer;
        let mut a = self.att;
        // onto the stage: the brows flash, the chin lifts a little; the side the head tilts to while resting
        if q.on && !a.on {
            a.notice = t;
            a.moved = t;
            a.px = q.x;
            a.py = q.y;
            a.side = if self.rng.next() < 0.5 { -1.0 } else { 1.0 };
        }
        if q.on {
            let step = (q.x - a.px).hypot(q.y - a.py);
            a.speed += (step / dt.max(1e-3) - a.speed) * (dt / 0.15).min(1.0);
            if step > 0.003 {
                a.moved = t;
            }
            a.px = q.x;
            a.py = q.y;
        } else {
            a.speed *= (1.0 - dt / 0.15).max(0.0);
        }
        a.on = q.on;
        // it holds the attention while it moves, for `hold` seconds after, and while it is on the face
        let on_face = q.on && q.d < 1.0;
        let engaged = q.on && (on_face || q.keep.unwrap_or(false) || t - a.moved < ATTEND.hold);
        if engaged != a.engaged {
            // it rested elsewhere or left, after holding the attention a while: look back at the viewer
            if !engaged && t - a.since > 0.8 {
                a.back = t;
                self.next_move = self.next_move.max(t + 6.0);
            }
            a.since = t;
            a.engaged = engaged;
        }
        // resting on the face 1.2 s: a smile the first time, then now and then (style.smile), at most every 25 s
        let sm = self.style.smile;
        if on_face
            && t - a.moved > 1.2
            && sm > 0.0
            && self.face_free
            && !self.busy
            && !self.hold
            && t - a.smiled > 25.0
            && t > a.smile + 1.6
        {
            if a.smiled < 0.0 || self.rng.next() < sm {
                a.smile = t;
            }
            a.smiled = t;
        }
        let smiling = t >= a.smile && t < a.smile + 1.6;
        let soft = if smiling {
            0.0
        } else {
            (if on_face && t - a.moved > 0.5 { 1.0_f64 } else { 0.0_f64 })
                .max(env(t - a.back, 0.2, 0.6, 0.6))
        };
        a.soft += (soft - a.soft) * (dt / 0.25).min(1.0);
        a.x = if engaged { q.x } else { 0.0 };
        a.y = if engaged { q.y } else { 0.0 };
        self.att = a;
    }

    /// Brow lift from pointer attention (`attendBrow`).
    fn attend_brow(&self, t: f64) -> f64 {
        let a = &self.att;
        let q = self.pointer;
        let near = if q.on && t - a.moved < 0.3 {
            1.0 - smooth(1.0, 2.2, q.d)
        } else {
            0.0
        };
        0.7_f64.min(
            0.4 * smooth(0.35, 0.9, a.y)
                + 0.3 * smooth(1.5, 5.0, a.speed)
                + 0.15 * near
                + 0.45 * env(t - a.notice, 0.08, 0.25, 0.35)
                + 0.2 * env(t - a.back, 0.15, 0.3, 0.5)
                + 0.12 * a.soft,
        )
    }

    /// Active idle move track value blended over `rest` (`mv`).
    fn mv(&self, key: &str, rest: f64, m: Option<MoveState>, w: f64) -> f64 {
        let Some(m) = m else { return rest };
        let Some(def) = IDLE_MOVES.iter().find(|(id, _)| *id == m.id).map(|(_, d)| d) else {
            return rest;
        };
        let Some((_, tr)) = def.tracks.iter().find(|(k, _)| *k == key) else {
            return rest;
        };
        let v = sample(tr, m.t);
        let mirrored = if matches!(key, "angleX" | "angleZ" | "bodyX" | "bodyZ" | "eyeBallX") {
            m.side
        } else {
            1.0
        };
        rest + (v * mirrored - rest) * w * self.moves
            * if key.starts_with("angle") || key.starts_with("body") {
                self.style.moves
            } else {
                1.0
            }
    }

    /// Advances idle motion by `dt` seconds at clock `t` and writes idle-driven channels into `p` (`apply`).
    pub fn apply(&mut self, p: &mut Params, t: f64, dt: f64) {
        // a spring stepped backwards runs away (a player's first frame can come with a step below zero)
        let dt = if dt > 0.0 { dt.min(0.1) } else { 0.0 };
        let st = self.style;
        // Attend mode follows the pointer with the face; under webcam tracking, fall back to turn idle.
        let a_attend = !self.tracked;
        if a_attend {
            self.attend(t, dt);
        }
        // the move: started now and then while idle, faded out (0.4 s) when the character starts talking, or
        // (attend) when the pointer holds its attention: it is looking at it
        let quiet = self.busy || self.hold || (a_attend && self.att.engaged);
        if self.move_.is_some() {
            let m = self.move_.as_mut().unwrap();
            m.t += dt;
            if quiet {
                m.fade = (m.fade - dt / 0.4).max(0.0);
            }
            let done = m.t >= IDLE_MOVES.iter().find(|(id, _)| *id == m.id).unwrap().1.dur
                || m.fade <= 0.0;
            if done {
                self.move_ = None;
            }
        } else if quiet {
            self.next_move = self.next_move.max(t + 3.0);
        } else if self.moves > 0.0 && t > self.next_move {
            let ids: Vec<&'static str> = IDLE_MOVES
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| Some(*id) != self.last)
                .collect();
            let id = ids[(self.rng.next() * ids.len() as f64).floor() as usize];
            let side = if self.rng.next() < 0.5 { -1.0 } else { 1.0 };
            self.move_ = Some(MoveState { id, t: 0.0, side, fade: 1.0 });
            self.last = Some(id);
            let dur = IDLE_MOVES.iter().find(|(i, _)| *i == id).unwrap().1.dur;
            self.next_move = t + dur + 10.0 + self.rng.next() * 10.0;
        }
        let m = self.move_;
        let w = match m {
            Some(m) => {
                let dur = IDLE_MOVES.iter().find(|(id, _)| *id == m.id).unwrap().1.dur;
                m.fade * smooth(0.0, 0.15, m.t) * (1.0 - smooth(dur - 0.25, dur, m.t))
            }
            None => 0.0,
        };

        // blinks: fast close (75 ms), shut for blinkHold, slower open (120 ms), one in six followed by a second one
        let mut open = 1.0;
        if self.blink_t < 0.0 && t > self.next_blink {
            self.blink_t = 0.0;
            self.blink_at = t;
        }
        if self.blink_t >= 0.0 {
            self.blink_t += dt;
            open = blink_open(self.blink_t, self.blink_hold);
            if blink_over(self.blink_t, self.blink_hold) {
                self.blink_t = -1.0;
                if !self.double && self.rng.next() < 0.18 {
                    self.double = true;
                    self.next_blink = t + 0.08;
                } else {
                    self.double = false;
                    self.next_blink =
                        t + (1.8 + self.rng.next() * 3.8) / self.blink_rate.max(0.2);
                }
            }
        }
        let eye = self.mv("eye", 1.0, m, w).clamp(0.0, 1.0) * open;
        // (attend: a soft squint while the pointer rests on the face, and a moment as the character looks back)
        p.eye_l_open = if a_attend {
            eye * (1.0 - 0.16 * self.att.soft)
        } else {
            eye
        };
        p.eye_r_open = p.eye_l_open;

        let sd = self.seed;
        let lk = st.look;
        let wd = st.wander;
        let (gx, gy, target): (f64, f64, [f64; 5]) = if a_attend {
            // the eyes lead: straight to the attention (the pointer, or the viewer), a small drift of their own at
            // saccades, never past 70 % of their travel; the head follows through its springs, only so far
            let mut a = self.att;
            let k = &ATTEND;
            if t > self.next_saccade {
                a.jitter = [
                    (self.rng.next() - 0.5) * 0.2,
                    (self.rng.next() - 0.5) * 0.16,
                ];
                self.next_saccade = t + 0.6 + self.rng.next() * 1.6;
            }
            self.gaze = [k.eye_x * a.x + a.jitter[0], k.eye_y * a.y + a.jitter[1]];
            // the limit is an ellipse (a diagonal glance reaches the almond's corners, where the lids cut the iris first)
            let ex = self.gaze[0] + self.mv("eyeBallX", 0.0, m, w);
            let ey = self.gaze[1] + self.mv("eyeBallY", 0.0, m, w);
            let e = (ex / k.eye_x_cap).hypot(ey / k.eye_y_cap);
            let kk = if e > k.eye_knee {
                knee(e, k.eye_knee, 1.0) / e
            } else {
                1.0
            };
            let gx = ex * kk;
            let gy = ey * kk;
            // a big, quick shift of the gaze comes with a blink: a step of 0.5 away from where the gaze has been
            // over the last ~0.35 s, not within 1.2 s of the last blink
            let s = &mut a.slow;
            if (gx - s[0]).hypot(gy - s[1]) > 0.5 {
                if self.blink_t < 0.0 && t - self.blink_at > 1.2 {
                    self.next_blink = self.next_blink.min(t);
                }
                s[0] = gx;
                s[1] = gy;
            }
            s[0] += (gx - s[0]) * (dt / 0.35).min(1.0);
            s[1] += (gy - s[1]) * (dt / 0.35).min(1.0);
            // a small lift of the chin as it notices the pointer, a small nod as it looks back
            let nod = if self.moves > 0.0 {
                3.0 * env(t - a.notice, 0.12, 0.15, 0.5)
                    - 2.5 * env(t - a.back, 0.15, 0.1, 0.45)
            } else {
                0.0
            };
            let target = [
                knee(
                    a.x * k.yaw * lk + fbm(t * 0.17, sd) * 4.0 * wd + self.gaze[0] * 2.0
                        + self.mv("angleX", 0.0, m, w),
                    k.yaw_knee,
                    k.yaw_cap,
                ),
                knee(
                    a.y * k.pitch * lk + fbm(t * 0.13, sd + 1.0) * 3.0 * wd + self.gaze[1] * 2.0
                        + nod
                        + self.mv("angleY", 0.0, m, w),
                    k.pitch_knee,
                    k.pitch_cap,
                ),
                // the tilt toward the pointer's side (+angleZ: the top of the head to the viewer's right)
                knee(
                    a.x * k.roll * lk + a.side * 3.0 * a.soft + fbm(t * 0.11, sd + 2.0) * 5.0 * wd
                        + self.mv("angleZ", 0.0, m, w),
                    k.roll_knee,
                    k.roll_cap,
                ),
                a.x * k.body_turn * lk + fbm(t * 0.09, sd + 3.0) * 3.0 * wd
                    + self.mv("bodyX", 0.0, m, w),
                a.x * k.lean * lk + fbm(t * 0.08, sd + 4.0) * 2.5 * wd
                    + self.mv("bodyZ", 0.0, m, w),
            ];
            self.att = a;
            (gx, gy, target)
        } else {
            // eyes lead the head: saccades toward the pointer (and the move's gaze), the head follows
            if t > self.next_saccade {
                self.gaze = [
                    self.look[0] + (self.rng.next() - 0.5) * 0.25,
                    self.look[1] * 0.8 + (self.rng.next() - 0.5) * 0.2,
                ];
                self.next_saccade = t + 0.6 + self.rng.next() * 1.6;
            }
            let gx = (self.gaze[0] * 1.2 + self.mv("eyeBallX", 0.0, m, w)).clamp(-1.0, 1.0);
            let gy = (self.gaze[1] + self.mv("eyeBallY", 0.0, m, w)).clamp(-1.0, 1.0);
            let target = [
                self.look[0] * 20.0 * lk + fbm(t * 0.17, sd) * 7.0 * wd + self.gaze[0] * 5.0
                    + self.mv("angleX", 0.0, m, w),
                self.look[1] * 13.0 * lk + fbm(t * 0.13, sd + 1.0) * 4.0 * wd + self.gaze[1] * 3.0
                    + self.mv("angleY", 0.0, m, w),
                -self.look[0] * 4.0 * lk + fbm(t * 0.11, sd + 2.0) * 6.0 * wd
                    + self.mv("angleZ", 0.0, m, w),
                self.look[0] * 4.0 * lk + fbm(t * 0.09, sd + 3.0) * 3.0 * wd
                    + self.mv("bodyX", 0.0, m, w),
                fbm(t * 0.08, sd + 4.0) * 2.5 * wd + self.mv("bodyZ", 0.0, m, w),
            ];
            (gx, gy, target)
        };
        let ke = (dt * 18.0).min(1.0);
        self.eased_eye[0] += (gx - self.eased_eye[0]) * ke;
        self.eased_eye[1] += (gy - self.eased_eye[1]) * ke;
        p.eye_ball_x = self.eased_eye[0];
        p.eye_ball_y = self.eased_eye[1];

        let n = (dt / (1.0 / 120.0)).ceil().max(1.0) as usize;
        let aim = self.aim.get_or_insert(target);
        for (i, (spring, (k, z))) in self.s.iter_mut().zip(SPRING.iter()).enumerate() {
            let c = 2.0 * k.sqrt() * z;
            for _ in 0..n {
                aim[i] += (target[i] - aim[i]) * (dt / n as f64 / 0.12).min(1.0);
                spring.v += (k * (aim[i] - spring.x) - c * spring.v) * (dt / n as f64);
                spring.x += spring.v * (dt / n as f64);
            }
            match i {
                0 => p.angle_x = spring.x,
                1 => p.angle_y = spring.x,
                2 => p.angle_z = spring.x,
                3 => p.body_x = spring.x,
                _ => p.body_z = spring.x,
            }
        }
        // the body takes its share of the head's turn and tilt as shown, through two 0.12 s lags (~0.25 s behind)
        let fl = &mut self.fol;
        let a = (dt / 0.12).min(1.0);
        fl.x += (st.body_turn * self.shown[0] - fl.x) * a;
        fl.x2 += (fl.x - fl.x2) * a;
        fl.z += (st.body_tilt * self.shown[1] - fl.z) * a;
        fl.z2 += (fl.z - fl.z2) * a;
        if st.body_turn != 0.0 || st.body_tilt != 0.0 {
            p.body_x = (p.body_x + fl.x2).clamp(-10.0, 10.0);
            p.body_z = (p.body_z + fl.z2).clamp(-10.0, 10.0);
        }
        let br = self.breath(dt);
        p.breath = self.mv("breath", br, m, w).clamp(0.0, 1.0);
        // brows: up when looking up, a little down with each blink, plus the move's; attend: also up when the
        // pointer moves fast or comes near the face, a flash as it comes onto the stage, a lift as it looks back
        let bt = (if a_attend {
            self.attend_brow(t)
        } else if self.look[1] > 0.4 {
            0.5
        } else {
            0.0
        }) - (1.0 - open) * 0.15
            + self.mv("brow", 0.0, m, w);
        self.eased_brow += (bt - self.eased_brow) * (dt * 10.0).min(1.0);
        p.brow_l_y = self.eased_brow;
        p.brow_r_y = self.eased_brow;
        // attend: the smile the look back may bring, at full strength. Left for the 'turn' idle, it is taken back once
        if a_attend {
            p.smile = if t >= self.att.smile && t < self.att.smile + 1.6 {
                1.0
            } else {
                0.0
            };
            self.smiling = p.smile > 0.0;
        } else if self.smiling {
            p.smile = 0.0;
            self.smiling = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_produces_bounded_breathing_blinks_and_sway() {
        let mut lv = LivelyIdle::new(7.0);
        let mut p = Params::default();
        let mut min_blink = 1.0_f64;
        let mut max_breath = 0.0_f64;
        for i in 0..600 {
            lv.apply(&mut p, i as f64 * (1.0 / 60.0), 1.0 / 60.0);
            min_blink = min_blink.min(p.eye_l_open);
            max_breath = max_breath.max(p.breath);
            assert!(p.angle_x.is_finite() && p.eye_ball_x.is_finite());
        }
        assert!(min_blink < 0.5, "expected at least one natural blink over 10s");
        assert!(max_breath > 0.1, "expected breathing motion");
    }
}