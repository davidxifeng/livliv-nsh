// The pose and face a character takes, on their own: the drivers, the idle motion and the bodies that are not a
// puppet (a PNGTuber, a VRM) work with these, so none of them has to load the renderer.
// Mirrors src/runtime/params.ts (the player's TypeScript source).

/// Shared pose and face parameters (`Params`).
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Params {
    pub angle_x: f64,
    pub angle_y: f64,
    pub angle_z: f64,
    pub eye_l_open: f64,
    pub eye_r_open: f64,
    pub eye_ball_x: f64,
    pub eye_ball_y: f64,
    pub brow_l_y: f64,
    pub brow_r_y: f64,
    pub mouth_open: f64,
    pub smile: f64,
    /// the voice's vowel (vowel.ts): -1 round (o, u) .. +1 wide (i, e), 0 neither
    pub vowel: f64,
    pub body_x: f64,
    pub body_z: f64,
    pub breath: f64,
}

impl Params {
    /// A param by the player's name (`angleX`, `eyeLOpen`, ...), as the keyforms' keys name them.
    pub fn get(&self, key: &str) -> f64 {
        match key {
            "angleX" => self.angle_x,
            "angleY" => self.angle_y,
            "angleZ" => self.angle_z,
            "eyeLOpen" => self.eye_l_open,
            "eyeROpen" => self.eye_r_open,
            "eyeBallX" => self.eye_ball_x,
            "eyeBallY" => self.eye_ball_y,
            "browLY" => self.brow_l_y,
            "browRY" => self.brow_r_y,
            "mouthOpen" => self.mouth_open,
            "smile" => self.smile,
            "vowel" => self.vowel,
            "bodyX" => self.body_x,
            "bodyZ" => self.body_z,
            "breath" => self.breath,
            _ => 0.0,
        }
    }

    /// The same, for the tracking (`tracking.ts`'s `P[k] += …`).
    pub fn set(&mut self, key: &str, v: f64) {
        match key {
            "angleX" => self.angle_x = v,
            "angleY" => self.angle_y = v,
            "angleZ" => self.angle_z = v,
            "eyeLOpen" => self.eye_l_open = v,
            "eyeROpen" => self.eye_r_open = v,
            "eyeBallX" => self.eye_ball_x = v,
            "eyeBallY" => self.eye_ball_y = v,
            "browLY" => self.brow_l_y = v,
            "browRY" => self.brow_r_y = v,
            "mouthOpen" => self.mouth_open = v,
            "smile" => self.smile = v,
            "vowel" => self.vowel = v,
            "bodyX" => self.body_x = v,
            "bodyZ" => self.body_z = v,
            "breath" => self.breath = v,
            _ => {}
        }
    }
}

/// Neutral rest parameters (`defaultParams`).
impl Default for Params {
    fn default() -> Self {
        Params {
            angle_x: 0.0,
            angle_y: 0.0,
            angle_z: 0.0,
            eye_l_open: 1.0,
            eye_r_open: 1.0,
            eye_ball_x: 0.0,
            eye_ball_y: 0.0,
            brow_l_y: 0.0,
            brow_r_y: 0.0,
            mouth_open: 0.0,
            smile: 0.0,
            vowel: 0.0,
            body_x: 0.0,
            body_z: 0.0,
            breath: 0.0,
        }
    }
}

/// Clamps all pose and face parameters to their valid ranges (`PARAM_RANGES`).
pub fn clamp_params(p: &mut Params) {
    p.angle_x = p.angle_x.clamp(-30.0, 30.0);
    p.angle_y = p.angle_y.clamp(-30.0, 30.0);
    p.angle_z = p.angle_z.clamp(-30.0, 30.0);
    p.eye_l_open = p.eye_l_open.clamp(0.0, 1.0);
    p.eye_r_open = p.eye_r_open.clamp(0.0, 1.0);
    p.eye_ball_x = p.eye_ball_x.clamp(-1.0, 1.0);
    p.eye_ball_y = p.eye_ball_y.clamp(-1.0, 1.0);
    p.brow_l_y = p.brow_l_y.clamp(-1.0, 1.0);
    p.brow_r_y = p.brow_r_y.clamp(-1.0, 1.0);
    p.mouth_open = p.mouth_open.clamp(0.0, 1.0);
    p.smile = p.smile.clamp(0.0, 1.0);
    p.vowel = p.vowel.clamp(-1.0, 1.0);
    p.body_x = p.body_x.clamp(-10.0, 10.0);
    p.body_z = p.body_z.clamp(-10.0, 10.0);
    p.breath = p.breath.clamp(0.0, 1.0);
}

/// Canonical cubic smoothstep from `a` to `b` (`smooth`).
/// Supports both ascending (`a < b`) and descending (`a > b`) ramps.
pub fn smooth(a: f64, b: f64, x: f64) -> f64 {
    if a == b {
        return if x < a { 0.0 } else { 1.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Deterministic seeded PRNG (mulberry32) producing values in `[0, 1)`.
#[derive(Clone, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed as u32)
    }

    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4_294_967_296.0
    }
}

/// The open eye's opacity at eye-open `open` (`eyeFade`).
pub fn eye_fade(open: f64, handover: bool) -> f64 {
    if handover {
        smooth(0.03, 0.06, open)
    } else {
        smooth(0.02, 0.2, open)
    }
}

/// A blink's eye-open value `t` s after it began (`blinkOpen`).
pub fn blink_open(t: f64, hold: f64) -> f64 {
    let b = t / 0.075;
    let h = hold / 0.075;
    let v = if b < 1.0 {
        1.0 - b
    } else if b < 1.0 + h {
        0.0
    } else if b < 2.6 + h {
        (b - 1.0 - h) / 1.6
    } else {
        1.0
    };
    v.clamp(0.0, 1.0)
}

/// Whether a blink that began `t` s ago is over (`blinkOver`).
pub fn blink_over(t: f64, hold: f64) -> bool {
    t / 0.075 >= 2.6 + hold / 0.075
}

/// User-facing feel settings (`Tuning`); `1.0` = default.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tuning {
    pub turn: f64,
    pub hair: f64,
    pub blink: f64,
    pub expr: f64,
    pub mouth: f64,
    pub breath: f64,
    pub gaze: f64,
    pub nod: Option<f64>,
    pub hair_front: Option<f64>,
    pub hair_back: Option<f64>,
    pub hair_sway: Option<f64>,
    pub hair_rest: Option<f64>,
    pub fringe: Option<f64>,
    pub parts: Option<f64>,
    pub parts_ear: Option<f64>,
    pub parts_cheek: Option<f64>,
    pub parts_mass: Option<f64>,
}

/// Default feel settings (`defaultTuning`).
impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            turn: 1.0,
            hair: 1.0,
            blink: 1.0,
            expr: 1.0,
            mouth: 1.0,
            breath: 1.0,
            gaze: 1.0,
            nod: None,
            hair_front: None,
            hair_back: None,
            hair_sway: None,
            hair_rest: None,
            fringe: None,
            parts: None,
            parts_ear: None,
            parts_cheek: None,
            parts_mass: None,
        }
    }
}

impl Tuning {
    /// Every feel setting's name (`TUNING_KEYS`).
    pub const KEYS: [&'static str; 17] = [
        "turn", "nod", "hair", "hairFront", "hairBack", "hairSway", "hairRest", "blink", "expr", "mouth",
        "breath", "gaze", "fringe", "parts", "partsEar", "partsCheek", "partsMass",
    ];

    /// Whether `defaultTuning` always has this one (the rest are unset by default).
    pub fn is_default_key(key: &str) -> bool {
        matches!(key, "turn" | "nod" | "hair" | "blink" | "expr" | "mouth" | "breath" | "gaze")
    }

    /// A setting's value, `None` when it is unset.
    pub fn get(&self, key: &str) -> Option<f64> {
        Some(match key {
            "turn" => self.turn,
            "hair" => self.hair,
            "blink" => self.blink,
            "expr" => self.expr,
            "mouth" => self.mouth,
            "breath" => self.breath,
            "gaze" => self.gaze,
            "nod" => return self.nod,
            "hairFront" => return self.hair_front,
            "hairBack" => return self.hair_back,
            "hairSway" => return self.hair_sway,
            "hairRest" => return self.hair_rest,
            "fringe" => return self.fringe,
            "parts" => return self.parts,
            "partsEar" => return self.parts_ear,
            "partsCheek" => return self.parts_cheek,
            "partsMass" => return self.parts_mass,
            _ => return None,
        })
    }

    /// Sets one, at most 10 (`setTuning`).
    pub fn set(&mut self, key: &str, v: f64) {
        let v = v.min(10.0);
        match key {
            "turn" => self.turn = v,
            "hair" => self.hair = v,
            "blink" => self.blink = v,
            "expr" => self.expr = v,
            "mouth" => self.mouth = v,
            "breath" => self.breath = v,
            "gaze" => self.gaze = v,
            "nod" => self.nod = Some(v),
            "hairFront" => self.hair_front = Some(v),
            "hairBack" => self.hair_back = Some(v),
            "hairSway" => self.hair_sway = Some(v),
            "hairRest" => self.hair_rest = Some(v),
            "fringe" => self.fringe = Some(v),
            "parts" => self.parts = Some(v),
            "partsEar" => self.parts_ear = Some(v),
            "partsCheek" => self.parts_cheek = Some(v),
            "partsMass" => self.parts_mass = Some(v),
            _ => {}
        }
    }

    /// Puts one back to unset (`delete T[k]`).
    pub fn unset(&mut self, key: &str) {
        match key {
            "nod" => self.nod = None,
            "hairFront" => self.hair_front = None,
            "hairBack" => self.hair_back = None,
            "hairSway" => self.hair_sway = None,
            "hairRest" => self.hair_rest = None,
            "fringe" => self.fringe = None,
            "parts" => self.parts = None,
            "partsEar" => self.parts_ear = None,
            "partsCheek" => self.parts_cheek = None,
            "partsMass" => self.parts_mass = None,
            _ => {}
        }
    }
}