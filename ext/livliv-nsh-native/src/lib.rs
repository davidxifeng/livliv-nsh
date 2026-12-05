//! `livliv-nsh-native`: the 2.5D LivLiv puppet and 3D VRM avatar native module for NSH.
//!
//! Exports the [`LivLive`] helper module, [`Player`] (2.5D LivLiv puppet), and
//! [`vrm_body::VrmBody`] (3D VRM avatar), along with the GPU view renderers
//! `livliv-nsh-native/puppet` ([`gpu::Puppet`]) and `livliv-nsh-native/vrm`
//! ([`vrm_view::VrmView`]). TypeScript declarations are generated into
//! `.nsh/types/livliv-nsh-native.d.ts`.

mod actions;
mod camera;
mod deform;
mod dsp;
mod filters;
mod fullbody;
mod glb;
mod gpu;
mod idle;
mod keyforms;
mod lattice;
mod math3;
mod vrm;
mod vrm_anim;
mod vrm_body;
mod vrm_dfg;
mod vrm_draw;
mod vrm_gpu;
mod vrm_material;
mod vrm_mesh;
mod vrm_meta;
mod vrm_motions;
mod vrm_pose;
mod vrm_spring;
mod vrm_view;
mod vrm_vrma;
mod vrm_wgsl;

mod load;
mod model;
mod params;
mod parts;
mod pixels;
mod sim;
mod state;
mod track;
mod voice;
mod weights;
mod zip;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use nsh_core::JsonValue;
use nsh_core::prelude::*;
use nsh_gpu::GpuRegistry;

/// What TS imports from `livliv-nsh-native`, and the renderers of the GPU views
/// named `livliv-nsh-native/puppet` and `livliv-nsh-native/vrm`.
#[native_module("livliv-nsh-native")]
fn native(registry: &mut Registry) {
    registry
        .module::<LivLive>()
        .class::<Player>()
        .class::<vrm_body::VrmBody>()
        .gpu_renderer("livliv-nsh-native/puppet", gpu::Puppet::new)
        .gpu_renderer("livliv-nsh-native/vrm", vrm_view::VrmView::new);
}

/// What a player's first view has drawn since it was mounted: a stats readout,
/// or a test.
#[derive(Debug, Clone, PartialEq, JsObject)]
pub struct FrameStats {
    /// The frames drawn.
    pub frames: f64,
    /// Frames a second over the kept intervals (0 before two frames).
    pub fps: f64,
    /// The mean interval between frames, in milliseconds.
    pub avg_ms: f64,
    /// The shortest kept interval, in milliseconds (0 before two frames).
    pub min_ms: f64,
    /// The longest kept interval, in milliseconds (0 before two frames).
    pub max_ms: f64,
    /// The interval 95% of the kept frames were under, in milliseconds.
    pub p95_ms: f64,
    /// The renderer's own time in a frame, mean and longest, in milliseconds.
    pub render_avg_ms: f64,
    pub render_max_ms: f64,
    /// The view's size in pixels.
    pub width: u32,
    pub height: u32,
    /// The view's pixels per point.
    pub scale: f64,
    /// The texture format of the frames.
    pub format: String,
    /// How many views draw this player.
    pub views: u32,
    /// How many of the kept intervals were in each bin: 2 ms from 0, the last one 40 ms and more.
    pub histogram: Vec<u32>,
    /// The loaded model's name (none before one is loaded).
    pub model: Option<String>,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            frames: 0.0,
            fps: 0.0,
            avg_ms: 0.0,
            min_ms: 0.0,
            max_ms: 0.0,
            p95_ms: 0.0,
            render_avg_ms: 0.0,
            render_max_ms: 0.0,
            width: 0,
            height: 0,
            scale: 0.0,
            format: String::new(),
            views: 0,
            histogram: vec![0; state::BINS],
            model: None,
        }
    }
}

impl FrameStats {
    /// The summary of a player's first view.
    fn of(state: &state::PlayerState) -> Self {
        let (log, views) = state.first_view();
        let avg_ms = log.mean_ms();
        let (min_ms, max_ms) = log.spread();
        Self {
            frames: log.frames as f64,
            fps: if avg_ms > 0.0 { 1000.0 / avg_ms } else { 0.0 },
            avg_ms,
            min_ms: f64::from(min_ms),
            max_ms: f64::from(max_ms),
            p95_ms: log.p95_ms(),
            render_avg_ms: if log.frames > 0 { log.render_sum_ms / log.frames as f64 } else { 0.0 },
            render_max_ms: f64::from(log.render_max_ms),
            width: log.width,
            height: log.height,
            scale: f64::from(log.scale),
            format: log.format.clone(),
            views: views as u32,
            histogram: log.histogram.to_vec(),
            model: state.model_name(),
        }
    }
}

fn handle_id(handle: f64) -> Option<u32> {
    if !handle.is_finite() || handle < 0.0 || handle.fract() != 0.0 || handle > f64::from(u32::MAX) {
        return None;
    }
    Some(handle as u32)
}

#[cfg(target_os = "macos")]
fn macos_drag_modifier_down() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceFlagsState(state_id: i32) -> u64;
    }
    const COMBINED_SESSION_STATE: i32 = 0;
    const MASK_CONTROL: u64 = 0x0004_0000;
    const MASK_COMMAND: u64 = 0x0010_0000;
    let flags = unsafe { CGEventSourceFlagsState(COMBINED_SESSION_STATE) };
    (flags & (MASK_CONTROL | MASK_COMMAND)) != 0
}

#[cfg(not(target_os = "macos"))]
fn macos_drag_modifier_down() -> bool {
    false
}

/// The players' measurements and desktop modifier queries.
#[module]
pub struct LivLive;

#[module]
impl LivLive {
    /// What the first view bound to the player of `handle` has drawn so far, and how many views draw it (invalid or unregistered handles return empty stats).
    pub fn stats(handle: f64) -> FrameStats {
        handle_id(handle)
            .and_then(state::get)
            .map(|state| FrameStats::of(&state))
            .unwrap_or_default()
    }

    /// What the views of the VRM body of `handle` have drawn so far, and how many views draw it. Body ids count apart from player ids, so a VRM body's stats are their own call.
    pub fn vrm_stats(handle: f64) -> FrameStats {
        handle_id(handle).map(vrm_body::stats).unwrap_or_default()
    }

    /// Whether Cmd (macOS) or Ctrl is currently held globally, used to arm drag-to-move on click-through Desktop Pet windows.
    pub fn drag_modifier_down() -> bool {
        macos_drag_modifier_down()
    }
}

/// Full-body framing preset for a 2.5D LivLiv `Player`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum FitMode {
    Frame,
    Whole,
    Knee,
}

impl FitMode {
    fn to_u8(self) -> u8 {
        match self {
            FitMode::Frame => 0,
            FitMode::Whole => 1,
            FitMode::Knee => 2,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => FitMode::Whole,
            2 => FitMode::Knee,
            _ => FitMode::Frame,
        }
    }
}

/// A soft part (`rig.parts`), as `player.parts` lists them.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct PartInfo {
    /// The part's id.
    pub id: String,
    /// Its kind: `"cheek"`, `"ear"` or `"mass"`.
    pub kind: String,
}

/// Projected CSS-point hitbox of an interactive soft part inside a view (`partRectsIn`).
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct PartHitRect {
    pub id: String,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// An expression declared by a LivLiv model, with localized labels and optional hotkey `"1"`..`"9"`.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct ExpressionItem {
    /// Expression id passed to `setExpression`.
    pub id: String,
    /// Human-readable display label (prefers Chinese, then English, then any localized label, then id).
    pub label: String,
    /// All localized labels keyed by BCP 47 tag (`zh`, `en`, `ja`, ...).
    pub labels: Option<JsonValue>,
    /// Optional suggested keyboard shortcut `"1"`..`"9"`.
    pub hotkey: Option<String>,
}

/// Camera framing transform (`view` / `setView`).
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct ViewConfig {
    /// Horizontal pan in shares of view width (-2..2).
    pub x: f64,
    /// Vertical pan in shares of view height (-2..2, positive moves up).
    pub y: f64,
    /// Zoom factor around center (0.25..4).
    pub zoom: f64,
    /// When true, frames tightly around the head ellipse (avatar/portrait crop).
    pub head: bool,
}

/// Metadata for a loaded model, resolved by `loadDir`, `loadZip`, `loadFile`, and `loadFiles`.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct ModelInfo {
    /// The character's name.
    pub name: String,
    /// The drawing's size in model pixels: width and height.
    pub width: f64,
    pub height: f64,
    /// How many layers the model has.
    pub layers: u32,
    /// Whether this model is a full-body character (`fit` framing applies).
    pub full_body: bool,
    /// The expressions the model was drawn for, by id.
    pub expressions: Vec<String>,
    /// Expressions with localized display labels and suggested hotkeys.
    pub expression_items: Vec<ExpressionItem>,
}

/// The pose and face parameters as `player.params` gives them (`angleX`, `eyeLOpen`, ...).
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct ParamsOut {
    /// The head's turn, nod and tilt (degrees).
    pub angle_x: f64,
    pub angle_y: f64,
    pub angle_z: f64,
    /// How far each eye is open, 0..1.
    pub eye_l_open: f64,
    pub eye_r_open: f64,
    /// Where the irises look, -1..1.
    pub eye_ball_x: f64,
    pub eye_ball_y: f64,
    /// How far each brow is lifted, -1..1.
    pub brow_l_y: f64,
    pub brow_r_y: f64,
    /// How far the mouth is open, 0..1.
    pub mouth_open: f64,
    /// The smile, 0..1.
    pub smile: f64,
    /// The voice's vowel: -1 round (o, u) .. +1 wide (i, e).
    pub vowel: f64,
    /// The body's turn and tilt.
    pub body_x: f64,
    pub body_z: f64,
    /// The breath, 0..1.
    pub breath: f64,
}

impl From<&crate::params::Params> for ParamsOut {
    fn from(p: &crate::params::Params) -> Self {
        ParamsOut {
            angle_x: p.angle_x,
            angle_y: p.angle_y,
            angle_z: p.angle_z,
            eye_l_open: p.eye_l_open,
            eye_r_open: p.eye_r_open,
            eye_ball_x: p.eye_ball_x,
            eye_ball_y: p.eye_ball_y,
            brow_l_y: p.brow_l_y,
            brow_r_y: p.brow_r_y,
            mouth_open: p.mouth_open,
            smile: p.smile,
            vowel: p.vowel,
            body_x: p.body_x,
            body_z: p.body_z,
            breath: p.breath,
        }
    }
}

/// Partial pose and face parameters passed to `setParams`.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct ParamsIn {
    /// The head's turn (degrees).
    pub angle_x: Option<f64>,
    /// The head's nod (degrees).
    pub angle_y: Option<f64>,
    /// The head's tilt (degrees).
    pub angle_z: Option<f64>,
    /// How far the left eye is open, 0..1.
    pub eye_l_open: Option<f64>,
    /// How far the right eye is open, 0..1.
    pub eye_r_open: Option<f64>,
    /// Where the irises look, -1..1.
    pub eye_ball_x: Option<f64>,
    pub eye_ball_y: Option<f64>,
    /// How far each brow is lifted, -1..1.
    pub brow_l_y: Option<f64>,
    pub brow_r_y: Option<f64>,
    /// How far the mouth is open, 0..1.
    pub mouth_open: Option<f64>,
    /// The smile, 0..1.
    pub smile: Option<f64>,
    /// The voice's vowel: -1 round .. +1 wide.
    pub vowel: Option<f64>,
    /// The body's turn.
    pub body_x: Option<f64>,
    /// The body's tilt.
    pub body_z: Option<f64>,
    /// The breath, 0..1.
    pub breath: Option<f64>,
}

impl ParamsIn {
    /// Writes the provided fields directly into `p`, clamped to valid parameter ranges.
    pub(crate) fn apply(&self, p: &mut crate::params::Params) {
        macro_rules! assign {
            ($($field:ident),+ $(,)?) => {
                $(if let Some(v) = self.$field {
                    p.$field = v;
                })+
            };
        }
        assign!(
            angle_x, angle_y, angle_z,
            eye_l_open, eye_r_open, eye_ball_x, eye_ball_y,
            brow_l_y, brow_r_y, mouth_open, smile, vowel,
            body_x, body_z, breath,
        );
        crate::params::clamp_params(p);
    }
}

/// The feel settings as `player.tuning` gives them: each a factor with 1 the default.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct TuningOut {
    /// How freely the head turns.
    pub turn: f64,
    /// How far the head nods on top of the turn.
    pub nod: Option<f64>,
    /// How freely the hair swings.
    pub hair: f64,
    /// How often the idle motion blinks.
    pub blink: f64,
    /// How readily face tracking reads a smile.
    pub expr: f64,
    /// How far face tracking and lip sync open the mouth.
    pub mouth: f64,
    /// How deeply the character breathes.
    pub breath: f64,
    /// The share of the iris's travel it uses, 0..1.
    pub gaze: f64,
    /// The bangs' springs, when the model sets them.
    pub hair_front: Option<f64>,
    /// Long hair's springs, and the swinging pieces'.
    pub hair_back: Option<f64>,
    /// The long hair's swing below the shoulders.
    pub hair_sway: Option<f64>,
    /// The share of the head's motion long hair resting on the body gives up.
    pub hair_rest: Option<f64>,
    /// How far the bangs stand off the face.
    pub fringe: Option<f64>,
    /// The soft parts' motion; 0 is a frame as without them.
    pub parts: Option<f64>,
    /// The ears' swing and twitches, on top of `parts`.
    pub parts_ear: Option<f64>,
    /// The cheeks' give, on top of `parts`.
    pub parts_cheek: Option<f64>,
    /// The masses' sway, on top of `parts`.
    pub parts_mass: Option<f64>,
}

impl From<&crate::params::Tuning> for TuningOut {
    fn from(t: &crate::params::Tuning) -> Self {
        TuningOut {
            turn: t.turn,
            nod: t.nod,
            hair: t.hair,
            blink: t.blink,
            expr: t.expr,
            mouth: t.mouth,
            breath: t.breath,
            gaze: t.gaze,
            hair_front: t.hair_front,
            hair_back: t.hair_back,
            hair_sway: t.hair_sway,
            hair_rest: t.hair_rest,
            fringe: t.fringe,
            parts: t.parts,
            parts_ear: t.parts_ear,
            parts_cheek: t.parts_cheek,
            parts_mass: t.parts_mass,
        }
    }
}

/// Partial feel settings passed to `setTuning`: each provided field is a factor from 0 up.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct TuningIn {
    /// How freely the head turns.
    pub turn: Option<f64>,
    /// How far the head nods on top of the turn.
    pub nod: Option<f64>,
    /// How freely the hair swings.
    pub hair: Option<f64>,
    /// How often the idle motion blinks.
    pub blink: Option<f64>,
    /// How readily face tracking reads a smile.
    pub expr: Option<f64>,
    /// How far face tracking and lip sync open the mouth.
    pub mouth: Option<f64>,
    /// How deeply the character breathes.
    pub breath: Option<f64>,
    /// The share of the iris's travel it uses, 0..1.
    pub gaze: Option<f64>,
    /// The bangs' springs, when the model sets them.
    pub hair_front: Option<f64>,
    /// Long hair's springs, and the swinging pieces'.
    pub hair_back: Option<f64>,
    /// The long hair's swing below the shoulders.
    pub hair_sway: Option<f64>,
    /// The share of the head's motion long hair resting on the body gives up.
    pub hair_rest: Option<f64>,
    /// How far the bangs stand off the face.
    pub fringe: Option<f64>,
    /// The soft parts' motion; 0 is a frame as without them.
    pub parts: Option<f64>,
    /// The ears' swing and twitches, on top of `parts`.
    pub parts_ear: Option<f64>,
    /// The cheeks' give, on top of `parts`.
    pub parts_cheek: Option<f64>,
    /// The masses' sway, on top of `parts`.
    pub parts_mass: Option<f64>,
}

type TuningField = (&'static str, fn(&TuningIn) -> Option<f64>);

/// Single-source mapping between `TuningIn` fields and `Anim::set_tuning` keys.
const TUNING_FIELDS: &[TuningField] = &[
    ("turn", |t| t.turn),
    ("nod", |t| t.nod),
    ("hair", |t| t.hair),
    ("blink", |t| t.blink),
    ("expr", |t| t.expr),
    ("mouth", |t| t.mouth),
    ("breath", |t| t.breath),
    ("gaze", |t| t.gaze),
    ("hairFront", |t| t.hair_front),
    ("hairBack", |t| t.hair_back),
    ("hairSway", |t| t.hair_sway),
    ("hairRest", |t| t.hair_rest),
    ("fringe", |t| t.fringe),
    ("parts", |t| t.parts),
    ("partsEar", |t| t.parts_ear),
    ("partsCheek", |t| t.parts_cheek),
    ("partsMass", |t| t.parts_mass),
];

impl TuningIn {
    /// Collects provided fields as `(key, Some(value))` pairs for `Anim::set_tuning`.
    fn changes(&self) -> Vec<(String, Option<f64>)> {
        TUNING_FIELDS
            .iter()
            .filter_map(|&(key, get)| get(self).map(|v| (key.to_string(), Some(v))))
            .collect()
    }
}

/// A touch reaction's gesture (`poke`, `many`): an expression from the run's `from`-th press.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct TouchPoke {
    /// The expression's id.
    pub expression: String,
    /// From the run's `from`-th press.
    pub from: usize,
}

/// A touch reaction's hold gesture: an expression once a press is held `after` s.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct TouchHold {
    /// The expression's id.
    pub expression: String,
    /// Once a press is held this long.
    pub after: f64,
}

/// A touch reaction as `player.touchReaction` reports it.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct TouchReaction {
    /// The expression a press shows.
    pub expression: String,
    /// How strongly, 0..1.
    pub weight: f64,
    /// How long it stays after the pointer lets go (s).
    pub tap: f64,
    /// Each run of presses draws one of these at its first press.
    pub pool: Vec<String>,
    /// From the run's `from`-th press.
    pub poke: Option<TouchPoke>,
    /// From the run's `from`-th press, over poke.
    pub many: Option<TouchPoke>,
    /// Once a press is held `after` s, and it stays after letting go.
    pub hold: Option<TouchHold>,
    /// A press within this many seconds of the last one letting go continues its run.
    pub gap: f64,
}

/// The reaction's face on top (`touchReactionShown`); empty when none shows.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct TouchShown {
    /// The expression's id, empty when none shows.
    pub expression: String,
    /// Its weight as shown, 0..1.
    pub weight: f64,
}

/// One file of a model, as `loadFiles` takes it: its path in the package and its bytes.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct FileEntry {
    /// The file's path in the package (`model.json`, `textures/a.webp`, ...).
    pub path: String,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

fn expression_item(e: &model::Expression) -> ExpressionItem {
    let label = e
        .label
        .get("zh")
        .or_else(|| e.label.get("en"))
        .or_else(|| e.label.values().next())
        .cloned()
        .unwrap_or_else(|| e.id.clone());
    let labels = if e.label.is_empty() {
        None
    } else {
        let map: serde_json::Map<String, JsonValue> = e
            .label
            .iter()
            .map(|(k, v)| (k.clone(), JsonValue::String(v.clone())))
            .collect();
        Some(JsonValue::Object(map))
    };
    ExpressionItem {
        id: e.id.clone(),
        label,
        labels,
        hotkey: e.hotkey.clone(),
    }
}

/// Metadata summary returned after loading a model.
fn model_info(model: &load::Model) -> ModelInfo {
    let canvas = [model.def.canvas[0], model.def.canvas[1]];
    let full_body = crate::fullbody::full_body(&model.def.anchors, canvas).is_some();
    ModelInfo {
        name: model.def.name.clone(),
        width: model.def.canvas[0],
        height: model.def.canvas[1],
        layers: model.def.layers.len() as u32,
        full_body,
        expressions: model.def.expressions.iter().map(|x| x.id.clone()).collect(),
        expression_items: model.def.expressions.iter().map(expression_item).collect(),
    }
}

async fn install_loaded<F>(this: Instance<Player>, loader: F) -> Result<ModelInfo, JsError>
where
    F: FnOnce() -> Result<Arc<load::Model>, String> + Send + 'static,
{
    let prepared = blocking(move || loader().map(state::Prepared::new))
        .await
        .map_err(|e| JsError::Error(format!("the load was dropped: {e}")))?
        .map_err(JsError::Error)?;
    let info = model_info(prepared.model());
    this.with(|player| player.state.set_prepared(prepared));
    Ok(info)
}

/// A 2.5D LivLiv character player: its state lives in Rust and is shared with
/// the render thread of every GPU view showing it (by its `id`), so changes
/// made from JS are drawn on the next frame.
#[class]
pub struct Player {
    id: u32,
    state: Arc<state::PlayerState>,
}

impl Player {
    /// Runs `f` on the active animation and immediately re-poses when paused so
    /// static views observe edits on their next redraw.
    fn edit_anim<R>(&self, f: impl FnOnce(&mut state::Anim) -> R) -> Option<R> {
        let paused = !self.state.playing();
        self.state.with_anim_mut(|anim| {
            let out = f(anim);
            if paused {
                anim.pose_now();
            }
            out
        })
    }
}

#[class]
impl Player {
    /// A player showing no model yet.
    pub fn new() -> Self {
        let state = Arc::new(state::PlayerState::new());
        let id = state::register(state.clone());
        Self { id, state }
    }

    /// What a GPU view's `handle` prop takes: the player it shows.
    #[getter]
    pub fn id(&self) -> f64 {
        f64::from(self.id)
    }

    /// Rendering stats for the first GPU view currently drawing this player.
    #[getter]
    pub fn stats(&self) -> FrameStats {
        FrameStats::of(&self.state)
    }

    /// Loads the model whose folder is `dir` (its `model.json` and `textures/`) and shows it in the views of this
    /// player from their next frame; resolves with what the model says of itself. Checked against `capabilities.fs.read`.
    pub async fn load_dir(this: Instance<Self>, dir: String, sys: System) -> Result<ModelInfo, JsError> {
        let manifest = format!("{}/model.json", dir.trim_end_matches('/'));
        let real_manifest = sys.readable_file(&manifest)?;
        let real_dir = real_manifest
            .parent()
            .ok_or_else(|| JsError::Error(format!("{dir}: invalid model directory")))?
            .to_path_buf();
        install_loaded(this, move || load::load_dir(&real_dir)).await
    }

    /// Loads the model in a `.livliv` package (`loadZip`): the model's folder as a ZIP.
    pub async fn load_zip(this: Instance<Self>, bytes: Vec<u8>) -> Result<ModelInfo, JsError> {
        if !crate::zip::is_zip(&bytes) {
            return Err(JsError::Error("that is no .livliv package (not a ZIP)".to_string()));
        }
        install_loaded(this, move || load::load_zip(&bytes)).await
    }

    /// Loads a `.livliv` package from its path (`loadFile`): checked against `capabilities.fs.read`.
    pub async fn load_file(this: Instance<Self>, path: String, sys: System) -> Result<ModelInfo, JsError> {
        let real = sys.readable_file(&path)?;
        install_loaded(this, move || {
            let bytes = std::fs::read(&real).map_err(|e| format!("{}: {e}", real.display()))?;
            if !crate::zip::is_zip(&bytes) {
                return Err("that is no .livliv package (not a ZIP)".to_string());
            }
            load::load_zip(&bytes)
        })
        .await
    }

    /// Loads a model from its files (`loadFiles`), by their path in the package: `model.json` and the
    /// images its layers name.
    pub async fn load_files(this: Instance<Self>, files: Vec<FileEntry>) -> Result<ModelInfo, JsError> {
        let files = files.into_iter().map(|entry| (entry.path, entry.bytes)).collect();
        install_loaded(this, move || load::load_files(files)).await
    }

    /// Plays a voice clip (a 16-bit WAV): the mouth follows it from the next frame, and the idle keeps the rest of
    /// the face moving.
    pub async fn speak(this: Instance<Self>, bytes: Vec<u8>) -> Result<(), String> {
        let state = this.with(|player| player.state.clone());
        let voice = blocking(move || voice::Voice::play(&bytes))
            .await
            .map_err(|e| format!("the voice was dropped: {e}"))??;
        state.set_voice(Some(voice));
        Ok(())
    }

    /// Drives mouth envelope and vowel cue from a 16-bit WAV clip on a wall clock without opening an audio output
    /// device (use when the host app plays TTS audio itself).
    pub async fn lip_sync(this: Instance<Self>, bytes: Vec<u8>) -> Result<(), String> {
        let state = this.with(|player| player.state.clone());
        let voice = blocking(move || voice::Voice::lipsync_only(&bytes))
            .await
            .map_err(|e| format!("the lip sync was dropped: {e}"))??;
        state.set_voice(Some(voice));
        Ok(())
    }

    /// Drives the mouth directly (`open` 0..1, `vowel` -1..1) from an external audio/TTS level meter.
    pub fn set_mouth(this: Instance<Self>, open: f64, vowel: f64) {
        this.with(|player| {
            player.edit_anim(|anim| anim.set_external_mouth(open as f32, vowel as f32));
        });
    }

    /// Releases the external mouth override set by `setMouth`.
    pub fn clear_mouth(this: Instance<Self>) {
        this.with(|player| {
            player.edit_anim(|anim| anim.clear_external_mouth());
        });
    }

    /// Enables or disables the automatic idle motion (default `true`).
    pub fn set_idle(this: Instance<Self>, on: bool) {
        this.with(|player| {
            player.state.with_anim_mut(|anim| anim.set_idle(on));
        });
    }

    /// Whether the automatic idle motion is enabled.
    #[getter]
    pub fn idle(&self) -> bool {
        self.state.with_anim(|anim| anim.idle_enabled()).unwrap_or(true)
    }

    /// Turns the camera on: the character follows the face it sees (the system asks for permission the first
    /// time). While no face is seen, the character eases back to its idle motion.
    pub async fn start_camera(this: Instance<Self>) -> Result<(), String> {
        let state = this.with(|player| player.state.clone());
        // Release any previous camera session (teardown runs off-thread in Camera::drop; start waits for it).
        state.set_camera(None);
        let camera = blocking(camera::Camera::start)
            .await
            .map_err(|e| format!("the camera was dropped: {e}"))??;
        state.set_camera(Some(Arc::new(camera)));
        Ok(())
    }

    /// Mirror the camera (the default): turn to your left and the character turns to the screen's left.
    pub fn set_tracking_mirror(this: Instance<Self>, mirror: bool) {
        this.with(|player| player.state.with_tracker(|t| t.set_mirror(mirror)));
    }

    /// The pose the character is in now becomes 'front' (`calibrate`).
    pub fn calibrate_tracking(this: Instance<Self>) {
        this.with(|player| player.state.with_tracker(|t| t.calibrate()));
    }

    /// Whether the camera sees a face.
    #[getter]
    pub fn tracking_seen(&self) -> bool {
        self.state.with_tracker(|t| t.sees(camera::now_ms()))
    }

    /// The soft parts this model plays (`rig.parts`): their ids and kinds.
    #[getter]
    pub fn parts(&self) -> Vec<PartInfo> {
        self.state
            .with_anim(|anim| {
                anim.built
                    .soft_parts
                    .iter()
                    .map(|p| PartInfo { id: p.id().to_string(), kind: p.kind().to_string() })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A pointer goes down on the soft part under it (`touchDown`), at `x`/`y` model px as drawn.
    /// Returns `true` if a soft part captured the press.
    pub fn touch_down(this: Instance<Self>, x: f64, y: f64) -> bool {
        this.with(|player| player.state.with_anim_mut(|anim| anim.touch_down(x, y)))
            .unwrap_or(false)
    }

    /// The held pointer has moved by `dx`/`dy` since it went down (`touchMove`). Returns `true` if a part was held.
    pub fn touch_move(this: Instance<Self>, dx: f64, dy: f64) -> bool {
        this.with(|player| {
            player.state.with_anim_mut(|anim| {
                let time = anim.time();
                anim.soft.as_mut().is_some_and(|soft| soft.move_to(dx, dy, time))
            })
        })
        .unwrap_or(false)
    }

    /// The touch reaction as it plays (`touchReaction`).
    #[getter]
    pub fn touch_reaction(&self) -> TouchReaction {
        let r = self.state.with_anim(|anim| anim.touch_reaction().clone()).unwrap_or_default();
        TouchReaction {
            expression: r.expression,
            weight: r.weight,
            tap: r.tap,
            pool: r.pool,
            poke: r.poke.map(|(expression, from)| TouchPoke { expression, from }),
            many: r.many.map(|(expression, from)| TouchPoke { expression, from }),
            hold: r.hold.map(|(expression, after)| TouchHold { expression, after }),
            gap: r.gap,
        }
    }

    /// The reaction's face on top and its weight as shown now (`touchReactionShown`); empty when none shows.
    #[getter]
    pub fn touch_reaction_shown(&self) -> TouchShown {
        match self.state.with_anim(|anim| anim.touch_reaction_shown()).flatten() {
            Some((expression, weight)) => TouchShown { expression, weight },
            None => TouchShown::default(),
        }
    }

    /// The pointer lets go (`touchUp`). Returns `true` if a soft part was held.
    pub fn touch_up(this: Instance<Self>) -> bool {
        this.with(|player| {
            player.state.with_anim_mut(|anim| {
                let time = anim.time();
                anim.soft.as_mut().is_some_and(|soft| soft.release(time))
            })
        })
        .unwrap_or(false)
    }

    /// Cancels a held touch (system interruption, focus loss). Returns `true` if a soft part was held.
    pub fn touch_cancel(this: Instance<Self>) -> bool {
        this.with(|player| {
            player.state.with_anim_mut(|anim| {
                let time = anim.time();
                anim.soft.as_mut().is_some_and(|soft| soft.release_with(time, true))
            })
        })
        .unwrap_or(false)
    }

    /// Turns the camera off (teardown runs off-thread without blocking JS).
    pub fn stop_camera(this: Instance<Self>) {
        this.with(|player| player.state.set_camera(None));
    }

    /// Whether the camera is on.
    #[getter]
    pub fn camera_on(&self) -> bool {
        self.state.camera_on()
    }

    /// Stops the clip.
    pub fn stop_speaking(this: Instance<Self>) {
        this.with(|player| player.state.set_voice(None));
    }

    /// Whether a clip is being heard.
    #[getter]
    pub fn speaking(&self) -> bool {
        self.state.speaking()
    }

    /// The pose and face parameters as they are now (`player.params`): what the idle, the drivers and the actions have
    /// made of them this frame.
    #[getter]
    pub fn params(&self) -> ParamsOut {
        self.state.with_anim(|anim| ParamsOut::from(&anim.params())).unwrap_or_default()
    }

    /// Sets some pose and face parameters (`setParams`): the ones given, each clamped to its range. User base
    /// parameters persist across frames alongside the idle motion.
    pub fn set_params(this: Instance<Self>, values: ParamsIn) {
        this.with(|player| {
            player.edit_anim(|anim| {
                let mut params = anim.base_params();
                values.apply(&mut params);
                anim.set_params(params);
            });
        });
    }

    /// The feel settings as they play now (`player.tuning`).
    #[getter]
    pub fn tuning(&self) -> TuningOut {
        self.state.with_anim(|anim| TuningOut::from(&anim.tuning())).unwrap_or_default()
    }

    /// Changes some feel settings while it plays (`setTuning`): each a factor from 0 to 10 (above 10 counts as 10).
    /// A name that is no setting, or a value that is no number from 0 up, is an error and changes nothing.
    pub fn set_tuning(this: Instance<Self>, changes: TuningIn) -> Result<(), String> {
        let changes = changes.changes();
        match this.with(|player| player.state.with_anim_mut(|anim| anim.set_tuning(&changes))) {
            Some(result) => result,
            None => Err("no model is loaded".to_string()),
        }
    }

    /// Puts one feel setting back to the model's own, or to the default.
    pub fn reset_tuning(this: Instance<Self>, key: String) {
        this.with(|player| {
            player.state.with_anim_mut(|anim| anim.reset_tuning(&key));
        });
    }

    /// The expressions the model was drawn for, by id (`player.expressions`).
    #[getter]
    pub fn expressions(&self) -> Vec<String> {
        self.state
            .with_anim(|anim| anim.built.def.expressions.iter().map(|e| e.id.clone()).collect())
            .unwrap_or_default()
    }

    /// Shows an expression (`setExpression`), easing over from the one before; `None` goes back to neutral. `weight`
    /// is how strongly, 0..1. False when no model is loaded or the model has no such expression.
    pub fn set_expression(this: Instance<Self>, id: Option<String>, weight: f64) -> bool {
        let weight = weight.clamp(0.0, 1.0);
        this.with(|player| {
            player.edit_anim(|anim| {
                let target_id = match &id {
                    Some(name) => {
                        if !anim.built.def.expressions.iter().any(|e| &e.id == name) {
                            return false;
                        }
                        name.as_str()
                    }
                    None => "",
                };
                let mut expr = std::collections::BTreeMap::new();
                let mut smile = 0.0;
                if target_id == "smile" {
                    smile = weight;
                } else if !target_id.is_empty() {
                    expr.insert(target_id.to_string(), weight);
                }
                anim.set_smile_chosen(smile);
                anim.set_expr_target(expr);
                true
            })
        })
        .unwrap_or(false)
    }

    /// Plays a short move over whatever drives the character (`act`): `"nod"`, `"shake"`, `"tilt"`, `"hop"` or
    /// `"shy"`, at `strength` 0..1.
    pub fn act(this: Instance<Self>, id: String, strength: f64) {
        this.with(|player| {
            player.state.with_anim_mut(|anim| anim.act(&id, strength));
        });
    }

    /// Dozes (eyes closed, head down, a slow breath), easing in, until `false` (`setAway`).
    pub fn set_away(this: Instance<Self>, on: bool) {
        this.with(|player| {
            player.state.with_anim_mut(|anim| anim.set_away(on));
        });
    }

    /// Looks toward `x`/`y`, each -1..1 from the canvas centre (y up), instead of following the pointer; `None` goes
    /// back to following it (`lookAt`). Needs the idle motion on.
    pub fn look_at(this: Instance<Self>, x: Option<f64>, y: f64) {
        this.with(|player| {
            player.state.with_anim_mut(|anim| anim.look_at(x, y));
        });
    }

    /// Blinks now (`blink`), with the idle motion on.
    pub fn blink(this: Instance<Self>) {
        this.with(|player| {
            player.state.with_anim_mut(|anim| anim.blink());
        });
    }

    /// Runs the animation (`play`); a paused player draws no frames.
    pub fn play(this: Instance<Self>) {
        this.with(|player| player.state.play());
    }

    /// Stops it where it is (`pause`): the views keep what they last drew.
    pub fn pause(this: Instance<Self>) {
        this.with(|player| player.state.pause());
    }

    /// Whether it is running (`playing`).
    #[getter]
    pub fn playing(&self) -> bool {
        self.state.playing()
    }

    /// What a view fits of a full-body model (`fit`): `"frame"`, `"whole"`, or `"knee"`.
    pub fn set_fit(this: Instance<Self>, fit: FitMode) {
        this.with(|player| {
            if let Some((_, model)) = player.state.model_after(0) {
                model.fit.store(fit.to_u8(), Ordering::Relaxed);
            }
        });
    }

    /// What a view fits of a full-body model (`fit`).
    #[getter]
    pub fn fit(&self) -> FitMode {
        let raw = self
            .state
            .model_after(0)
            .map(|(_, m)| m.fit.load(Ordering::Relaxed))
            .unwrap_or(0);
        FitMode::from_u8(raw)
    }

    /// Whether a pointer currently holds any soft part (`touching`).
    #[getter]
    pub fn touching(&self) -> bool {
        self.state.touching()
    }

    /// Sets camera pan/zoom/head framing (`setView`).
    pub fn set_view(this: Instance<Self>, x: f64, y: f64, zoom: f64, head: bool) {
        this.with(|player| player.state.set_view(x, y, zoom, head));
    }

    /// Current camera framing (`view`).
    #[getter]
    pub fn view(&self) -> ViewConfig {
        let vt = self.state.view_transform();
        ViewConfig { x: vt.x, y: vt.y, zoom: vt.zoom, head: vt.head }
    }

    /// Expressions with localized display labels and optional hotkeys (`"1"`..`"9"`).
    #[getter]
    pub fn expression_items(&self) -> Vec<ExpressionItem> {
        self.state
            .with_anim(|anim| anim.built.def.expressions.iter().map(expression_item).collect())
            .unwrap_or_default()
    }

    /// A point on the canvas (CSS px from its top left) in the model's own px, as the last frame drew it
    /// (`canvasToModel`); empty before a view has drawn.
    pub fn canvas_to_model(&self, x: f64, y: f64) -> Vec<f64> {
        match self.state.canvas_to_model(x, y) {
            Some((x, y)) => vec![x, y],
            None => Vec::new(),
        }
    }

    /// Maps `(x, y)` in CSS px inside a specific view of size `(width, height)` CSS px into model px.
    /// Prefer this over `canvasToModel` whenever multiple views (e.g., main stage + Desktop Pet) share one `Player`.
    pub fn canvas_to_model_in(&self, x: f64, y: f64, width: f64, height: f64) -> Vec<f64> {
        match self.state.canvas_to_model_in(x, y, width, height) {
            Some((x, y)) => vec![x, y],
            None => Vec::new(),
        }
    }

    /// Projected CSS-point rectangles of interactive soft parts (cheeks) inside a view of `(width, height)` CSS px.
    pub fn part_rects_in(&self, width: f64, height: f64) -> Vec<PartHitRect> {
        self.state
            .part_rects_in(width, height)
            .into_iter()
            .map(|(id, kind, x, y, width, height)| PartHitRect { id, kind, x, y, width, height })
            .collect()
    }
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        state::unregister(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_registers_unregisters_and_reports_nothing_after() {
        let player = Player::new();
        let handle = player.id;
        assert!(state::get(handle).is_some());
        assert_eq!(player.stats(), FrameStats::default());
        assert_eq!(FrameStats::of(&state::get(handle).expect("registered")), FrameStats::default());
        drop(player);
        assert!(state::get(handle).is_none());
        assert_eq!(LivLive::stats(f64::from(handle)), FrameStats::default());
    }

    #[test]
    fn handle_id_rejects_nan_negative_and_non_integer() {
        assert_eq!(handle_id(0.0), Some(0));
        assert_eq!(handle_id(42.0), Some(42));
        assert_eq!(handle_id(f64::NAN), None);
        assert_eq!(handle_id(f64::INFINITY), None);
        assert_eq!(handle_id(-1.0), None);
        assert_eq!(handle_id(1.5), None);
        assert_eq!(LivLive::stats(f64::NAN), FrameStats::default());
        assert_eq!(LivLive::stats(-1.0), FrameStats::default());
    }

    #[test]
    fn params_in_applies_and_clamps_directly() {
        let mut p = crate::params::Params::default();
        let patch = ParamsIn {
            angle_x: Some(99.0),
            eye_l_open: Some(-0.5),
            smile: Some(0.8),
            ..Default::default()
        };
        patch.apply(&mut p);
        assert_eq!(p.angle_x, 30.0);
        assert_eq!(p.eye_l_open, 0.0);
        assert_eq!(p.smile, 0.8);
    }

    #[test]
    fn tuning_in_keys_match_anim_set_tuning() {
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/p01.livliv"))
            .expect("bundled p01.livliv");
        let model = load::load_zip(&bytes).expect("load p01");
        let state = state::PlayerState::new();
        state.set_prepared(state::Prepared::new(model));
        let all_set = TuningIn {
            turn: Some(1.0),
            nod: Some(1.0),
            hair: Some(1.0),
            blink: Some(1.0),
            expr: Some(1.0),
            mouth: Some(1.0),
            breath: Some(1.0),
            gaze: Some(1.0),
            hair_front: Some(1.0),
            hair_back: Some(1.0),
            hair_sway: Some(1.0),
            hair_rest: Some(1.0),
            fringe: Some(1.0),
            parts: Some(1.0),
            parts_ear: Some(1.0),
            parts_cheek: Some(1.0),
            parts_mass: Some(1.0),
        };
        let changes = all_set.changes();
        assert_eq!(changes.len(), TUNING_FIELDS.len());
        state
            .with_anim_mut(|anim| anim.set_tuning(&changes))
            .expect("loaded")
            .expect("every TuningIn key must be accepted by Anim::set_tuning");
    }
}
