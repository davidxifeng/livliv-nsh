//! `actions.ts`: short moves played over whatever drives the character (a nod, a shake, a hop), and
//! the `away` state (eyes closed, head down, a slow breath) the player eases into and out of. Each
//! move is a curve of parameter offsets that fades in and out, so starting one mid-move or pressing
//! it again never jumps.

use crate::params::smooth;

/// `DUR`: how long each move lasts (s).
const DUR: [(&str, f64); 5] = [("nod", 0.95), ("shake", 1.05), ("tilt", 1.8), ("hop", 0.65), ("shy", 2.4)];

fn dur(id: &str) -> f64 {
    DUR.iter().find(|(name, _)| *name == id).map(|(_, d)| *d).unwrap_or(0.0)
}

/// `env`: eases in over 0.18 s and out over the last 0.22 s.
fn env(t: f64, d: f64) -> f64 {
    smooth(0.0, 0.18, t) * (1.0 - smooth(d - 0.22, d, t))
}

/// Adds one move's scaled offsets at `t` seconds into `out`, returning its vertical move (a share of the picture's height, up).
fn add_curve(id: &str, t: f64, grounded: bool, scale: f64, out: &mut Vec<(&'static str, f64)>) -> f64 {
    use std::f64::consts::PI;
    let e = env(t, dur(id));
    let mut add = |k: &'static str, v: f64| match out.iter_mut().find(|(key, _)| *key == k) {
        Some(slot) => slot.1 += v * scale,
        None => out.push((k, v * scale)),
    };
    let mut y = 0.0;
    match id {
        "nod" => {
            let a = if t < 0.45 { 11.0 * (PI * t / 0.45).sin() } else { 6.0 * (PI * (t - 0.45).min(0.45) / 0.45).sin() };
            add("angleY", -a * e);
        }
        "shake" => {
            let x = 13.0 * (2.0 * PI * t / 0.5).sin() * e;
            add("angleX", x);
            add("bodyX", x * 0.15);
        }
        "tilt" => {
            add("angleZ", 11.0 * e);
            add("angleX", 3.0 * e);
            add("angleY", 2.0 * e);
        }
        "hop" => {
            // crouch, then up: a half-body character can't rise past its cut edge, so for it this is a bob
            y = if t < 0.2 {
                -0.025 * (PI * t / 0.2).sin()
            } else if t < 0.6 {
                0.04 * (PI * (t - 0.2) / 0.4).sin()
            } else if grounded {
                -0.012 * (PI * (t - 0.6).min(0.05) / 0.05).sin()
            } else {
                0.0
            };
            if (0.2..0.6).contains(&t) {
                add("angleY", 5.0 * (PI * (t - 0.2) / 0.4).sin() * e);
            }
        }
        "shy" => {
            add("angleY", -12.0 * e);
            add("angleX", 9.0 * e);
            add("angleZ", -4.0 * e);
            add("eyeBallX", 0.7 * e);
            add("eyeBallY", -0.5 * e);
        }
        _ => {}
    }
    y * scale
}

/// `AWAY`: the dozing pose, which the player eases toward by `awayW` after everything else.
fn away_pose(t: f64) -> [(&'static str, f64); 10] {
    [
        ("eyeLOpen", 0.0),
        ("eyeROpen", 0.0),
        ("angleY", -11.0),
        ("angleZ", 5.0),
        ("angleX", 0.0),
        ("mouthOpen", 0.0),
        ("smile", 0.0),
        ("eyeBallX", 0.0),
        ("eyeBallY", 0.0),
        ("breath", 0.5 + 0.5 * (t * 1.15).sin()),
    ]
}

/// One move in flight.
struct Playing {
    id: &'static str,
    t: f64,
    /// seconds since it was replaced by the same move pressed again (it fades out over 0.15 s), else -1
    out: f64,
    strength: f64,
}

/// `ActionPlayer`.
pub struct ActionPlayer {
    playing: Vec<Playing>,
    /// dozing: on.
    pub away: bool,
    /// entered because no face was seen (leaves by itself when one is back)
    pub auto: bool,
    /// how far into the away pose (0..1)
    pub away_w: f64,
    /// the offsets of the frame just updated, reused (`update` clears it).
    off: Vec<(&'static str, f64)>,
    /// the vertical move of the frame just updated.
    pub y: f64,
    /// the character stands on a ground line (a full-body model): the hop lands with a dip
    pub grounded: bool,
}

impl Default for ActionPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl ActionPlayer {
    pub fn new() -> Self {
        ActionPlayer { playing: Vec::new(), away: false, auto: false, away_w: 0.0, off: Vec::new(), y: 0.0, grounded: false }
    }

    /// Plays a move (`play`); `"away"` toggles the dozing state, as the web player does.
    pub fn play(&mut self, id: &str, strength: f64) {
        if id == "away" {
            self.set_away(!self.away, false);
            return;
        }
        let id = match DUR.iter().find(|(name, _)| *name == id) {
            Some((name, _)) => *name,
            None => return,
        };
        // pressed again: the running one fades out
        for p in self.playing.iter_mut().filter(|p| p.id == id && p.out < 0.0) {
            p.out = 0.0;
        }
        let strength = if strength.is_finite() { strength.clamp(0.0, 1.0) } else { 1.0 };
        self.playing.push(Playing { id, t: 0.0, out: -1.0, strength });
    }

    /// Dozes, or wakes (`setAway`).
    pub fn set_away(&mut self, on: bool, auto: bool) {
        self.away = on;
        self.auto = on && auto;
    }

    /// Whether a move or the dozing is showing.
    pub fn busy(&self) -> bool {
        !self.playing.is_empty() || self.away_w > 0.0
    }

    /// The offsets to add this frame; `y` holds the vertical move (`update`).
    pub fn update(&mut self, dt: f64) -> &[(&'static str, f64)] {
        self.off.clear();
        self.y = 0.0;
        for p in self.playing.iter_mut() {
            p.t += dt;
            if p.out >= 0.0 {
                p.out += dt;
            }
            let f = p.strength * if p.out < 0.0 { 1.0 } else { 1.0 - smooth(0.0, 0.15, p.out) };
            self.y += add_curve(p.id, p.t.min(dur(p.id)), self.grounded, f, &mut self.off);
        }
        self.playing.retain(|p| p.t < dur(p.id) && p.out < 0.15);
        self.away_w += ((if self.away { 1.0 } else { 0.0 }) - self.away_w) * (dt * if self.away { 2.2 } else { 4.0 }).min(1.0);
        if self.away_w < 0.002 && !self.away {
            self.away_w = 0.0;
        }
        &self.off
    }

    /// The dozing pose at time `t` (`awayPose`), for the player to ease toward.
    pub fn away_pose(&self, t: f64) -> [(&'static str, f64); 10] {
        away_pose(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_fades_in_and_out_and_never_jumps() {
        let mut actions = ActionPlayer::new();
        actions.play("nod", 1.0);
        let mut peak: f64 = 0.0;
        let first = actions.update(0.0);
        assert!(first.iter().any(|(k, _)| *k == "angleY"), "a move starts at nothing: {first:?}");
        for _ in 0..20 {
            let off = actions.update(1.0 / 60.0);
            peak = peak.max(off.iter().find(|(k, _)| *k == "angleY").map(|(_, v)| v.abs()).unwrap_or(0.0));
        }
        assert!(peak > 5.0 && peak < 12.0, "the nod leans the head: {peak}");
        for _ in 0..60 {
            actions.update(1.0 / 60.0);
        }
        assert!(actions.update(1.0 / 60.0).is_empty(), "the move is over");
        assert!(!actions.busy());
    }

    #[test]
    fn the_away_pose_eases_in_and_out() {
        let mut actions = ActionPlayer::new();
        actions.set_away(true, false);
        for _ in 0..60 {
            actions.update(1.0 / 60.0);
        }
        assert!(actions.away_w > 0.85, "dozing: {}", actions.away_w);
        let pose = actions.away_pose(1.0);
        assert!(pose.iter().any(|(k, v)| *k == "eyeLOpen" && *v == 0.0));
        actions.set_away(false, false);
        for _ in 0..120 {
            actions.update(1.0 / 60.0);
        }
        assert_eq!(actions.away_w, 0.0, "wakes");
    }

    #[test]
    fn pressing_a_move_again_fades_the_running_one_out() {
        let mut actions = ActionPlayer::new();
        actions.play("tilt", 1.0);
        actions.update(0.1);
        actions.play("tilt", 1.0);
        let off = actions.update(0.0);
        assert!(off.iter().any(|(k, _)| *k == "angleZ"), "the new one is showing: {off:?}");
        for _ in 0..30 {
            actions.update(1.0 / 60.0);
        }
        assert!(actions.playing.len() <= 1, "the faded one went: {}", actions.playing.len());
    }
}