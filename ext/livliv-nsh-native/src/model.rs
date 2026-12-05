//! A LivLiv model as its `model.json` describes it (format 4), and which of its layers the rest frame shows.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::params::Tuning;

/// The most `model.json` may hold, as the web player's limits: its bytes, its layers, a side of its canvas.
pub(crate) const JSON_BYTES: usize = 4 << 20;
const LAYERS: usize = 512;
const CANVAS: f64 = 8192.0;

/// A LivLiv model: the manifest and the rig of a character (`model.json`).
#[derive(Debug, Clone, Deserialize)]
pub struct ModelDef {
    /// `"livliv-model"`.
    pub format: String,
    /// 4.
    pub version: u32,
    pub name: String,
    /// The drawing's size in model pixels: width and height.
    pub canvas: [f64; 2],
    /// In drawing order, the bottom first.
    pub layers: Vec<LayerDef>,
    pub anchors: Anchors,
    /// What a player needs to play it: `"full_body"` for a full-body character, else nothing.
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub expressions: Vec<Expression>,
    /// The rig recipe: how the drawing turns, breathes and swings. Missing: the player's default rig.
    #[serde(default)]
    pub rig: Option<Rig>,
    /// The feel settings saved in the model, over the player's defaults.
    #[serde(default)]
    pub tuning: Option<Tuning>,
    /// The head-turn keyforms measured from a generated video, a file next to model.json.
    #[serde(default)]
    pub keyforms: Option<String>,
    /// What the model was drawn for, which decides how the lids are drawn.
    #[serde(default)]
    pub profile: Option<Profile>,
}

/// What the model was drawn for: the profile's id, and how the input faces (`profile`).
#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub id: String,
    /// `front`, `three_quarter`, ... (v4's `profile.facing`).
    #[serde(default)]
    pub facing: Option<String>,
    /// Whether the input wears glasses.
    #[serde(default)]
    pub glasses: Option<bool>,
}

/// An expression the model was drawn for.
#[derive(Debug, Clone, Deserialize)]
pub struct Expression {
    pub id: String,
    /// Its name by language tag.
    #[serde(default)]
    pub label: BTreeMap<String, String>,
    /// Suggested keyboard shortcut `"1"`..`"9"` when declared by the model.
    #[serde(default, alias = "key")]
    pub hotkey: Option<String>,
}

/// Where the parts of the character are, in model pixels from the drawing's top left corner.
#[derive(Debug, Clone, Deserialize)]
pub struct Anchors {
    pub head: Ellipse,
    pub face: [f64; 4],
    pub neck_y: f64,
    pub bottom_y: f64,
    pub hair_root_y: f64,
    /// The eyes' boxes, the one on the image's left first.
    #[serde(default)]
    pub eyes: Vec<[f64; 4]>,
    /// A full-body model's head-and-chest window: what a view shows of it.
    #[serde(default)]
    pub frame: Option<[f64; 4]>,
    /// The lowest hair pixel, where long hair swings with its full weight (full-body models).
    #[serde(default)]
    pub hair_bottom_y: Option<f64>,
    /// Per eye (image left first): its box, or null when no brow was found.
    #[serde(default)]
    pub brows: Option<Vec<Option<[f64; 4]>>>,
    /// Per eye: the brow's and the lash's line, which a brow lift fades against.
    #[serde(default)]
    pub brow_lines: Option<Vec<Option<BrowLine>>>,
    /// The jaw's lines: where it starts and where the chin is.
    #[serde(default)]
    pub jaw: Option<Jaw>,
    /// The chest, which breathing lifts a little more than the shoulders.
    #[serde(default)]
    pub chest: Option<Ellipse>,
    /// A full-body model's points and ground line (`fullbody.ts`).
    #[serde(default)]
    pub body: Option<BodyAnchors>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Ellipse {
    pub cx: f64,
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
}

/// A brow's box and the lines a lift fades against (`anchors.brow_lines`).
#[derive(Debug, Clone, Deserialize)]
pub struct BrowLine {
    pub x: Vec<f64>,
    pub bottom: Vec<f64>,
    pub lid: Vec<f64>,
    #[serde(default)]
    pub cap: Option<Vec<f64>>,
}

/// Where the jaw starts and where the chin is (`anchors.jaw`).
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Jaw {
    pub top: f64,
    pub chin: f64,
    #[serde(default)]
    pub half: f64,
    #[serde(default)]
    pub open: f64,
    #[serde(default)]
    pub round: Option<f64>,
    #[serde(default)]
    pub wide: Option<f64>,
}

/// A full-body model's points (`anchors.body`), kept as the file has them.
#[derive(Debug, Clone, Deserialize)]
pub struct BodyAnchors {
    /// The hips and ankles, as the file has them: `[x, y, confidence]`.
    pub hip_l: [f64; 3],
    pub hip_r: [f64; 3],
    pub ankle_l: [f64; 3],
    pub ankle_r: [f64; 3],
    #[serde(default)]
    pub knee_l: Option<[f64; 3]>,
    #[serde(default)]
    pub knee_r: Option<[f64; 3]>,
    /// Where a skirt or coat ends, and its left and right ends there; missing: nothing hangs.
    #[serde(default)]
    pub hem_y: Option<f64>,
    #[serde(default)]
    pub hem_x: Option<[f64; 2]>,
}

/// The rig recipe (`rig`): every field may be missing, each over the player's default.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Rig {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub bulge: f64,
    pub hair: Hair,
    pub hair_limit: f64,
    /// How much each chain [front, back, side] is thrown by the head's own acceleration.
    pub hair_drive: Option<Vec<f64>>,
    pub wind: f64,
    pub breath: f64,
    pub sway: f64,
    pub brow: f64,
    pub body: BodyRig,
    /// Hand-rigged swinging pieces (`rig.chains`).
    pub chains: Option<Vec<ChainDef>>,
    pub pitch_ease: Option<f64>,
    pub bulge_shape: Option<f64>,
    pub drift: Option<[f64; 2]>,
    pub bulge_extent: Option<Vec<f64>>,
    pub neck: Option<NeckRig>,
    pub jaw: Option<f64>,
    pub lattice: Option<f64>,
    /// Soft parts (`rig.parts`, parsed by `parts::read_parts`).
    pub parts: Option<Vec<serde_json::Value>>,
}

/// The hair's spring chains (`rig.hair`), each `[k1, c1, gain, k2, c2]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Hair {
    pub front: Vec<f64>,
    pub back: Vec<f64>,
    pub side: Option<Vec<f64>>,
}

/// The torso's follow (`rig.body`).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
pub struct BodyRig {
    pub yaw: f64,
    pub roll: f64,
    pub breath: f64,
    pub bust: f64,
}

/// The neck's twist (`rig.neck`).
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(default)]
pub struct NeckRig {
    pub twist: f64,
    pub reach: Option<f64>,
}

/// One hand-rigged swinging piece (`rig.chains`).
#[derive(Debug, Clone, Deserialize)]
pub struct ChainDef {
    pub id: String,
    #[serde(default)]
    pub attach: Option<String>,
    #[serde(default)]
    pub depth: Option<f64>,
    pub points: Vec<[f64; 2]>,
    pub k: [f64; 2],
    pub damp: f64,
    pub drive: f64,
    pub hang: f64,
    pub wind: f64,
    #[serde(default)]
    pub freq: Option<f64>,
    #[serde(default)]
    pub limit: Option<f64>,
    #[serde(default)]
    pub sigma: Option<f64>,
    #[serde(default)]
    pub reach: Option<f64>,
    #[serde(default)]
    pub bias: Option<BTreeMap<String, f64>>,
}

impl Default for Rig {
    /// The player's default rig (`defaultRig()`), which a model's own fields are read over.
    fn default() -> Self {
        Self {
            yaw: 0.27,
            pitch: 0.22,
            roll: 0.5,
            bulge: 0.6,
            hair: Hair::default(),
            hair_limit: 0.25,
            hair_drive: None,
            wind: 1.0,
            breath: 1.0,
            sway: 1.0,
            brow: 0.06,
            body: BodyRig::default(),
            chains: None,
            pitch_ease: None,
            bulge_shape: None,
            drift: None,
            bulge_extent: None,
            neck: None,
            jaw: None,
            lattice: None,
            parts: None,
        }
    }
}

impl Default for Hair {
    fn default() -> Self {
        Self { front: vec![140.0, 11.0, 0.022, 70.0, 7.0], back: vec![48.0, 5.5, 0.06, 24.0, 3.5], side: None }
    }
}

impl Default for BodyRig {
    fn default() -> Self {
        Self { yaw: 0.35, roll: 0.3, breath: 1.0, bust: 0.0 }
    }
}

impl Default for NeckRig {
    fn default() -> Self {
        Self { twist: 0.0, reach: None }
    }
}

impl ModelDef {
    /// The model's rig, its own fields over the player's defaults (`build()`).
    pub fn rig(&self) -> Rig {
        let mut rig = self.rig.clone().unwrap_or_default();
        // The chest spring is off for every model, as on livliv.ai: a saved value is not applied (`build()`).
        rig.body.bust = 0.0;
        rig
    }

    /// The feel settings the model plays with (`ownTuning`): its own over the defaults.
    pub fn tuning(&self) -> Tuning {
        self.tuning.unwrap_or_default()
    }
}

/// One drawing of the character, over the ones before it.
#[derive(Debug, Clone, Deserialize)]
pub struct LayerDef {
    pub id: String,
    /// Its image, under the model's `textures/`.
    pub texture: String,
    /// Its box on the drawing, in model pixels.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub group: Group,
    /// What the layer is for when it is not a plain part of the drawing.
    #[serde(default)]
    pub role: Option<String>,
    /// How far it moves with the head's turn, beside the head (front hair a little with it, back hair against it).
    #[serde(default)]
    pub depth: f64,
    /// A mouth's shapes, closed first.
    #[serde(default)]
    pub frames: Vec<String>,
    #[serde(default)]
    pub visemes: Vec<String>,
    #[serde(default)]
    pub pivot: Option<[f64; 2]>,
    /// The layer this one stays inside (an iris, its eye).
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub range: Option<[f64; 2]>,
    /// An eye's whites, which keep its iris inside them.
    #[serde(default)]
    pub mask: Option<String>,
    /// How much each expression shows the layer (0..1), when it is shown by expressions only.
    #[serde(default)]
    pub show: Option<BTreeMap<String, f64>>,
    /// How much each expression hides the layer (0..1).
    #[serde(default)]
    pub hide: Option<BTreeMap<String, f64>>,
    /// Which expression the layer belongs to (`param` in the player, `expression` in a v4 model).
    #[serde(default, alias = "expression")]
    pub param: Option<String>,
    /// An expression patch that redrew the brows: the neutral `brows` layer fades out under it.
    #[serde(default)]
    pub brows: Option<String>,
    /// `role: blush`: how much each expression brings the blush up.
    #[serde(default)]
    pub blush: Option<BTreeMap<String, f64>>,
    /// How far the layer's depth falls off from the skull's edge (`fall`, `fall_end`).
    #[serde(default)]
    pub fall: Option<f64>,
    #[serde(default)]
    pub fall_end: Option<f64>,
    /// A layer hung from one point: it turns about it with the head's roll.
    #[serde(default)]
    pub rigid: Option<[f64; 2]>,
    /// The chains that bend the layer (`rig.chains`).
    #[serde(default)]
    pub bones: Option<Vec<String>>,
    /// The brows drawn over the bangs, which follow what is under them.
    #[serde(default)]
    pub brow_tex: Option<String>,
    /// A mouth's second image, drawn while it talks.
    #[serde(default)]
    pub talk: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Head,
    Body,
    HairBack,
    HairSide,
    HairFront,
    HairInner,
}

impl Group {
    /// Whether the layer is one of the hair's (`group.startsWith('hair')`).
    pub fn is_hair(self) -> bool {
        matches!(self, Group::HairBack | Group::HairSide | Group::HairFront | Group::HairInner)
    }
}

/// The image a layer shows at rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestImage {
    Texture,
    Frame(usize),
}

impl LayerDef {
    /// The image the layer shows at rest: a mouth's closed frame, else its texture.
    /// Every layer with an image gets a mesh; per-frame visibility is decided in `deform()`.
    pub fn at_rest(&self) -> Option<RestImage> {
        if self.role.as_deref() == Some("mouth") && self.frames.len() >= 3 {
            return Some(RestImage::Frame(0));
        }
        if !self.texture.is_empty() {
            return Some(RestImage::Texture);
        }
        self.frames.first().map(|_| RestImage::Frame(0))
    }
}

/// Reads `model.json`. Refuses what the web player refuses, in words of its own, and what is not format 4;
/// a v3 (`livemaker-puppet`) manifest is lowered first, as `format.ts`'s `lower()` does.
pub fn read_model(json: &[u8]) -> Result<ModelDef, String> {
    if json.len() > JSON_BYTES {
        return Err(format!("model.json is {} bytes: more than {JSON_BYTES}", json.len()));
    }
    let mut value: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| format!("model.json is not one this player reads: {e}"))?;
    normalize_legacy(&mut value)?;
    let def: ModelDef =
        serde_json::from_value(value).map_err(|e| format!("model.json is not one this player reads: {e}"))?;
    match (def.format.as_str(), def.version) {
        ("livliv-model", 1..=4) => {}
        ("livliv-model", version) => {
            return Err(format!("model.json is format {version}: newer than the 4 this player reads"))
        }
        (other, _) => {
            return Err(format!("model.json is `{other}`: this player reads LivLiv models of format 4"))
        }
    }
    if def.requires.iter().any(|feature| feature != "full_body") {
        return Err("this player does not play what the model requires".to_owned());
    }
    let [w, h] = def.canvas;
    if !(1.0..=CANVAS).contains(&w) || !(1.0..=CANVAS).contains(&h) {
        return Err(format!("the drawing is {w} × {h}: a side is empty or more than {CANVAS}"));
    }
    if def.layers.is_empty() || def.layers.len() > LAYERS {
        return Err(format!("the model has {} layers: one to {LAYERS} expected", def.layers.len()));
    }
    for layer in &def.layers {
        if !layer.w.is_finite() || !layer.h.is_finite() || layer.w <= 0.0 || layer.h <= 0.0 {
            return Err(format!("layer `{}` has no size", layer.id));
        }
        for path in std::iter::once(&layer.texture)
            .chain(&layer.frames)
            .chain(layer.mask.iter())
            .chain(layer.talk.iter())
        {
            if !is_image_path(path) {
                return Err(format!("layer `{}` names `{path}`: not an image under textures/", layer.id));
            }
        }
    }
    if let Some(lines) = &def.anchors.brow_lines {
        for (i, line) in lines.iter().enumerate() {
            if let Some(line) = line {
                let n = line.x.len();
                if n == 0
                    || line.bottom.len() != n
                    || line.lid.len() != n
                    || line.cap.as_ref().is_some_and(|c| c.len() != n)
                {
                    return Err(format!("anchors.brow_lines[{i}] has mismatched or empty sample arrays"));
                }
            }
        }
    }
    if let Some(rig) = &def.rig {
        let valid_hair = |v: &[f64]| v.len() >= 5 && v.iter().all(|x| x.is_finite());
        if !valid_hair(&rig.hair.front) || !valid_hair(&rig.hair.back) {
            return Err("rig.hair front/back chains must have at least 5 finite numbers".to_owned());
        }
        if let Some(side) = &rig.hair.side
            && !valid_hair(side)
        {
            return Err("rig.hair.side chain must have at least 5 finite numbers".to_owned());
        }
        if let Some(drive) = &rig.hair_drive
            && (drive.is_empty() || !drive.iter().all(|x| x.is_finite()))
        {
            return Err("rig.hair_drive must be non-empty and finite".to_owned());
        }
        if let Some(ext) = &rig.bulge_extent
            && (ext.len() < 3 || !ext.iter().all(|x| x.is_finite()))
        {
            return Err("rig.bulge_extent must have at least 3 finite numbers".to_owned());
        }
        if let Some(chains) = &rig.chains {
            for chain in chains {
                if chain.points.len() < 2 || chain.points.len() > 256 {
                    return Err(format!(
                        "chain `{}` has {} points: 2 to 256 expected",
                        chain.id,
                        chain.points.len()
                    ));
                }
                if !chain.points.iter().all(|p| p[0].is_finite() && p[1].is_finite()) {
                    return Err(format!("chain `{}` has non-finite point coordinates", chain.id));
                }
            }
        }
    }
    Ok(def)
}

/// A layer's image path: a plain file name under `textures/`, WebP or PNG.
fn is_image_path(path: &str) -> bool {
    let Some(name) = path.strip_prefix("textures/") else {
        return false;
    };
    let (stem, extension) = name.rsplit_once('.').unwrap_or(("", ""));
    !stem.is_empty()
        && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
        && matches!(extension, "webp" | "png")
}

/// `FORMAT`: what a v4 manifest says it is.
pub const FORMAT: &str = "livliv-model";
/// `FORMAT_VERSION`: the newest manifest this player reads.
pub const FORMAT_VERSION: u64 = 4;
/// `LEGACY_FORMAT`: what a v3 manifest says it is.
pub const LEGACY_FORMAT: &str = "livemaker-puppet";
/// `LEGACY_VERSION`: the newest v3 there was.
pub const LEGACY_VERSION: u64 = 3;

/// `format.ts`'s `lower()`: a v3 manifest rewritten in the v4 shape, in place. A v4 one is left alone.
fn normalize_legacy(value: &mut serde_json::Value) -> Result<(), String> {
    use serde_json::{Value, json};
    let Some(map) = value.as_object_mut() else { return Ok(()) };
    let legacy = match map.get("format") {
        None => true,
        Some(Value::String(format)) => format == LEGACY_FORMAT,
        Some(_) => false,
    };
    if !legacy {
        return Ok(());
    }
    let version = map.get("version").and_then(Value::as_u64).unwrap_or(LEGACY_VERSION);
    if version > LEGACY_VERSION {
        return Err(format!("this model says format \"{LEGACY_FORMAT}\" version {version}, which never existed"));
    }
    map.insert("format".into(), json!(FORMAT));
    map.insert("version".into(), json!(FORMAT_VERSION));
    // A layer's `label` is its name, its `expression` the param it follows, its depth 0 by default.
    if let Some(layers) = map.get_mut("layers").and_then(Value::as_array_mut) {
        for layer in layers.iter_mut().filter_map(Value::as_object_mut) {
            if let Some(label) = layer.remove("label") {
                let name = label_text(&label)
                    .or_else(|| layer.get("id").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                layer.insert("name".into(), Value::String(name));
            }
            if let Some(expression) = layer.remove("expression") {
                layer.insert("param".into(), expression);
            }
            layer.entry("depth").or_insert_with(|| json!(0.0));
        }
    }
    // The feel settings were snake_case.
    if let Some(tuning) = map.get_mut("tuning").and_then(Value::as_object_mut) {
        for (was, is) in [
            ("hair_front", "hairFront"),
            ("hair_back", "hairBack"),
            ("hair_sway", "hairSway"),
            ("hair_rest", "hairRest"),
            ("parts_ear", "partsEar"),
            ("parts_cheek", "partsCheek"),
            ("parts_mass", "partsMass"),
        ] {
            if let Some(v) = tuning.remove(was) {
                tuning.insert(is.into(), v);
            }
        }
        // Whatever the model does not set is the default (`defaultTuning`): the eight it always has.
        for key in ["turn", "nod", "hair", "blink", "expr", "mouth", "breath", "gaze"] {
            tuning.entry(key.to_string()).or_insert_with(|| json!(1.0));
        }
    }
    // An expression's `label` was its one name, its `hotkey` its key.
    if let Some(expressions) = map.get_mut("expressions").and_then(Value::as_array_mut) {
        for expression in expressions.iter_mut().filter_map(Value::as_object_mut) {
            if let Some(label) = expression.remove("label") {
                // This player keeps the label map as `label` (the web player's `labels`).
                expression.insert("labels".into(), label.clone());
                expression.insert("label".into(), label);
            }
            if let Some(key) = expression.remove("hotkey") {
                expression.insert("key".into(), key);
            }
        }
    }
    Ok(())
}

/// A layer's or an expression's label as the player shows it: the string, or the English one of a map.
fn label_text(label: &serde_json::Value) -> Option<String> {
    match label {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Object(map) => map
            .get("en")
            .or_else(|| map.values().next())
            .and_then(serde_json::Value::as_str)
            .map(str::to_string),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_refused() {
        let v04 = serde_json::to_vec(&serde_json::json!({
            "format": "livliv-model", "version": 4, "name": "A", "canvas": [16, 16],
            "anchors": { "head": {"cx": 8, "cy": 8, "rx": 4, "ry": 4}, "face": [2, 2, 14, 14],
                         "neck_y": 10, "top_y": 1, "bottom_y": 15, "hair_root_y": 3 },
            "layers": [{ "id": "face", "texture": "textures/face.webp", "x": 0, "y": 0, "w": 16, "h": 16, "group": "head" }]
        })).expect("json");
        assert_eq!(read_model(&v04).expect("a model").layers[0].at_rest(), Some(RestImage::Texture));

        let of = |key: &str, value: serde_json::Value| {
            let mut json: serde_json::Value = serde_json::from_slice(&v04).expect("json");
            json[key] = value;
            serde_json::to_vec(&json).expect("json")
        };
        assert!(read_model(&of("version", 5.into())).unwrap_err().contains("newer than the 4"));
        // A v3 that never was (version 4 of it) is refused; a v3 is lowered.
        let never = of("format", LEGACY_FORMAT.into());
        let never = read_model(&never).unwrap_err();
        assert!(never.contains("never existed"), "{never}");
        assert!(read_model(&of("requires", serde_json::json!(["wings"]))).unwrap_err().contains("requires"));
        assert!(read_model(&of("canvas", serde_json::json!([0, 16]))).unwrap_err().contains("the drawing is 0 × 16"));
        assert!(read_model(&of("layers", serde_json::json!([]))).unwrap_err().contains("0 layers"));
        let outside = of("layers", serde_json::json!([
            { "id": "face", "texture": "../face.webp", "x": 0, "y": 0, "w": 16, "h": 16, "group": "head" }]));
        assert!(read_model(&outside).unwrap_err().contains("not an image under textures/"));
        let oversized = vec![b' '; JSON_BYTES + 1];
        assert!(read_model(&oversized).unwrap_err().contains("bytes"));
        // Malformed rig arrays that would otherwise panic during simulation/deform.
        assert!(read_model(&of("rig", serde_json::json!({ "hair": { "front": [1.0, 2.0] } }))).is_err());
        assert!(read_model(&of("rig", serde_json::json!({ "hair": { "side": [1.0] } }))).is_err());
        assert!(read_model(&of("rig", serde_json::json!({ "hair_drive": [] }))).is_err());
        assert!(read_model(&of("rig", serde_json::json!({ "bulge_extent": [1.0, 1.0] }))).is_err());
        let bad_chain = of("rig", serde_json::json!({
            "chains": [{ "id": "c", "points": [[1.0, 1.0]], "k": [1.0, 1.0], "damp": 0.1, "drive": 0.1, "hang": 0.1, "wind": 0.1 }]
        }));
        assert!(read_model(&bad_chain).unwrap_err().contains("2 to 256"));
    }

    #[test]
    fn a_v3_manifest_is_lowered() {
        let v3 = serde_json::to_vec(&serde_json::json!({
            "format": "livemaker-puppet", "version": 3, "name": "A", "canvas": [16, 16],
            "anchors": { "head": {"cx": 8, "cy": 8, "rx": 4, "ry": 4}, "face": [2, 2, 14, 14],
                         "neck_y": 10, "top_y": 1, "bottom_y": 15, "hair_root_y": 3 },
            "tuning": { "hair_front": 1.5, "parts_cheek": 0.5 },
            "expressions": [{ "id": "smile", "label": { "en": "Smile" }, "hotkey": "1" }],
            "layers": [{ "id": "face", "label": "Face", "expression": "smile",
                         "texture": "textures/face.webp", "x": 0, "y": 0, "w": 16, "h": 16, "group": "head" }]
        })).expect("json");
        let def = read_model(&v3).expect("a v3 model");
        assert_eq!(def.format, FORMAT);
        assert_eq!(def.version, FORMAT_VERSION as u32);
        assert_eq!(def.layers[0].id, "face");
        assert_eq!(def.layers[0].param.as_deref(), Some("smile"));
        assert_eq!(def.tuning().hair_front, Some(1.5));
        assert_eq!(def.tuning().parts_cheek, Some(0.5));
        assert_eq!(def.expressions[0].label.get("en").map(String::as_str), Some("Smile"));
    }

    #[test]
    fn an_unknown_group_is_refused() {
        let json = serde_json::json!({
            "id": "face", "texture": "textures/face.webp", "x": 0, "y": 0, "w": 16, "h": 16, "group": "wings"
        });
        assert!(serde_json::from_value::<LayerDef>(json).is_err());
    }
}
