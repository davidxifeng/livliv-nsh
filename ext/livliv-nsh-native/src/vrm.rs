//! A VRM (the open 3D avatar format: VRoid and others), split into an immutable
//! `Arc<VrmAsset>` (scene rest hierarchy, meshes, skins, materials, textures,
//! expressions, spring rig, framing metrics), per-body mutable `VrmPose` (in
//! `vrm_pose.rs`), and per-view `Frame` (camera/projection/aspect).

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex},
};

use serde_json::Value;

use crate::{
    glb::{self, Glb, Refused},
    math3::{Mat4, Quat, V3},
    pixels::{self, Picture},
    vrm_draw::UploadedAsset,
    vrm_material::{self, Material},
    vrm_mesh::{self, Skin, Surface},
    vrm_meta::{self, Expression, VrmTerms},
    vrm_spring::SpringRig,
};

pub(crate) use crate::vrm_meta::FEELINGS;

/// Canonical humanoid bone count (`VRMHumanBoneList`).
pub(crate) const BONE_COUNT: usize = 55;

/// Allowed orbit camera zoom range, shared across camera setters and framing.
pub(crate) const ZOOM_MIN: f64 = 0.35;
pub(crate) const ZOOM_MAX: f64 = 3.5;

/// Canonical indices into `BONES` for O(1) bone lookup without string scanning.
pub(crate) mod bone {
    use std::ops::RangeInclusive;

    pub const HIPS: usize = 0;
    pub const SPINE: usize = 1;
    pub const CHEST: usize = 2;
    pub const NECK: usize = 4;
    pub const HEAD: usize = 5;
    pub const LEFT_EYE: usize = 6;
    pub const RIGHT_EYE: usize = 7;
    pub const LEFT_UPPER_LEG: usize = 9;
    pub const LEFT_LOWER_LEG: usize = 10;
    pub const LEFT_FOOT: usize = 11;
    pub const RIGHT_UPPER_LEG: usize = 13;
    pub const RIGHT_LOWER_LEG: usize = 14;
    pub const RIGHT_FOOT: usize = 15;
    pub const LEFT_SHOULDER: usize = 17;
    pub const LEFT_UPPER_ARM: usize = 18;
    pub const LEFT_LOWER_ARM: usize = 19;
    pub const RIGHT_SHOULDER: usize = 21;
    pub const RIGHT_UPPER_ARM: usize = 22;
    pub const RIGHT_LOWER_ARM: usize = 23;
    pub const RIGHT_HAND: usize = 24;
    /// Index, middle, ring, and little finger phalanges (3 segments × 4 fingers).
    pub const LEFT_FINGERS: RangeInclusive<usize> = 28..=39;
    pub const RIGHT_FINGERS: RangeInclusive<usize> = 43..=54;
}

/// Default arms-down standing pose in VRM 1.0 Euler radians (shared by `RigPose::reset_to_rest` and `default_rest_sample`).
pub(crate) const REST_ARMS: [(usize, [f64; 3]); 4] = [
    (bone::LEFT_UPPER_ARM, [0.0, 0.0, -1.2]),
    (bone::RIGHT_UPPER_ARM, [0.0, 0.0, 1.2]),
    (bone::LEFT_LOWER_ARM, [0.0, -0.25, 0.0]),
    (bone::RIGHT_LOWER_ARM, [0.0, 0.25, 0.0]),
];

/// The bones a humanoid names (`VRMHumanBoneList`), each with the one it hangs under in the
/// normalized rig (`VRMHumanBoneParentMap`).
pub(crate) const BONES: [(&str, Option<&str>); BONE_COUNT] = [
    ("hips", None),
    ("spine", Some("hips")),
    ("chest", Some("spine")),
    ("upperChest", Some("chest")),
    ("neck", Some("upperChest")),
    ("head", Some("neck")),
    ("leftEye", Some("head")),
    ("rightEye", Some("head")),
    ("jaw", Some("head")),
    ("leftUpperLeg", Some("hips")),
    ("leftLowerLeg", Some("leftUpperLeg")),
    ("leftFoot", Some("leftLowerLeg")),
    ("leftToes", Some("leftFoot")),
    ("rightUpperLeg", Some("hips")),
    ("rightLowerLeg", Some("rightUpperLeg")),
    ("rightFoot", Some("rightLowerLeg")),
    ("rightToes", Some("rightFoot")),
    ("leftShoulder", Some("upperChest")),
    ("leftUpperArm", Some("leftShoulder")),
    ("leftLowerArm", Some("leftUpperArm")),
    ("leftHand", Some("leftLowerArm")),
    ("rightShoulder", Some("upperChest")),
    ("rightUpperArm", Some("rightShoulder")),
    ("rightLowerArm", Some("rightUpperArm")),
    ("rightHand", Some("rightLowerArm")),
    ("leftThumbMetacarpal", Some("leftHand")),
    ("leftThumbProximal", Some("leftThumbMetacarpal")),
    ("leftThumbDistal", Some("leftThumbProximal")),
    ("leftIndexProximal", Some("leftHand")),
    ("leftIndexIntermediate", Some("leftIndexProximal")),
    ("leftIndexDistal", Some("leftIndexIntermediate")),
    ("leftMiddleProximal", Some("leftHand")),
    ("leftMiddleIntermediate", Some("leftMiddleProximal")),
    ("leftMiddleDistal", Some("leftMiddleIntermediate")),
    ("leftRingProximal", Some("leftHand")),
    ("leftRingIntermediate", Some("leftRingProximal")),
    ("leftRingDistal", Some("leftRingIntermediate")),
    ("leftLittleProximal", Some("leftHand")),
    ("leftLittleIntermediate", Some("leftLittleProximal")),
    ("leftLittleDistal", Some("leftLittleIntermediate")),
    ("rightThumbMetacarpal", Some("rightHand")),
    ("rightThumbProximal", Some("rightThumbMetacarpal")),
    ("rightThumbDistal", Some("rightThumbProximal")),
    ("rightIndexProximal", Some("rightHand")),
    ("rightIndexIntermediate", Some("rightIndexProximal")),
    ("rightIndexDistal", Some("rightIndexIntermediate")),
    ("rightMiddleProximal", Some("rightHand")),
    ("rightMiddleIntermediate", Some("rightMiddleProximal")),
    ("rightMiddleDistal", Some("rightMiddleIntermediate")),
    ("rightRingProximal", Some("rightHand")),
    ("rightRingIntermediate", Some("rightRingProximal")),
    ("rightRingDistal", Some("rightRingIntermediate")),
    ("rightLittleProximal", Some("rightHand")),
    ("rightLittleIntermediate", Some("rightLittleProximal")),
    ("rightLittleDistal", Some("rightLittleIntermediate")),
];

/// Resolves a VRM 1.0 humanoid bone name to its canonical index in `BONES`.
pub(crate) fn bone_index(name: &str) -> Option<usize> {
    BONES.iter().position(|(b, _)| *b == name)
}

/// A humanoid without these is no humanoid (`VRMRequiredHumanBoneName`).
pub(crate) const REQUIRED: [&str; 15] = [
    "hips",
    "spine",
    "head",
    "leftUpperLeg",
    "leftLowerLeg",
    "leftFoot",
    "rightUpperLeg",
    "rightLowerLeg",
    "rightFoot",
    "leftUpperArm",
    "leftLowerArm",
    "leftHand",
    "rightUpperArm",
    "rightLowerArm",
    "rightHand",
];

/// Immutable rest-pose description of a scene node, stored on `VrmAsset`.
#[derive(Debug, Clone)]
pub struct NodeRest {
    pub position: V3,
    pub quaternion: Quat,
    pub scale: V3,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    /// World matrix at rest, in the file's own space before posing.
    pub rest: Mat4,
}

impl NodeRest {
    pub(crate) fn own(&self) -> Mat4 {
        Mat4::compose(self.position, self.quaternion, self.scale)
    }
}

/// Per-frame mutable transform state for one scene node, stored on `VrmPose`.
#[derive(Debug, Clone, Copy)]
pub struct NodePose {
    pub position: V3,
    pub quaternion: Quat,
    pub world: Mat4,
}

impl NodePose {
    pub(crate) fn from_rest(rest: &NodeRest) -> Self {
        Self { position: rest.position, quaternion: rest.quaternion, world: rest.rest }
    }

    pub(crate) fn own(&self, scale: V3) -> Mat4 {
        Mat4::compose(self.position, self.quaternion, scale)
    }
}

/// Immutable definition of one normalized humanoid rig bone (`VrmAsset`).
#[derive(Debug, Clone)]
pub struct RigBoneDef {
    /// Raw node index in `VrmAsset::nodes`.
    pub node: usize,
    /// Parent rig bone index in `RigDef::bones` (used by test head/anchor projections).
    #[cfg(test)]
    pub parent: Option<usize>,
    /// Rest offset from parent rig bone in model space (used by test head/anchor projections).
    #[cfg(test)]
    pub position: V3,
    /// Rest world rotation of raw node's parent, and its precomputed inverse.
    pub(crate) under: Quat,
    pub(crate) under_inv: Quat,
    /// Raw node's rest local quaternion.
    pub(crate) given: Quat,
    /// Whether this bone is `hips`.
    pub(crate) is_hips: bool,
}

/// Immutable normalized humanoid rig metadata (`VrmAsset`).
#[derive(Debug, Clone)]
pub struct RigDef {
    pub bones: Vec<RigBoneDef>,
    /// O(1) lookup from canonical `BONES` index (`0..55`) to index in `bones`.
    pub(crate) by_bone: [Option<usize>; BONE_COUNT],
    /// Raw rest local position of the `hips` node.
    pub(crate) hips_given_pos: V3,
    /// Inverse of the `hips` node's parent rest matrix (to convert world delta to local).
    pub(crate) hips_parent_inv: Mat4,
}

impl RigDef {
    fn new(nodes: &[NodeRest], named: &BTreeMap<String, usize>) -> Self {
        let mut bones: Vec<RigBoneDef> = Vec::new();
        let mut by_bone = [None; BONE_COUNT];
        let mut hips_given_pos = V3::ZERO;
        let mut hips_parent_inv = Mat4::IDENTITY;

        for (bidx, (name, above)) in BONES.iter().enumerate() {
            let Some(&node) = named.get(*name) else { continue };
            let is_hips = bidx == bone::HIPS;
            if is_hips {
                hips_given_pos = nodes[node].position;
                hips_parent_inv = nodes[node].parent.map_or(Mat4::IDENTITY, |p| nodes[p].rest.inverse());
            }
            #[cfg(test)]
            let (parent, position) = {
                let rest_pos = nodes[node].rest.position();
                let parent: Option<usize> = std::iter::successors(*above, |p| {
                    BONES.iter().find(|(n, _)| n == p).and_then(|(_, up)| *up)
                })
                .find_map(|p| bone_index(p).and_then(|pi| by_bone[pi]));
                let position = match parent {
                    Some(parent) => rest_pos - nodes[bones[parent].node].rest.position(),
                    None => rest_pos,
                };
                (parent, position)
            };
            #[cfg(not(test))]
            let _ = above;
            let under = nodes[node].parent.map_or(Quat::IDENTITY, |p| nodes[p].rest.decompose().1);
            let rig_idx = bones.len();
            by_bone[bidx] = Some(rig_idx);
            bones.push(RigBoneDef {
                node,
                #[cfg(test)]
                parent,
                #[cfg(test)]
                position,
                under,
                under_inv: under.inverse(),
                given: nodes[node].quaternion,
                is_hips,
            });
        }
        Self { bones, by_bone, hips_given_pos, hips_parent_inv }
    }

    #[inline]
    pub(crate) fn index_of(&self, bone_idx: usize) -> Option<usize> {
        self.by_bone[bone_idx]
    }
}

/// Mutable per-frame rig state (`VrmPose`).
#[derive(Debug, Clone)]
pub struct RigPose {
    pub rotations: Vec<Quat>,
    #[cfg(test)]
    pub worlds: Vec<Mat4>,
    pub hips_offset: V3,
}

impl RigPose {
    pub(crate) fn new(def: &RigDef, flip: f64) -> Self {
        let mut pose = Self {
            rotations: vec![Quat::IDENTITY; def.bones.len()],
            #[cfg(test)]
            worlds: vec![Mat4::IDENTITY; def.bones.len()],
            hips_offset: V3::ZERO,
        };
        pose.reset_to_rest(def, flip);
        pose
    }

    #[inline]
    pub(crate) fn clear_rotations(&mut self) {
        self.rotations.fill(Quat::IDENTITY);
        self.hips_offset = V3::ZERO;
    }

    #[inline]
    pub(crate) fn turn(&mut self, def: &RigDef, bone_idx: usize, x: f64, y: f64, z: f64) {
        if let Some(i) = def.index_of(bone_idx) {
            self.rotations[i] = Quat::from_euler(x, y, z);
        }
    }

    #[inline]
    pub(crate) fn turn_add(&mut self, def: &RigDef, bone_idx: usize, x: f64, y: f64, z: f64) {
        if let Some(i) = def.index_of(bone_idx) {
            self.rotations[i] = self.rotations[i].mul(Quat::from_euler(x, y, z));
        }
    }

    #[inline]
    pub(crate) fn set_rotation(&mut self, def: &RigDef, bone_idx: usize, q: Quat) {
        if let Some(i) = def.index_of(bone_idx) {
            self.rotations[i] = q;
        }
    }

    /// Resets all humanoid bones to identity and restores the default arms-down standing pose.
    pub(crate) fn reset_to_rest(&mut self, def: &RigDef, flip: f64) {
        self.clear_rotations();
        for &(idx, [x, y, z]) in &REST_ARMS {
            self.turn(def, idx, x, y, z * flip);
        }
    }

    /// Applies normalized rig rotations onto raw scene nodes: `Pw⁻¹ · q · Pw · rest`.
    pub(crate) fn apply_to_nodes(&self, def: &RigDef, nodes: &mut [NodePose]) {
        for (i, bone) in def.bones.iter().enumerate() {
            nodes[bone.node].quaternion = bone.under_inv.mul(self.rotations[i].mul(bone.under)).mul(bone.given);
            if bone.is_hips {
                nodes[bone.node].position = def.hips_given_pos + self.hips_offset.direction_through(&def.hips_parent_inv);
            }
        }
    }

    /// Computes normalized rig bone world matrices under `scene` (used for test head/anchor projections).
    #[cfg(test)]
    pub(crate) fn place(&mut self, def: &RigDef, scene: Mat4) {
        for (i, bone) in def.bones.iter().enumerate() {
            let under = bone.parent.map_or(scene, |parent| self.worlds[parent]);
            let pos = if bone.parent.is_none() {
                bone.position + self.hips_offset
            } else {
                bone.position
            };
            self.worlds[i] = under.mul(Mat4::compose(pos, self.rotations[i], V3::new(1.0, 1.0, 1.0)));
        }
    }
}

/// Camera framing preset for `VrmBody`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VrmFit {
    /// Head-to-hips portrait/bust framing (default).
    #[default]
    Bust,
    /// Full standing body from feet to crown (ideal for walking/dancing/jumping).
    Full,
    /// Tight face/shoulders framing.
    Face,
}

/// Orbit camera adjustments around the framed target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrmCamera {
    pub yaw: f64,
    pub pitch: f64,
    pub zoom: f64,
    pub y_offset: f64,
}

impl Default for VrmCamera {
    fn default() -> Self {
        Self { yaw: 0.0, pitch: 0.0, zoom: 1.0, y_offset: 0.0 }
    }
}

/// Cached rest-pose framing metrics (in model units) on `VrmAsset`.
#[derive(Debug, Clone, Copy)]
pub struct FramingMetrics {
    pub hips_y: f64,
    pub head_y: f64,
    pub top_y: f64,
    pub bottom_y: f64,
    pub shoulders: f64,
    tan: f64,
}

impl FramingMetrics {
    /// World height framed for `fit` (independent of canvas aspect ratio).
    pub fn frame_height(&self, fit: VrmFit) -> f64 {
        match fit {
            VrmFit::Bust => (self.top_y - self.hips_y).max(1e-3),
            VrmFit::Full => {
                let span = (self.top_y - self.bottom_y).max(1e-3);
                ((self.top_y + span * 0.04) - (self.bottom_y - span * 0.04)).max(1e-3)
            }
            VrmFit::Face => {
                let torso = (self.head_y - self.hips_y).max(1e-3);
                (torso * 0.95).max(1e-3)
            }
        }
    }

    /// Builds a per-view camera `Frame` for `fit`, orbit `camera`, canvas `aspect`, and optional
    /// root-follow world XZ offset `(wx, wz)`.
    pub fn frame_for(&self, fit: VrmFit, camera: VrmCamera, aspect: f64, follow_root_xz: Option<(f64, f64)>) -> Frame {
        let (height, y, width) = match fit {
            VrmFit::Bust => {
                let h = (self.top_y - self.hips_y).max(1e-3);
                (h, (self.top_y + self.hips_y) / 2.0, (self.shoulders * 1.5).max(h / 2.0))
            }
            VrmFit::Full => {
                let span = (self.top_y - self.bottom_y).max(1e-3);
                let lo = self.bottom_y - span * 0.04;
                let hi = self.top_y + span * 0.04;
                let h = (hi - lo).max(1e-3);
                (h, (hi + lo) / 2.0, (self.shoulders * 2.2).max(h * 0.45))
            }
            VrmFit::Face => {
                let torso = (self.head_y - self.hips_y).max(1e-3);
                let h = (torso * 0.95).max(1e-3);
                (h, self.head_y + torso * 0.14, h * 0.9)
            }
        };
        let dist = (height / 2.0).max(width / 2.0 / aspect) / self.tan;
        let (x_offset, z_offset) = match follow_root_xz {
            Some((wx, wz)) => {
                let eff_dist = dist / camera.zoom.clamp(ZOOM_MIN, ZOOM_MAX);
                let half_w = eff_dist * self.tan * aspect;
                let half_h = eff_dist * self.tan;
                let margin_x = (half_w * 0.42).max(0.15);
                let margin_z = (half_h * 0.45).max(0.20);
                (soft_deadzone(wx, margin_x), soft_deadzone(wz, margin_z))
            }
            None => (0.0, 0.0),
        };
        Frame {
            height,
            y,
            aspect,
            dist,
            tan: self.tan,
            yaw: camera.yaw,
            pitch: camera.pitch,
            zoom: camera.zoom,
            x_offset,
            y_offset: camera.y_offset,
            z_offset,
        }
    }
}

/// Soft deadzone: keeps small motions stationary inside `[-m, m]` and smoothly follows beyond.
#[inline]
fn soft_deadzone(v: f64, m: f64) -> f64 {
    if v > m {
        v - m
    } else if v < -m {
        v + m
    } else {
        0.0
    }
}

/// Per-view camera parameters and projection frustum (20° vertical FoV).
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub height: f64,
    pub y: f64,
    pub aspect: f64,
    pub dist: f64,
    pub(crate) tan: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub zoom: f64,
    pub x_offset: f64,
    pub y_offset: f64,
    pub z_offset: f64,
}

impl Frame {
    /// View and projection matrices for this view's camera and frustum.
    pub(crate) fn camera(&self) -> (Mat4, Mat4) {
        let near = self.height / 100.0;
        let top = near * self.tan;
        let width = self.aspect * 2.0 * top;
        let projection = Mat4::perspective(-0.5 * width, -0.5 * width + width, top, top - 2.0 * top, near, self.height * 100.0);
        let pivot_y = self.y + self.y_offset * self.height * 0.5;
        let dist = self.dist / self.zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        let rot = Mat4::compose(
            V3::ZERO,
            Quat::from_euler(self.pitch.to_radians(), -self.yaw.to_radians(), 0.0),
            V3::new(1.0, 1.0, 1.0),
        );
        let view = Mat4::translation(V3::new(0.0, 0.0, -dist))
            .mul(rot)
            .mul(Mat4::translation(V3::new(-self.x_offset, -pivot_y, -self.z_offset)));
        (view, projection)
    }

    /// A world point projected onto normalized canvas coordinates `[0, 1]` from top-left.
    #[cfg(test)]
    pub(crate) fn project(&self, p: V3) -> (f64, f64) {
        let (view, projection) = self.camera();
        let c = p.through(&view).through(&projection);
        (0.5 * c.x() + 0.5, 0.5 - 0.5 * c.y())
    }
}

/// One primitive of a mesh on a node of the scene.
#[derive(Debug, Clone)]
pub struct Drawable {
    pub node: usize,
    pub mesh: usize,
    pub primitive: usize,
}

/// Precomputed category flags for an expression definition.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExprFlags {
    pub is_blink: bool,
    pub is_look: bool,
    pub is_mouth: bool,
}

/// Pre-indexed expression slots for zero-allocation per-frame evaluation.
#[derive(Debug, Clone)]
pub(crate) struct ExprSlots {
    pub by_name: HashMap<String, usize>,
    pub flags: Vec<ExprFlags>,
    pub blink: Option<usize>,
    pub blink_left: Option<usize>,
    pub blink_right: Option<usize>,
    pub aa: Option<usize>,
    pub ee: Option<usize>,
    pub ih: Option<usize>,
    pub ou: Option<usize>,
    pub oh: Option<usize>,
    pub happy: Option<usize>,
    pub neutral: Option<usize>,
    pub look_up: Option<usize>,
    pub look_down: Option<usize>,
    pub look_left: Option<usize>,
    pub look_right: Option<usize>,
    /// Non-happy, non-custom preset feelings `(feeling_id, expr_def_idx)`.
    pub feelings: Vec<(&'static str, usize)>,
    /// Custom expressions `(public_id, file_name, expr_def_idx)`.
    pub custom: Vec<(String, String, usize)>,
}

impl ExprSlots {
    fn build(expr_defs: &[Expression], custom: &[(String, String)]) -> Self {
        let mut by_name = HashMap::with_capacity(expr_defs.len());
        let mut flags = Vec::with_capacity(expr_defs.len());
        for (i, e) in expr_defs.iter().enumerate() {
            by_name.insert(e.id.clone(), i);
            let s = e.id.as_str();
            flags.push(ExprFlags {
                is_blink: matches!(s, "blink" | "blinkLeft" | "blinkRight"),
                is_look: matches!(s, "lookLeft" | "lookRight" | "lookUp" | "lookDown"),
                is_mouth: matches!(s, "aa" | "ee" | "ih" | "oh" | "ou"),
            });
        }
        let get = |name: &str| by_name.get(name).copied();
        let feelings = FEELINGS
            .iter()
            .filter(|(feeling, _)| *feeling != "happy" && !custom.iter().any(|(id, _)| id == *feeling))
            .filter_map(|(feeling, _)| get(feeling).map(|idx| (*feeling, idx)))
            .collect();
        let custom_slots = custom
            .iter()
            .filter_map(|(id, name)| get(name).map(|idx| (id.clone(), name.clone(), idx)))
            .collect();
        Self {
            blink: get("blink"),
            blink_left: get("blinkLeft"),
            blink_right: get("blinkRight"),
            aa: get("aa"),
            ee: get("ee"),
            ih: get("ih"),
            ou: get("ou"),
            oh: get("oh"),
            happy: get("happy"),
            neutral: get("neutral"),
            look_up: get("lookUp"),
            look_down: get("lookDown"),
            look_left: get("lookLeft"),
            look_right: get("lookRight"),
            feelings,
            custom: custom_slots,
            by_name,
            flags,
        }
    }
}

/// Immutable loaded VRM asset, shareable across views via `Arc<VrmAsset>`.
pub struct VrmAsset {
    pub name: String,
    /// Public expression catalog exposed to JS/UI.
    pub expressions: Vec<Expression>,
    pub terms: Option<VrmTerms>,
    /// Scene nodes at rest.
    pub nodes: Vec<NodeRest>,
    /// Scene nodes in parent-before-child traversal order, paired with their in-scene parent (if any).
    pub in_scene: Vec<(usize, Option<usize>)>,
    /// Scene geometry, skins, and materials (every `surface.material` is valid `< materials.len()`).
    pub surfaces: Vec<Surface>,
    pub skins: Vec<Skin>,
    pub materials: Vec<Material>,
    /// Decoded RGBA images; cleared after uploading to a shared GPU cache to reclaim CPU RAM.
    pub(crate) pictures: Mutex<Vec<Option<Picture>>>,
    /// Cached shared GPU upload (`UploadedAsset`) keyed by `VrmGpu::id()`.
    pub(crate) gpu_cache: Mutex<Option<(u64, Arc<UploadedAsset>)>>,
    /// Normalized humanoid rig definition.
    pub rig: RigDef,
    /// VRM 0.x stands facing `-Z` and is rotated 180° around Y: X/Z rotations flip sign (`-1.0`).
    pub flip: f64,
    /// Whether the avatar has only a unified `blink` expression (not separate left/right).
    pub blink_both: bool,
    /// Every expression name declared by the file.
    pub has: BTreeSet<String>,
    /// Rest-pose framing metrics for `Bust`, `Full`, and `Face` presets.
    pub framing: FramingMetrics,
    /// Whether lookAt is driven by eye bones (`Some(true)`) or expressions (`Some(false)` / `None`).
    pub look_bones: Option<bool>,
    /// Four lookAt range maps `(input_max, output_scale)`: inner, outer, down, up.
    pub look_map: [[f64; 2]; 4],
    /// All expression definitions with morph target binds and override rules.
    pub expr_defs: Vec<Expression>,
    pub(crate) expr_slots: ExprSlots,
    /// Precomputed spring bone rig and topological schedule.
    pub springs: SpringRig,
}

impl VrmAsset {
    /// Parses and validates a `.vrm`/`.glb` file into an immutable `Arc<VrmAsset>`.
    pub fn load(files: &[(String, Vec<u8>)]) -> Result<Arc<VrmAsset>, Refused> {
        let (file, bytes) = files
            .iter()
            .find(|(name, _)| name.rsplit('.').next().is_some_and(|ext| ext.eq_ignore_ascii_case("vrm") || ext.eq_ignore_ascii_case("glb")))
            .ok_or_else(|| Refused { code: "missing-file", message: "LivLiv: no .vrm file among the files".into() })?;
        let glb = glb::check_glb(bytes, file)?;
        let v1 = glb.at("/extensions/VRMC_vrm").cloned();
        let v0 = glb.at("/extensions/VRM").cloned();
        let v1_known = v1.as_ref().is_some_and(|v| {
            glb.list("extensionsUsed").iter().any(|used| used.as_str() == Some("VRMC_vrm"))
                && matches!(v.get("specVersion").and_then(Value::as_str), Some("1.0") | Some("1.0-beta"))
        });
        let meta = match (&v1, v1_known) {
            (Some(v1), true) => vrm_meta::meta_v1(v1).or_else(|| v0.as_ref().and_then(vrm_meta::meta_v0)),
            _ => v0.as_ref().and_then(vrm_meta::meta_v0),
        };
        if let Some(v1) = v1.as_ref().filter(|_| v1_known)
            && v1.get("meta").is_some()
        {
            vrm_meta::license_taken(v1, file)?;
        }
        let mut humanoid = None;
        if let Some(v1) = v1.as_ref().filter(|_| v1_known) {
            humanoid = vrm_meta::humanoid_v1(&glb, v1, file)?;
        }
        if humanoid.is_none()
            && let Some(v0) = &v0
        {
            humanoid = vrm_meta::humanoid_v0(&glb, v0, file)?;
        }
        if meta.is_none() || humanoid.is_none() {
            return Err(vrm_meta::no_vrm(file, v1.as_ref(), v0.as_ref()));
        }
        let (meta, humanoid) = (meta.expect("checked"), humanoid.expect("checked"));
        Self::stand(glb, &humanoid, meta, file, v1_known.then_some(v1.as_ref()).flatten())
    }

    /// Stands the validated GLB up: builds rest scene hierarchy, geometry, materials, decoded
    /// textures, normalized rig, framing metrics, expressions, and spring bone rig.
    fn stand(glb: Glb, named: &BTreeMap<String, usize>, meta: Value, file: &str, v1: Option<&Value>) -> Result<Arc<VrmAsset>, Refused> {
        let mut nodes = read_nodes(&glb);
        let in_scene_ids = scene_nodes(&glb, &mut nodes);
        let mut in_scene_set = vec![false; nodes.len()];
        for &n in &in_scene_ids {
            in_scene_set[n] = true;
        }
        let in_scene: Vec<(usize, Option<usize>)> = in_scene_ids
            .iter()
            .map(|&n| (n, nodes[n].parent.filter(|&p| in_scene_set[p])))
            .collect();

        // Collect drawable mesh primitives in the scene.
        let mut drawables = Vec::new();
        for &n in &in_scene_ids {
            if let Some(mesh) = nodes[n].mesh {
                for (primitive, def) in primitives(&glb, mesh).iter().enumerate() {
                    if matches!(def.get("mode").and_then(Value::as_u64), None | Some(4..=6)) {
                        drawables.push(Drawable { node: n, mesh, primitive });
                    }
                }
            }
        }
        if drawables.is_empty() {
            return Err(Refused::new("invalid", file, "has a skeleton but no mesh, so there is nothing to draw (export the armature together with its meshes)"));
        }

        let unreadable = |why: String| Refused::new("not-a-model", file, format!("is not a VRM this player can read ({})", why.chars().take(300).collect::<String>()));
        let mut materials = vrm_material::Material::read(&glb);
        let (surfaces, skins, needs_default) = vrm_mesh::build(&glb, &nodes, &drawables, materials.len()).map_err(unreadable)?;
        if needs_default {
            materials.push(vrm_material::Material::gltf(&glb, &Value::Object(Default::default())));
        }

        let mut pictures: Vec<Option<Picture>> = (0..glb.list("images").len()).map(|_| None).collect();
        for material in &materials {
            for texture in material.textures() {
                let slot = pictures
                    .get_mut(texture.image)
                    .ok_or_else(|| unreadable(format!("a texture shows picture {}, which the file has not", texture.image)))?;
                if slot.is_none() {
                    let bytes = glb
                        .picture(texture.image)
                        .ok_or_else(|| unreadable(format!("picture {} is not held in the file", texture.image)))?;
                    *slot = Some(pixels::straight(&bytes).map_err(unreadable)?);
                }
            }
        }

        let rig = RigDef::new(&nodes, named);
        let flip = if meta.get("metaVersion").and_then(Value::as_str) == Some("0") { -1.0 } else { 1.0 };

        let stands = |bidx: usize| rig.index_of(bidx).map(|i| nodes[rig.bones[i].node].rest.position());
        let (head, hips) = (stands(bone::HEAD).expect("required"), stands(bone::HIPS).expect("required"));
        let torso = (head.y() - hips.y()).max(1e-3);
        let (bottom_bound, crown) = vertical_bounds(&glb, &nodes, &in_scene_ids);
        let top_y = (head.y() + torso / 3.0).max((crown + torso / 20.0).min(head.y() + torso));
        let bottom_y = if bottom_bound.is_finite() { bottom_bound } else { 0.0 };
        let shoulders = stands(bone::LEFT_UPPER_ARM)
            .zip(stands(bone::RIGHT_UPPER_ARM))
            .map_or(0.0, |(l, r)| l.distance(r));
        let framing = FramingMetrics {
            hips_y: hips.y(),
            head_y: head.y(),
            top_y,
            bottom_y,
            shoulders,
            tan: (20.0 * (std::f64::consts::PI / 180.0) / 2.0).tan(),
        };

        let names = vrm_meta::expression_names(&glb, v1);
        let has: BTreeSet<String> = names.into_iter().collect();
        let (expressions, custom) = vrm_meta::expressions(&has);
        let expr_defs = vrm_meta::read_expressions(&glb, v1, &surfaces);
        let expr_slots = ExprSlots::build(&expr_defs, &custom);
        let look_bones = vrm_meta::look_bones(&glb, v1);
        let look_map = vrm_meta::look_map(&glb, v1);

        let given = ["name", "title"]
            .iter()
            .find_map(|key| meta.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty()));
        let lower = file.to_ascii_lowercase();
        let stem = if lower.ends_with(".vrm") || lower.ends_with(".glb") { &file[..file.len() - 4] } else { file };
        let name = match given {
            Some(given) if given.trim() != "undefined" => given.trim(),
            _ => stem,
        };
        let terms = vrm_meta::terms(&meta);
        let springs = SpringRig::load(&glb, &nodes, &in_scene_ids, flip);

        Ok(Arc::new(VrmAsset {
            name: name.chars().take(200).collect(),
            expressions,
            terms,
            nodes,
            in_scene,
            surfaces,
            skins,
            materials,
            pictures: Mutex::new(pictures),
            gpu_cache: Mutex::new(None),
            rig,
            flip,
            blink_both: has.contains("blink") && !(has.contains("blinkLeft") && has.contains("blinkRight")),
            has,
            framing,
            look_bones,
            look_map,
            expr_defs,
            expr_slots,
            springs,
        }))
    }

    /// Whether `id` is a known expression on this avatar (matching either raw file names or UI catalog ids).
    pub fn supports_expression(&self, id: &str) -> bool {
        self.has.contains(id) || self.expressions.iter().any(|e| e.id == id)
    }
}

/// Convenience pair of an immutable `Arc<VrmAsset>` and its mutable `VrmPose` (used by tests).
#[cfg(test)]
pub struct Vrm {
    pub asset: Arc<VrmAsset>,
    pub pose: crate::vrm_pose::VrmPose,
}

#[cfg(test)]
impl Vrm {
    pub fn load(files: &[(String, Vec<u8>)]) -> Result<Self, Refused> {
        let asset = VrmAsset::load(files)?;
        let pose = crate::vrm_pose::VrmPose::new(&asset);
        Ok(Self { asset, pose })
    }
}

/// A list of numbers out of the JSON: `n` of them, or none.
pub(crate) fn array(value: Option<&Value>, n: usize) -> Option<Vec<f64>> {
    let list = value?.as_array()?;
    (list.len() >= n).then(|| list.iter().take(n).map(|v| v.as_f64().unwrap_or(f64::NAN)).collect())
}

/// The primitives of a mesh.
pub(crate) fn primitives(glb: &Glb, mesh: usize) -> &[Value] {
    glb.list("meshes").get(mesh).and_then(|m| m.get("primitives")).and_then(Value::as_array).map_or(&[][..], Vec::as_slice)
}

/// A point out of the JSON (array `[x, y, z]` or VRM 0.x `{x, y, z}` object), or `at` where it is not given.
pub(crate) fn vector(value: Option<&Value>, at: [f64; 3]) -> V3 {
    if let Some(v) = array(value, 3) {
        return V3([v[0], v[1], v[2]]);
    }
    if let Some(obj) = value.and_then(Value::as_object) {
        let x = obj.get("x").and_then(Value::as_f64).unwrap_or(at[0]);
        let y = obj.get("y").and_then(Value::as_f64).unwrap_or(at[1]);
        let z = obj.get("z").and_then(Value::as_f64).unwrap_or(at[2]);
        return V3([x, y, z]);
    }
    V3(at)
}

/// Parses glTF scene nodes into `NodeRest`, validating every child, mesh, and skin index at load time.
pub(crate) fn read_nodes(glb: &Glb) -> Vec<NodeRest> {
    let defs = glb.list("nodes");
    let mesh_count = glb.list("meshes").len();
    let skin_count = glb.list("skins").len();
    let mut nodes: Vec<NodeRest> = Vec::with_capacity(defs.len());
    for def in defs {
        let (position, quaternion, scale) = match array(def.get("matrix"), 16) {
            Some(m) => {
                let mut elements = [0.0; 16];
                elements.copy_from_slice(&m);
                Mat4(elements).decompose()
            }
            None => (
                vector(def.get("translation"), [0.0; 3]),
                array(def.get("rotation"), 4).map_or(Quat::IDENTITY, |q| Quat([q[0], q[1], q[2], q[3]])),
                vector(def.get("scale"), [1.0; 3]),
            ),
        };
        nodes.push(NodeRest {
            position,
            quaternion,
            scale,
            parent: None,
            children: Vec::new(),
            mesh: def
                .get("mesh")
                .and_then(Value::as_u64)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i < mesh_count),
            skin: def
                .get("skin")
                .and_then(Value::as_u64)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i < skin_count),
            rest: Mat4::IDENTITY,
        });
    }
    for (i, def) in defs.iter().enumerate() {
        for child in def.get("children").and_then(Value::as_array).into_iter().flatten() {
            if let Some(child) = child.as_u64().and_then(|c| usize::try_from(c).ok()).filter(|&c| c < nodes.len() && c != i) {
                nodes[child].parent = Some(i);
                nodes[i].children.push(child);
            }
        }
    }
    nodes
}

/// The nodes of the scene the file shows, parents before children, each stood at rest under its parent.
fn scene_nodes(glb: &Glb, nodes: &mut [NodeRest]) -> Vec<usize> {
    let scene = glb.at("/scene").and_then(Value::as_f64).unwrap_or(0.0) as usize;
    let roots: Vec<usize> = glb
        .list("scenes")
        .get(scene)
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_u64().and_then(|n| usize::try_from(n).ok()))
        .filter(|&n| n < nodes.len())
        .collect();
    fn visit(n: usize, under: Mat4, nodes: &mut [NodeRest], seen: &mut [bool], out: &mut Vec<usize>) {
        if seen[n] {
            return;
        }
        seen[n] = true;
        nodes[n].rest = under.mul(nodes[n].own());
        out.push(n);
        for i in 0..nodes[n].children.len() {
            let child = nodes[n].children[i];
            visit(child, nodes[n].rest, nodes, seen, out);
        }
    }
    let mut seen = vec![false; nodes.len()];
    let mut out = Vec::new();
    for root in roots {
        visit(root, Mat4::IDENTITY, nodes, &mut seen, &mut out);
    }
    out
}

/// The bottom and top Y bounds of the model at rest, in the file's own space:
/// every mesh's corners through where it stands; a skinned one's through its bones.
fn vertical_bounds(glb: &Glb, nodes: &[NodeRest], in_scene: &[usize]) -> (f64, f64) {
    let (mut bottom, mut top) = (f64::INFINITY, f64::NEG_INFINITY);
    for &n in in_scene {
        let Some(mesh) = nodes[n].mesh else { continue };
        for primitive in primitives(glb, mesh) {
            let accessor = |name: &str| primitive.pointer(name).and_then(Value::as_u64).and_then(|i| glb.accessor(i as usize).ok());
            let Some(positions) = accessor("/attributes/POSITION") else { continue };
            let count = positions.count();
            let positions = positions.floats();
            let max_verts = count.min(positions.len() / 3);
            let used: Vec<usize> = accessor("/indices").map_or_else(
                || (0..max_verts).collect(),
                |a| a.ints().into_iter().map(|i| i as usize).filter(|&i| i < max_verts).collect(),
            );
            let skin = nodes[n].skin.and_then(|s| skinning(glb, nodes, s));
            let (joints, weights) = match (&skin, accessor("/attributes/JOINTS_0"), accessor("/attributes/WEIGHTS_0")) {
                (Some(_), Some(j), Some(w)) => (Some(j.ints()), Some(w.floats())),
                _ => (None, None),
            };
            for i in used {
                let point = V3::new(positions[i * 3] as f64, positions[i * 3 + 1] as f64, positions[i * 3 + 2] as f64);
                let world = match (&skin, &joints, &weights) {
                    (Some(skin), Some(joints), Some(weights)) if i * 4 + 3 < joints.len() && i * 4 + 3 < weights.len() => {
                        (0..4).fold(V3::ZERO, |sum, k| {
                            let weight = weights[i * 4 + k];
                            match skin.get(joints[i * 4 + k] as usize) {
                                Some(bone) if weight != 0.0 => sum + point.through(bone).scale(weight as f64),
                                _ => sum,
                            }
                        })
                    }
                    _ => point,
                };
                let y = world.through(&nodes[n].rest).y();
                bottom = bottom.min(y);
                top = top.max(y);
            }
        }
    }
    (bottom, top)
}

/// A skin at rest: for each of its joints, where the joint stands times its inverse bind matrix.
fn skinning(glb: &Glb, nodes: &[NodeRest], skin: usize) -> Option<Vec<Mat4>> {
    let skin = glb.list("skins").get(skin)?;
    let binds: Vec<[f32; 16]> = skin
        .get("inverseBindMatrices")
        .and_then(Value::as_u64)
        .and_then(|i| glb.accessor(i as usize).ok())
        .map_or_else(Vec::new, |a| a.mat4s());
    let mats = skin
        .get("joints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, joint)| {
            let inverse = binds.get(i).map_or(Mat4::IDENTITY, |m| Mat4(m.map(f64::from)));
            joint
                .as_u64()
                .and_then(|j| usize::try_from(j).ok())
                .filter(|&j| j < nodes.len())
                .map_or(inverse, |j| nodes[j].rest.mul(inverse))
        })
        .collect();
    Some(mats)
}
