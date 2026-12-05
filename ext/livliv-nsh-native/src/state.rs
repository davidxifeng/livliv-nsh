//! What the TS side and the render threads share: a player's state. TS writes
//! it through the `Player` class; every GPU view's renderer reads it on its
//! surface's render thread, so no frame of the character goes through the
//! engine.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use std::time::Instant;

use crate::{
    deform::{self, Frame},
    idle::LivelyIdle,
    load::Model,
    model::Rig,
    params::{clamp_params, Params, Tuning},
    sim::Sim,
    weights::{self, Built},
};

/// The twitches' seed (`partsSeed`): fixed, so a character twitches the same way every run.
const PARTS_SEED: u64 = 7;

/// The interval bins of a view's histogram: 2 ms each from 0, the last 40 ms and more.
pub(crate) const BINS: usize = 21;

/// How many frame intervals a view keeps (at 120 Hz: five seconds).
const KEPT: usize = 600;

/// Minimum elapsed time (s) between animation steps so multiple views sharing one player
/// (e.g. Studio + Desktop Pet) never double-step within the same display vsync.
const MIN_STEP_INTERVAL_S: f64 = 0.004;

/// Drops a `Voice` on a background thread so CoreAudio teardown never blocks the render or JS thread.
fn drop_voice_async(voice: Arc<crate::voice::Voice>) {
    std::thread::spawn(move || drop(voice));
}

/// What one view's renderer has drawn: filled on the render thread, read by
/// `LivLive.stats`.
#[derive(Clone, Default)]
pub struct ViewLog {
    pub frames: u64,
    /// The last `KEPT` intervals between frames (ms), the newest last.
    pub intervals: VecDeque<f32>,
    /// Their sum (ms).
    pub sum_ms: f64,
    /// How many of the kept intervals fell in each bin (`BINS`).
    pub histogram: [u32; BINS],
    /// The renderer's own time per frame (ms): its sum and its longest.
    pub render_sum_ms: f64,
    pub render_max_ms: f32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub format: String,
}

fn bin(ms: f32) -> usize {
    ((ms / 2.0) as usize).min(BINS - 1)
}

impl ViewLog {
    /// Notes a frame `interval` after the last one, whose code took `render_ms`.
    pub fn push(&mut self, interval: Option<f32>, render_ms: f32) {
        if let Some(ms) = interval.filter(|ms| ms.is_finite()) {
            if self.intervals.len() == KEPT
                && let Some(old) = self.intervals.pop_front()
            {
                self.sum_ms -= old as f64;
                self.histogram[bin(old)] -= 1;
            }
            self.intervals.push_back(ms);
            self.sum_ms += ms as f64;
            self.histogram[bin(ms)] += 1;
        }
        self.frames += 1;
        self.render_sum_ms += render_ms as f64;
        self.render_max_ms = render_ms.max(self.render_max_ms);
    }

    /// The kept intervals, smallest first.
    fn sorted(&self) -> Vec<f32> {
        let mut sorted: Vec<f32> = self.intervals.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        sorted
    }

    /// The mean of the kept intervals (ms): 0 before any.
    pub fn mean_ms(&self) -> f64 {
        if self.intervals.is_empty() { 0.0 } else { self.sum_ms / self.intervals.len() as f64 }
    }

    /// The shortest and the longest kept interval (ms): (0, 0) before any.
    pub fn spread(&self) -> (f32, f32) {
        let mut iter = self.intervals.iter().copied();
        let Some(first) = iter.next() else {
            return (0.0, 0.0);
        };
        iter.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)))
    }

    /// The interval 95% of the kept ones are under (ms): 0 before any.
    pub fn p95_ms(&self) -> f64 {
        let sorted = self.sorted();
        match sorted.len() {
            0 => 0.0,
            n => sorted[(n - 1) * 95 / 100] as f64,
        }
    }
}

/// A player's animation: the model's meshes, the simulation and the idle that drives it.
/// Built with the model, stepped once a frame by whichever view draws.
pub struct Anim {
    pub(crate) built: Built,
    pub(crate) sim: Sim,
    idle: LivelyIdle,
    /// User-set base parameters, never overwritten by idle/tracker/voice/actions.
    base_params: Params,
    /// Final composed parameters for the current frame.
    params: Params,
    /// Whether the idle motion runs each frame (default `true`).
    idle_enabled: bool,
    /// Incremented every time deformed vertices are recomputed (for multi-view & paused sync).
    version: u64,
    rig: Rig,
    tuning: Tuning,
    /// The time of the last step, and the animation's own clock.
    last: Option<Instant>,
    time: f64,
    /// The expressions' weights as the page sets them (`Puppet.expr`).
    expr: BTreeMap<String, f64>,
    /// The parsed keyforms file, kept so `setTuning` can re-measure (`retune`).
    keyforms_file: Option<crate::keyforms::KeyformFile>,
    /// The head-turn keyforms, if the model has them.
    keys: crate::keyforms::Keys,
    /// Optional external mouth override `(open, vowel)` when host drives lip-sync directly.
    external_mouth: Option<(f32, f32)>,
    /// The soft parts in motion (`rig.parts`), if the model has any this player plays.
    pub(crate) soft: Option<crate::parts::Soft>,
    /// The short moves and the dozing (`actions.ts`).
    pub(crate) actions: crate::actions::ActionPlayer,
    /// The model's own feel settings, which `resetTuning` puts back.
    own: Tuning,
    /// The expressions' weights as they are shown, easing toward `expr`.
    shown_expr: BTreeMap<String, f64>,
    /// This frame's vertical move (a share of the picture's height, up).
    pub(crate) move_y: f64,
    /// How far the figure crouches (a hop's, frame heights) and dips as it talks.
    pub(crate) crouch: f64,
    pub(crate) dip: f64,
    /// Touch-reaction configuration and runtime state (`ReactionState`).
    reaction: crate::parts::ReactionState,
    /// The smile the page asked for (`Puppet.smile`).
    pub(crate) smile_chosen: f64,
}

impl Anim {
    /// The model's meshes and a simulation at rest (`build()`).
    pub fn new(model: &Model) -> Self {
        let built = weights::build(model);
        let mut sim = Sim::new(built.frame_kind.len().max(3));
        sim.fb = crate::fullbody::full_body(&built.def.anchors, built.def.canvas);
        sim.runs = built.chain_runs.clone();
        // The face's middle across (between the eyes), which a cheek is pushed toward.
        let mid_x = (built.def.anchors.face[0] + built.def.anchors.face[2]) / 2.0;
        let soft = if built.soft_parts.is_empty() { None } else { Some(crate::parts::Soft::new(built.soft_parts.clone(), mid_x, PARTS_SEED)) };
        let mut anim = Self {
            built,
            sim,
            idle: LivelyIdle::new(7.0),
            base_params: Params::default(),
            params: Params::default(),
            idle_enabled: true,
            version: 0,
            rig: model.def.rig(),
            tuning: model.def.tuning(),
            last: None,
            time: 0.0,
            expr: BTreeMap::new(),
            keyforms_file: None,
            keys: crate::keyforms::Keys::default(),
            external_mouth: None,
            soft,
            actions: crate::actions::ActionPlayer::new(),
            own: model.def.tuning(),
            shown_expr: BTreeMap::new(),
            move_y: 0.0,
            crouch: 0.0,
            dip: 0.0,
            reaction: crate::parts::ReactionState::new(),
            smile_chosen: 0.0,
        };
        anim.idle.blink_rate = anim.tuning.blink;
        // The head-turn keyforms, if the model loaded a valid keyforms file.
        if let Some(file) = model.keyforms.as_ref() {
            anim.keys = crate::keyforms::prepare(&mut anim.built, file, &anim.rig, &anim.tuning);
            anim.keyforms_file = Some(file.clone());
        }
        anim
    }

    /// Monotonic vertex-deformation version for GPU upload tracking.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Enables or disables the automatic idle motion.
    pub fn set_idle(&mut self, on: bool) {
        self.idle_enabled = on;
    }

    /// Whether the automatic idle motion is enabled.
    pub fn idle_enabled(&self) -> bool {
        self.idle_enabled
    }

    /// Sets an external mouth override `(open, vowel)` for host-driven lip-sync.
    pub fn set_external_mouth(&mut self, open: f32, vowel: f32) {
        self.external_mouth = Some((open.clamp(0.0, 1.0), vowel.clamp(-1.0, 1.0)));
    }

    /// Clears the external mouth override.
    pub fn clear_external_mouth(&mut self) {
        self.external_mouth = None;
    }

    /// Sets target expression weights that ease smoothly in and out across frames.
    pub fn set_expr_target(&mut self, expr: BTreeMap<String, f64>) {
        self.expr = expr;
    }

    /// One frame at `now`: the idle's params, optional camera tracker, voice mouth, physics, and mesh.
    /// Skips stepping if fewer than `MIN_STEP_INTERVAL_S` (~4 ms) elapsed since the last step.
    pub fn step(
        &mut self,
        now: Instant,
        mouth: crate::voice::Mouth,
        tracker: Option<(&crate::track::Tracker, bool)>,
    ) -> f64 {
        let Some(last) = self.last else {
            self.last = Some(now);
            return 0.0;
        };
        let elapsed = now.saturating_duration_since(last).as_secs_f64();
        if elapsed < MIN_STEP_INTERVAL_S {
            return 0.0;
        }
        self.last = Some(now);
        let dt = elapsed.min(0.1);
        self.advance_full(dt, mouth, tracker);
        dt
    }

    /// Sets the user base params (and updates current params for immediate reads / static poses).
    pub fn set_params(&mut self, params: Params) {
        self.base_params = params;
        self.params = params;
    }

    /// Re-evaluates deformation immediately at the current params/expressions (for paused edits).
    pub fn pose_now(&mut self) {
        self.params = self.base_params;
        if let Some((open, vowel)) = self.external_mouth {
            self.params.mouth_open = (open as f64 * self.tuning.mouth).clamp(0.0, 1.0);
            self.params.vowel = vowel as f64;
        }
        self.params.smile = self.params.smile.max(self.smile_chosen);
        clamp_params(&mut self.params);
        let (a, rig, tuning) = (&self.built.def.anchors, &self.rig, &self.tuning);
        self.sim.step(0.0, &self.params, a, &self.built, rig, tuning, &self.shown_expr);
        self.deform_now();
    }

    /// The params as they are now (`player.params`).
    pub fn params(&self) -> Params {
        self.params
    }

    /// User-owned base params without transient idle/tracker/voice/action overlays.
    pub fn base_params(&self) -> Params {
        self.base_params
    }

    /// The feel settings as they play now (`player.tuning`).
    pub fn tuning(&self) -> Tuning {
        self.tuning
    }

    /// Changes some feel settings while it plays (`setTuning`): each a factor from 0 up, at most 10; `None` leaves one
    /// as it is (`resetTuning` puts one back). A name that is no setting, or a value that is no number from 0 up, is an
    /// error and changes nothing.
    pub fn set_tuning(&mut self, changes: &[(String, Option<f64>)]) -> Result<(), String> {
        for (key, value) in changes {
            if !Tuning::KEYS.contains(&key.as_str()) {
                return Err(format!("setTuning: \"{key}\" is not a feel setting ({})", Tuning::KEYS.join(", ")));
            }
            if let Some(v) = value
                && !(v.is_finite() && *v >= 0.0)
            {
                return Err(format!("setTuning: {key} must be a number from 0 up, not {v}"));
            }
        }
        let blink_was = self.tuning.get("blink");
        for (key, value) in changes {
            match value {
                Some(v) => self.tuning.set(key, *v),
                None => self.reset_tuning(key),
            }
        }
        self.idle.blink_rate = self.tuning.blink;
        // The next blink comes as soon as the new rate has it: faster rate -> shorter wait.
        if changes.iter().any(|(key, value)| key == "blink" && value.is_some())
            && self.idle.blink_t < 0.0
            && self.idle.next_blink > self.time
        {
            let rate = |b: f64| b.max(0.2);
            let was = rate(blink_was.unwrap_or(1.0));
            self.idle.next_blink = self.time + (self.idle.next_blink - self.time) * was / rate(self.tuning.blink);
        }
        if changes
            .iter()
            .any(|(key, _)| matches!(key.as_str(), "turn" | "nod" | "fringe" | "hairRest"))
        {
            self.retune_keyforms();
        }
        Ok(())
    }

    /// Re-measures keyforms after a `turn`, `nod`, `fringe`, or `hairRest` tuning change.
    fn retune_keyforms(&mut self) {
        if let Some(file) = self.keyforms_file.as_ref() {
            self.keys = crate::keyforms::prepare(&mut self.built, file, &self.rig, &self.tuning);
        }
    }

    /// Puts one feel setting back to the model's own, or to the default (`setTuning({ [key]: null })`).
    pub fn reset_tuning(&mut self, key: &str) {
        if !Tuning::KEYS.contains(&key) {
            return;
        }
        match self.own.get(key) {
            Some(v) => self.tuning.set(key, v),
            None if Tuning::is_default_key(key) => self.tuning.set(key, 1.0),
            None => self.tuning.unset(key),
        }
        self.idle.blink_rate = self.tuning.blink;
        if matches!(key, "turn" | "nod" | "fringe" | "hairRest") {
            self.retune_keyforms();
        }
    }

    /// Blinks now (`blink`).
    pub fn blink(&mut self) {
        self.idle.next_blink = self.idle.next_blink.min(self.time);
    }

    /// Looks toward `x`/`y`, each -1..1 from the canvas centre (y up), and keeps looking there; `None` lets go
    /// (`lookAt`). Needs the idle motion on.
    pub fn look_at(&mut self, x: Option<f64>, y: f64) {
        let Some(x) = x else {
            self.idle.pointer.on = false;
            self.idle.pointer.keep = Some(false);
            self.idle.look = [0.0, 0.0];
            return;
        };
        let (x, y) = (x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0));
        self.idle.pointer.x = (x + 1.0) / 2.0;
        self.idle.pointer.y = (1.0 - y) / 2.0;
        self.idle.pointer.on = true;
        self.idle.pointer.keep = Some(true);
        self.idle.look = [x, y];
    }

    /// Plays a short move over whatever drives the character (`act`): nod, shake, tilt, hop or shy.
    pub fn act(&mut self, id: &str, strength: f64) {
        self.actions.play(id, strength);
    }

    /// Dozes (eyes closed, head down, a slow breath), or wakes (`setAway`).
    pub fn set_away(&mut self, on: bool) {
        self.actions.set_away(on, false);
    }

    /// The smile the page asked for (`setExpression('smile')`).
    pub(crate) fn set_smile_chosen(&mut self, smile: f64) {
        self.smile_chosen = smile;
    }

    /// Handles a pointer-down at model coordinates `(x, y)` on a soft part and updates touch reactions.
    pub fn touch_down(&mut self, x: f64, y: f64) -> bool {
        let time = self.time;
        let prev_touch = self.soft.as_ref().map(|s| s.touch).unwrap_or_default();
        let hit = self.soft.as_mut().is_some_and(|soft| soft.down((x, y), time));
        if hit {
            self.reaction.on_touch_down(&prev_touch, time);
        }
        hit
    }

    /// The touch reaction as it plays (`touchReaction`).
    pub fn touch_reaction(&self) -> &crate::parts::TouchReaction {
        self.reaction.config()
    }

    /// The reaction's face on top and its weight as shown now (`touchReactionShown`).
    pub fn touch_reaction_shown(&self) -> Option<(String, f64)> {
        self.reaction.shown()
    }

    /// Looks up the model's expression IDs for the current touch reaction (`touchIds`).
    pub(crate) fn look_up_reaction(&mut self) {
        self.reaction.look_up(&self.built.def.expressions);
    }

    /// One frame of the touch reaction (`stepReaction`).
    fn step_reaction(&mut self, dt: f64, cheek_gain: f64) {
        let (has_cheeks, held, touch) = self
            .soft
            .as_ref()
            .map(|s| (s.has_cheeks, s.holding(), s.touch))
            .unwrap_or((false, false, crate::parts::Touch::default()));
        self.reaction.step(
            has_cheeks,
            held,
            &touch,
            self.time,
            self.smile_chosen,
            &self.expr,
            self.actions.away_w,
            cheek_gain,
            dt,
        );
    }

    /// The clock starts again with the next frame (`play`): the pause is not counted as a frame.
    pub fn resume_clock(&mut self) {
        self.last = None;
    }

    /// The mesh at the current params and springs, without a step (`update(0)`: the physics
    /// runs with `dt` 0, which only settles the springs' last place).
    #[cfg(test)]
    pub fn pose(&mut self) {
        let (a, rig, tuning) = (&self.built.def.anchors, &self.rig, &self.tuning);
        self.sim.step(0.0, &self.params, a, &self.built, rig, tuning, &self.shown_expr);
        self.deform_now();
    }

    /// One frame of the player's own `update(dt)`: the params as they are, the physics, the mesh.
    /// The idle is the caller's (`Puppet.update` never touches `params`).
    pub fn update(&mut self, dt: f64) {
        clamp_params(&mut self.params);
        let (a, rig, tuning) = (&self.built.def.anchors, &self.rig, &self.tuning);
        self.sim.step(dt, &self.params, a, &self.built, rig, tuning, &self.shown_expr);
        self.deform_now();
    }

    /// The animation's own clock (s).
    pub fn time(&self) -> f64 {
        self.time
    }

    /// One step of `dt`: the idle's params, then the frame (`advance()` = the app's loop).
    #[cfg(test)]
    pub fn advance(&mut self, dt: f64) {
        self.advance_full(dt, crate::voice::Mouth::default(), None);
    }

    /// Full frame composition: user base params -> idle -> tracker -> voice/mouth -> actions -> away -> expressions -> deform -> soft parts.
    pub fn advance_full(
        &mut self,
        dt: f64,
        mouth: crate::voice::Mouth,
        tracker: Option<(&crate::track::Tracker, bool)>,
    ) {
        self.time += dt;
        // Start from user-owned base params so idle/tracker/actions never overwrite them permanently.
        self.params = self.base_params;

        let active_mouth = if mouth.playing {
            mouth
        } else if let Some((open, vowel)) = self.external_mouth {
            crate::voice::Mouth { open, vowel, playing: open > 0.01 }
        } else {
            crate::voice::Mouth::default()
        };

        let tracked = tracker.is_some_and(|(_, seen)| seen);
        self.idle.blink_rate = self.tuning.blink;
        self.idle.tracked = tracked;
        self.idle.hold = self.soft.as_ref().is_some_and(|s| s.holding());
        // A move in flight (or the voice) holds the idle's blink back (`actions.ts`'s `busy`).
        self.idle.busy = self.actions.busy() || active_mouth.playing;
        if self.idle_enabled {
            self.idle.apply(&mut self.params, self.time, dt);
        }
        // Apply camera face tracking BEFORE simulation and deformation.
        if let Some((trk, true)) = tracker {
            trk.apply(&mut self.params, dt);
        }
        if active_mouth.playing {
            self.params.mouth_open = (active_mouth.open as f64 * self.tuning.mouth).clamp(0.0, 1.0);
            self.params.vowel = active_mouth.vowel.clamp(-1.0, 1.0) as f64;
        }
        // The short moves over the idle, then chosen smile, then dozing after everything else (`actions.ts`).
        for &(key, v) in self.actions.update(dt) {
            let now = self.params.get(key);
            self.params.set(key, now + v);
        }
        if self.smile_chosen > 0.0 {
            self.params.smile = self.params.smile.max(self.smile_chosen);
        }
        let away = self.actions.away_w;
        if away > 0.0 {
            for (key, v) in self.actions.away_pose(self.time) {
                let now = self.params.get(key);
                self.params.set(key, now + (v - now) * away);
            }
        }
        clamp_params(&mut self.params);
        self.move_y = self.actions.y;
        // A hop's crouch (an action's move down); the talking dip comes with the voice.
        self.crouch = self.actions.y.min(0.0);
        self.dip = 0.0;
        // Expressions ease smoothly both IN and OUT; dozing hides them.
        let rate = (dt * 8.0).min(1.0);
        for key in self.expr.keys() {
            if !self.shown_expr.contains_key(key) {
                self.shown_expr.insert(key.clone(), 0.0);
            }
        }
        for (key, shown) in &mut self.shown_expr {
            let goal = self.expr.get(key).copied().unwrap_or(0.0) * (1.0 - away);
            *shown += (goal - *shown) * rate;
        }
        self.shown_expr.retain(|key, shown| self.expr.contains_key(key) || *shown >= 1e-4);
        // The touch reaction's face, over the page's own (`Puppet.expr`), zero heap JSON allocations.
        let gains = crate::parts::parts_gains_of(
            self.tuning.parts,
            self.tuning.parts_ear,
            self.tuning.parts_cheek,
            self.tuning.parts_mass,
        );
        self.step_reaction(dt, gains.1);
        self.reaction.apply_to_shown(&mut self.shown_expr);
        self.update(dt);
        // The soft parts, stepped with the physics (`stepShift`): a cheek's spring follows the body's motion, an
        // ear lags the head, a mass is thrown by the body.
        if let Some(mut soft) = self.soft.take() {
            if crate::parts::parts_on(gains) {
                // The ears' twitches, once a frame before the sub-steps.
                soft.frame(self.time, gains.0);
                let breath = self.params.breath * self.tuning.breath * self.rig.breath * self.rig.body.breath;
                let mouth = self.params.mouth_open;
                let (a, rig, tuning, params, sim) =
                    (&self.built.def.anchors, &self.rig, &self.tuning, &self.params, &self.sim);
                let roll = self.params.angle_z * std::f64::consts::PI / 180.0 * rig.roll * tuning.turn;
                soft.step(dt, self.time, gains, mouth, breath, roll, |part| deform::part_root(part, a, rig, tuning, params, sim));
                soft.settle();
            }
            self.soft = Some(soft);
        }
    }

    /// Where every vertex is this frame (`deform()`), from the params and the springs as they are.
    fn deform_now(&mut self) {
        let (a, rig, tuning) = (&self.built.def.anchors, &self.rig, &self.tuning);
        let jaw_drop = self.sim.jaw_drop(&self.params, &self.built);
        // The brows: as far as they may go before the mesh folds (`browLimits`).
        let [up, down] = deform::brow_limits(a, a.head.ry * rig.brow);
        let lift = |v: f64| if v > 0.0 { v.min(1.0) * up } else { v.max(-1.0) * down };
        let brow_lift = [lift(self.params.brow_l_y), lift(self.params.brow_r_y)];
        // Where the torso puts the neck, and how far the chin goes past it (`deform()`).
        self.sim.crouch = self.crouch;
        self.sim.dip = self.dip;
        let mut neck_body = [0.0; 2];
        deform::body_offset(a, rig, tuning, &self.params, &self.sim.body, &self.sim.bust, self.sim.fb().as_ref(), false, a.head.cx, a.neck_y, true, &mut neck_body);
        let mut chin_dx = 0.0;
        if rig.neck.is_some() {
            let cy = a.jaw.map(|j| j.chin).unwrap_or(a.neck_y);
            let mut hp = [0.0; 2];
            let mut bp = [0.0; 2];
            deform::head_xform(a, rig, tuning, &self.params, a.head.cx, cy, 0.0, &mut hp);
            deform::body_offset(a, rig, tuning, &self.params, &self.sim.body, &self.sim.bust, self.sim.fb().as_ref(), false, a.head.cx, cy, true, &mut bp);
            chin_dx = hp[0] + neck_body[0] - (a.head.cx + bp[0]);
        }
        let fb = self.sim.fb();
        let frame = Frame {
            params: &self.params,
            tuning,
            rig,
            body: &self.sim.body,
            bust: &self.sim.bust,
            chains: &self.sim.chains,
            fb: fb.as_ref(),
            runs: &self.sim.runs,
            sway_x: self.sim.sway.x,
            chin_dx,
            neck_body,
            roll: self.params.angle_z * std::f64::consts::PI / 180.0 * rig.roll * tuning.turn,
            jaw_drop,
            brow_lift,
            hold_k: deform::hair_rest_of(tuning),
            fringe_b: deform::fringe_scale(self.built.bangs_depth, tuning.fringe),
            expr: &self.shown_expr,
            smile_shown: self.sim.smile_shown,
            mouth_frame: self.sim.mouth_frame,
            talk_left: self.sim.talk_left,
            keys: &self.keys.keys,
            kf_pair: self.keys.pair.as_deref(),
            kf_off: false,
            soft: self.soft.as_ref(),
        };
        deform::deform(&mut self.built, &frame);
        self.version = self.version.wrapping_add(1);
    }
}

/// Fit box for `model`, applying portrait head crop when `head` is true.
pub fn model_fit_box(model: &Model, head: bool) -> [f64; 4] {
    if head {
        let h = model.def.anchors.head;
        let r = h.rx.max(h.ry) * 1.65;
        [h.cx - r, h.cy - r * 1.05, h.cx + r, h.cy + r * 0.95]
    } else {
        model.fit_box()
    }
}

/// Camera framing transform (`view`): pan (`x`/`y` shares of view, y up), zoom around center, and head focus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewTransform {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub head: bool,
}

impl Default for ViewTransform {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, zoom: 1.0, head: false }
    }
}

/// A loaded model paired atomically with its built animation and generation counter.
struct Loaded {
    generation: u64,
    model: Arc<Model>,
    anim: Anim,
}

/// A model and its pre-built animation, prepared on a background thread before swapping into `PlayerState`.
pub struct Prepared {
    model: Arc<Model>,
    anim: Anim,
}

impl Prepared {
    /// Builds meshes, weights, and touch-reaction lookups off the main/render threads.
    pub fn new(model: Arc<Model>) -> Self {
        let mut anim = Anim::new(&model);
        anim.look_up_reaction();
        Self { model, anim }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }
}

/// A player's state: the model TS loads, and what each view showing it has drawn.
pub struct PlayerState {
    /// The loaded model and its matching animation, updated atomically together.
    loaded: Mutex<Option<Loaded>>,
    generation: AtomicU64,
    /// The logs of the views drawing this player, by renderer.
    views: Mutex<Vec<(u64, ViewLog)>>,
    /// The voice being played, if any (`speech.ts`).
    voice: Mutex<Option<Arc<crate::voice::Voice>>>,
    /// The camera, while it is on (`tracking.ts`).
    camera: Mutex<Option<Arc<crate::camera::Camera>>>,
    /// The face the camera sees, as params (`tracking.ts`).
    tracker: Mutex<crate::track::Tracker>,
    /// Current view transform (pan, zoom, head focus).
    view: Mutex<ViewTransform>,
    /// Last `step(now)` timestamp for same-vsync multi-view deduplication.
    last_step: Mutex<Option<Instant>>,
    /// Whether the animation runs (`play`/`pause`); a paused player draws no frames.
    playing: AtomicBool,
}

impl PlayerState {
    pub fn new() -> Self {
        Self {
            loaded: Mutex::new(None),
            generation: AtomicU64::new(0),
            views: Mutex::new(Vec::new()),
            voice: Mutex::new(None),
            camera: Mutex::new(None),
            tracker: Mutex::new(crate::track::Tracker::new()),
            view: Mutex::new(ViewTransform::default()),
            last_step: Mutex::new(None),
            playing: AtomicBool::new(true),
        }
    }

    /// Sets the view framing (`x`, `y` shares of view with y up, `zoom` > 0, `head` framing toggle).
    pub fn set_view(&self, x: f64, y: f64, zoom: f64, head: bool) {
        let mut v = self.view.lock().unwrap_or_else(|e| e.into_inner());
        v.x = if x.is_finite() { x.clamp(-2.0, 2.0) } else { 0.0 };
        v.y = if y.is_finite() { y.clamp(-2.0, 2.0) } else { 0.0 };
        v.zoom = if zoom.is_finite() { zoom.clamp(0.25, 4.0) } else { 1.0 };
        v.head = head;
    }

    /// Current view transform.
    pub fn view_transform(&self) -> ViewTransform {
        *self.view.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a pointer currently holds a soft part (`touching`).
    pub fn touching(&self) -> bool {
        self.with_anim(|anim| anim.soft.as_ref().is_some_and(|s| s.holding()))
            .unwrap_or(false)
    }

    /// Runs the animation (`play`).
    pub fn play(&self) {
        self.playing.store(true, Ordering::Relaxed);
        *self.last_step.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.with_anim_mut(|anim| anim.resume_clock());
    }

    /// Stops it, where it is (`pause`): the views keep what they last drew.
    pub fn pause(&self) {
        self.playing.store(false, Ordering::Relaxed);
    }

    /// Whether it is running (`playing`).
    pub fn playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    /// The model loaded since the view last uploaded (`seen`: the generation it has): its generation and the model.
    pub fn model_after(&self, seen: u64) -> Option<(u64, Arc<Model>)> {
        self.loaded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|loaded| loaded.generation != seen)
            .map(|loaded| (loaded.generation, loaded.model.clone()))
    }

    /// The loaded model's name: `None` before one is loaded.
    pub fn model_name(&self) -> Option<String> {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|l| l.model.def.name.clone())
    }

    /// Installs a `Prepared` model + animation atomically so render threads never see a mismatched pair.
    pub fn set_prepared(&self, prepared: Prepared) {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        *self.last_step.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) = Some(Loaded {
            generation,
            model: prepared.model,
            anim: prepared.anim,
        });
    }

    /// Loads `model`: every view uploads it on its next frame, and the animation starts at rest.
    #[cfg(test)]
    pub fn set_model(&self, model: Arc<Model>) {
        self.set_prepared(Prepared::new(model));
    }

    /// Runs `f` while holding the loaded `(generation, model, anim)` lock so GPU upload and draw
    /// always observe a consistent model/mesh generation.
    pub fn with_loaded<R>(&self, f: impl FnOnce(u64, &Model, &Anim) -> R) -> Option<R> {
        let guard = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|l| f(l.generation, &l.model, &l.anim))
    }

    /// Polls the current voice mouth and detaches any finished `Voice` off-thread outside the lock.
    fn poll_voice(&self) -> crate::voice::Mouth {
        let (mouth, finished) = {
            let mut voice_guard = self.voice.lock().unwrap_or_else(|e| e.into_inner());
            let m = voice_guard.as_ref().map(|v| v.mouth()).unwrap_or_default();
            let finished = if !m.playing { voice_guard.take() } else { None };
            (m, finished)
        };
        if let Some(voice) = finished {
            drop_voice_async(voice);
        }
        mouth
    }

    /// One frame of the animation at `now`: advances physics, tracker, voice, and mesh deformation.
    /// Deduplicates calls arriving within `MIN_STEP_INTERVAL_S` (~4 ms) so multi-view setups step once per vsync.
    pub fn step(&self, now: Instant) -> bool {
        // Always reap finished voices even while paused so CoreAudio streams close promptly.
        let mouth = self.poll_voice();
        if !self.playing.load(Ordering::Relaxed) {
            return false;
        }
        {
            let mut last = self.last_step.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = *last
                && now.saturating_duration_since(prev).as_secs_f64() < MIN_STEP_INTERVAL_S
            {
                return false;
            }
            *last = Some(now);
        }
        let camera = self.camera.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut tracker_guard = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
        let tracker_arg = if let Some(camera) = camera.as_ref() {
            if let Some(frame) = camera.frame() {
                tracker_guard.read(&frame, frame.t);
            }
            let sees = tracker_guard.sees(crate::camera::now_ms());
            Some((&*tracker_guard, sees))
        } else {
            None
        };
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        match loaded.as_mut() {
            Some(l) => l.anim.step(now, mouth, tracker_arg) > 0.0,
            None => false,
        }
    }

    /// Current fit box of the loaded model (respects both `setFit` and `view.head` portrait focus).
    pub fn fit_box(&self) -> Option<[f64; 4]> {
        let head = self.view_transform().head;
        self.loaded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|l| model_fit_box(&l.model, head))
    }

    /// The voice being played, if any (`speech.ts`). Previous voice is dropped off-thread.
    pub fn set_voice(&self, voice: Option<Arc<crate::voice::Voice>>) {
        let old = std::mem::replace(&mut *self.voice.lock().unwrap_or_else(|e| e.into_inner()), voice);
        if let Some(old) = old {
            drop_voice_async(old);
        }
    }

    /// The camera, while it is on (`tracking.ts`).
    pub fn set_camera(&self, camera: Option<Arc<crate::camera::Camera>>) {
        *self.camera.lock().unwrap_or_else(|e| e.into_inner()) = camera;
        *self.tracker.lock().unwrap_or_else(|e| e.into_inner()) = crate::track::Tracker::new();
    }

    /// The tracking's smoothing (`setSmoothing`), its mirror (`setMirror`), its blink mode.
    pub fn with_tracker<R>(&self, f: impl FnOnce(&mut crate::track::Tracker) -> R) -> R {
        let mut tracker = self.tracker.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut tracker)
    }

    /// Whether the camera is on.
    pub fn camera_on(&self) -> bool {
        self.camera.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Whether a clip is being heard.
    pub fn speaking(&self) -> bool {
        self.voice.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|v| v.mouth().playing)
    }

    /// The model's animation, changed (`touchDown` and the rest).
    pub fn with_anim_mut<R>(&self, f: impl FnOnce(&mut Anim) -> R) -> Option<R> {
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        loaded.as_mut().map(|l| f(&mut l.anim))
    }

    /// The model's animation, for a view that builds or uploads its meshes.
    pub fn with_anim<R>(&self, f: impl FnOnce(&Anim) -> R) -> Option<R> {
        let loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        loaded.as_ref().map(|l| f(&l.anim))
    }

    /// Whether the player is animated (a model is loaded, it is playing and the idle drives it).
    pub fn animating(&self) -> bool {
        self.playing.load(Ordering::Relaxed) && self.loaded.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Maps a point `(x, y)` in CSS points within a view of size `(width, height)` CSS points
    /// into the model's own pixels. Accurate across multiple views of different sizes sharing one player.
    pub fn canvas_to_model_in(&self, x: f64, y: f64, width: f64, height: f64) -> Option<(f64, f64)> {
        if width < 1.0 || height < 1.0 {
            return None;
        }
        let [x0, y0, x1, y1] = self.fit_box()?;
        let vt = self.view_transform();
        let move_y = self.with_anim(|anim| anim.move_y).unwrap_or(0.0);
        // Exact inverse of `gpu.rs` vertex transform including zoom & pan:
        // s = min(w/(x1-x0), h/(y1-y0)) * zoom
        // ox = -(x0+x1)*s/w + 2*vt.x
        // oy = -(y0+y1)*s/h + 2*(move_y - vt.y)
        let s = (width / (x1 - x0)).min(height / (y1 - y0)) * vt.zoom;
        let p_x = 2.0 * x / width - 1.0;
        let p_y = 2.0 * y / height - 1.0;
        let mx = (p_x - 2.0 * vt.x) * width / (2.0 * s) + (x0 + x1) / 2.0;
        let my = (p_y - 2.0 * (move_y - vt.y)) * height / (2.0 * s) + (y0 + y1) / 2.0;
        Some((mx, my))
    }

    /// Projects interactive soft parts (`Cheek` regions) into CSS rectangles within a view of
    /// `(width, height)` CSS points, so click-through (`box-none`) Desktop Pet windows can place
    /// exact hit-testable overlays only over pinchable cheeks.
    pub fn part_rects_in(&self, width: f64, height: f64) -> Vec<(String, String, f64, f64, f64, f64)> {
        if width < 1.0 || height < 1.0 {
            return Vec::new();
        }
        let Some([x0, y0, x1, y1]) = self.fit_box() else {
            return Vec::new();
        };
        let vt = self.view_transform();
        let s = (width / (x1 - x0)).min(height / (y1 - y0)) * vt.zoom;
        let cx_model = (x0 + x1) / 2.0;
        let cy_model = (y0 + y1) / 2.0;
        self.with_anim(|anim| {
            let move_y = anim.move_y;
            let to_css = |mx: f64, my: f64| -> (f64, f64) {
                let p_x = (mx - cx_model) * (2.0 * s / width) + 2.0 * vt.x;
                let p_y = (my - cy_model) * (2.0 * s / height) + 2.0 * (move_y - vt.y);
                ((p_x + 1.0) * width / 2.0, (p_y + 1.0) * height / 2.0)
            };
            anim.built
                .soft_parts
                .iter()
                .filter_map(|p| match p {
                    crate::parts::Part::Cheek(c) => {
                        let (lx, ty) = to_css(c.center.0 - c.radius.0, c.center.1 - c.radius.1);
                        let (rx, by) = to_css(c.center.0 + c.radius.0, c.center.1 + c.radius.1);
                        let pad = 6.0;
                        let x = (lx - pad).max(0.0);
                        let y = (ty - pad).max(0.0);
                        let w = ((rx + pad).min(width) - x).max(0.0);
                        let h = ((by + pad).min(height) - y).max(0.0);
                        (w > 1.0 && h > 1.0)
                            .then(|| (c.id.clone(), "cheek".to_string(), x, y, w, h))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// A point on the canvas (CSS px from its top left) in the model's own px, as the first view drew it
    /// (`canvasToModel`); `None` before a view has drawn.
    pub fn canvas_to_model(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let (width, height, scale) = {
            let views = self.views.lock().unwrap_or_else(|e| e.into_inner());
            views
                .iter()
                .min_by_key(|(id, _)| *id)
                .map(|(_, log)| (log.width, log.height, f64::from(log.scale)))?
        };
        if scale <= 0.0 {
            return None;
        }
        self.canvas_to_model_in(x, y, f64::from(width) / scale, f64::from(height) / scale)
    }

    /// The views' logs, with the index of the view `id`'s (a new view's is added).
    pub fn view(&self, id: u64) -> (usize, MutexGuard<'_, Vec<(u64, ViewLog)>>) {
        let mut views = self.views.lock().unwrap_or_else(|e| e.into_inner());
        let index = match views.iter().position(|(view, _)| *view == id) {
            Some(index) => index,
            None => {
                views.push((id, ViewLog::default()));
                views.len() - 1
            }
        };
        (index, views)
    }

    /// Forgets the view `id` (its renderer is gone).
    pub fn forget_view(&self, id: u64) {
        self.views.lock().unwrap_or_else(|e| e.into_inner()).retain(|(view, _)| *view != id);
    }

    /// The log of the first view bound to this player (the lowest id), and how many views draw it.
    pub fn first_view(&self) -> (ViewLog, usize) {
        let views = self.views.lock().unwrap_or_else(|e| e.into_inner());
        let log = views.iter().min_by_key(|(id, _)| *id).map(|(_, log)| log.clone());
        (log.unwrap_or_default(), views.len())
    }
}

static PLAYERS: LazyLock<Mutex<Vec<Option<Arc<PlayerState>>>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

/// Registers `state` and gives its handle (never 0).
pub fn register(state: Arc<PlayerState>) -> u32 {
    let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
    match players.iter().position(|s| s.is_none()) {
        Some(i) => {
            players[i] = Some(state);
            i as u32 + 1
        }
        None => {
            players.push(Some(state));
            players.len() as u32
        }
    }
}

/// Forgets the player of `handle`.
pub fn unregister(handle: u32) {
    let mut players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = handle.checked_sub(1).and_then(|i| players.get_mut(i as usize)) {
        *slot = None;
    }
}

/// The state of the player of `handle`.
pub fn get(handle: u32) -> Option<Arc<PlayerState>> {
    let players = PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
    players.get(handle.checked_sub(1)? as usize).and_then(|s| s.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str) -> Arc<Model> {
        crate::load::tests::test_model(name, 16.0, Vec::new())
    }

    #[test]
    fn the_log_keeps_the_last_six_hundred_intervals_and_their_histogram() {
        let mut log = ViewLog::default();
        assert_eq!((log.mean_ms(), log.spread(), log.p95_ms()), (0.0, (0.0, 0.0), 0.0));
        log.push(None, 1.0);
        log.push(Some(f32::NAN), 1.0);
        for i in 0..=KEPT {
            let ms = i as f32 * 0.5; // 0 ..= 300 ms: every bin, the last one 521 times
            log.push(Some(ms), 1.0);
        }
        // The interval of 0 ms went: the kept ones are 0.5 ..= 300 ms.
        assert_eq!(log.frames, (KEPT + 3) as u64);
        assert_eq!(log.intervals.len(), KEPT);
        assert_eq!(log.mean_ms(), 150.25);
        assert_eq!(log.spread(), (0.5, 300.0));
        assert_eq!(log.p95_ms(), 285.0);
        assert_eq!(log.histogram[0], 3);
        assert_eq!(log.histogram[BINS - 1], 521);
        assert_eq!(log.histogram.iter().sum::<u32>(), KEPT as u32);
        assert_eq!(log.render_max_ms, 1.0);
    }

    #[test]
    fn every_view_gets_each_model_once_and_its_log_is_its_own() {
        let state = PlayerState::new();
        assert_eq!(state.model_name(), None);
        assert!(state.model_after(0).is_none());
        state.set_model(model("A"));
        let (first, one) = state.model_after(0).expect("a model");
        assert_eq!(one.def.name, "A");
        assert_eq!(state.model_name().as_deref(), Some("A"));
        // Uploaded once: not offered again to that view, offered to a new one.
        assert!(state.model_after(first).is_none());
        assert_eq!(state.model_after(0).map(|(generation, _)| generation), Some(first));
        state.set_model(model("B"));
        assert_ne!(state.model_after(first).map(|(generation, _)| generation), Some(first));

        let (index, mut views) = state.view(7);
        assert_eq!(index, 0);
        views[0].1.push(Some(16.0), 0.5);
        drop(views);
        let (index, mut views) = state.view(9);
        assert_eq!(index, 1);
        assert_eq!(views[0].1.frames, 1);
        views[1].1.push(Some(33.0), 0.25);
        drop(views);
        let (index, views) = state.view(7);
        assert_eq!(index, 0);
        assert_eq!((views[0].1.frames, views[1].1.frames), (1, 1));
        drop(views);
        state.forget_view(7);
        // What is left is 9's log, with its frame.
        let (log, views) = state.first_view();
        assert_eq!((views, log.frames), (1, 1));
    }

    #[test]
    fn canvas_to_model_maps_top_left_to_top_left() {
        let state = PlayerState::new();
        state.set_model(model("C"));
        {
            let (idx, mut views) = state.view(1);
            views[idx].1.width = 320;
            views[idx].1.height = 320;
            views[idx].1.scale = 2.0; // 160x160 CSS px -> 16x16 model px
        }
        let top_left = state.canvas_to_model(0.0, 0.0).expect("mapped");
        let center = state.canvas_to_model(80.0, 80.0).expect("mapped");
        let bottom_right = state.canvas_to_model(160.0, 160.0).expect("mapped");
        assert!((top_left.0 - 0.0).abs() < 1e-6 && (top_left.1 - 0.0).abs() < 1e-6, "top-left: {top_left:?}");
        assert!((center.0 - 8.0).abs() < 1e-6 && (center.1 - 8.0).abs() < 1e-6, "center: {center:?}");
        assert!((bottom_right.0 - 16.0).abs() < 1e-6 && (bottom_right.1 - 16.0).abs() < 1e-6, "bottom-right: {bottom_right:?}");
        // Secondary view of a different size (e.g. Desktop Pet 340x340 CSS px) maps independently.
        let pet_center = state.canvas_to_model_in(170.0, 170.0, 340.0, 340.0).expect("pet mapped");
        assert!((pet_center.0 - 8.0).abs() < 1e-6 && (pet_center.1 - 8.0).abs() < 1e-6, "pet-center: {pet_center:?}");
    }

    #[test]
    fn expressions_ease_in_and_out_and_external_mouth_drives_lips() {
        let m = model("E");
        let mut anim = Anim::new(&m);
        anim.set_idle(false);
        let mut target = BTreeMap::new();
        target.insert("shy".to_string(), 1.0);
        anim.set_expr_target(target);
        anim.advance_full(0.05, crate::voice::Mouth::default(), None);
        let mid_in = *anim.shown_expr.get("shy").unwrap_or(&0.0);
        assert!(mid_in > 0.1 && mid_in < 0.9, "expression eases in smoothly: {mid_in}");

        anim.set_expr_target(BTreeMap::new());
        anim.advance_full(0.05, crate::voice::Mouth::default(), None);
        let mid_out = *anim.shown_expr.get("shy").unwrap_or(&0.0);
        assert!(mid_out > 0.0 && mid_out < mid_in, "expression eases out smoothly: {mid_out} vs {mid_in}");

        anim.set_external_mouth(0.75, 0.4);
        anim.advance_full(0.016, crate::voice::Mouth::default(), None);
        assert!((anim.params().mouth_open - 0.75).abs() < 1e-6);
        assert!((anim.params().vowel - 0.4).abs() < 1e-6);

        anim.clear_external_mouth();
        anim.advance_full(0.016, crate::voice::Mouth::default(), None);
        assert_eq!(anim.params().mouth_open, 0.0);
    }

    #[test]
    fn tuning_blink_scales_wait_inversely() {
        let m = model("B");
        let mut anim = Anim::new(&m);
        anim.idle.blink_t = -1.0;
        anim.idle.next_blink = anim.time() + 4.0;
        anim.set_tuning(&[("blink".to_string(), Some(2.0))]).expect("valid");
        // Doubling blink rate halves remaining wait from 4.0s to 2.0s.
        assert!((anim.idle.next_blink - (anim.time() + 2.0)).abs() < 1e-6);
        assert!((anim.idle.blink_rate - 2.0).abs() < 1e-6);
    }

    #[test]
    fn idle_gaze_and_brows_converge_across_advance_full() {
        let m = model("Gaze");
        let mut anim = Anim::new(&m);
        // Set pointer to (1.0, 1.0) so both gaze (eyeBallX) and attend brow lift are non-zero.
        anim.look_at(Some(1.0), -1.0);
        for _ in 0..90 {
            anim.advance_full(1.0 / 60.0, crate::voice::Mouth::default(), None);
        }
        // Before the B1 fix, base_params reset clamped 60fps eyeBallX to ~0.23 and browLY to ~0.07.
        assert!(anim.params().eye_ball_x > 0.45, "eye_ball_x should converge near target: {}", anim.params().eye_ball_x);
        assert!(anim.params().brow_l_y > 0.35, "brow_l_y should converge near target: {}", anim.params().brow_l_y);
        assert_eq!(anim.params().brow_l_y, anim.params().brow_r_y);
    }

    #[test]
    fn multi_view_step_deduplicates_within_same_frame() {
        let state = PlayerState::new();
        state.set_model(model("Dedupe"));
        let t0 = Instant::now();
        // First call seeds the clock (dt = 0).
        assert!(!state.step(t0));
        // Second view within <4ms skips stepping.
        assert!(!state.step(t0 + std::time::Duration::from_millis(1)));
        // Next display frame (>=4ms) advances once.
        assert!(state.step(t0 + std::time::Duration::from_millis(16)));
        let v1 = state.with_anim(|a| a.version()).unwrap();
        // Another view 2ms later skips stepping and leaves version unchanged.
        assert!(!state.step(t0 + std::time::Duration::from_millis(18)));
        let v2 = state.with_anim(|a| a.version()).unwrap();
        assert_eq!(v1, v2);
    }

    #[test]
    fn paused_player_reaps_finished_voice() {
        // Construct a minimal 1-sample silent 24 kHz 16-bit mono WAV (~0.04ms duration).
        let mut wav = Vec::with_capacity(46);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&38u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&24000u32.to_le_bytes());
        wav.extend_from_slice(&48000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&2u32.to_le_bytes());
        wav.extend_from_slice(&0i16.to_le_bytes());

        let state = PlayerState::new();
        let voice = crate::voice::Voice::lipsync_only(&wav).expect("lipsync voice");
        state.set_voice(Some(voice));
        state.pause();
        std::thread::sleep(std::time::Duration::from_millis(2));
        // Stepping while paused returns false, yet still reaps the finished Voice.
        assert!(!state.step(Instant::now()));
        assert!(state.voice.lock().unwrap().is_none(), "finished voice should be reaped while paused");
    }
}
