//! Standard `.vrma` (`VRMC_vrm_animation`) GLB parser and normalized-rig retargeter:
//! rotations for all 55 humanoid bones, height-scaled hips translation, expression tracks,
//! and head-local lookAt tracks.

use std::collections::{BTreeMap, HashMap};

use nsh_core::prelude::*;
use serde_json::Value;

use crate::{
    glb::{self, Refused},
    math3::{Mat4, Quat, V3},
    vrm::{BONE_COUNT, NodeRest, bone, bone_index, read_nodes},
    vrm_anim::MotionSample,
};

/// Metadata for a loaded `.vrma` (`VRMC_vrm_animation`) clip.
#[derive(Debug, Clone, Default, PartialEq, JsObject)]
pub struct VrmMotionInfo {
    pub id: String,
    pub name: String,
    pub duration: f64,
    pub tracks: u32,
    pub has_hips_translation: bool,
    pub has_look_at: bool,
    pub expressions: Vec<String>,
}

/// Interpolation mode of a glTF animation sampler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interp {
    Linear,
    Step,
    CubicSpline,
}

#[derive(Debug, Clone)]
struct QuatTrack {
    times: Vec<f64>,
    values: Vec<Quat>,
    interp: Interp,
    /// Animation node's parent rest world rotation `R_parent_world`.
    parent_rest: Quat,
    /// Inverse of animation node's own rest world rotation `R_world^-1`.
    world_rest_inv: Quat,
}

impl QuatTrack {
    fn sample(&self, t: f64) -> Quat {
        let local = sample_quat(&self.times, &self.values, self.interp, t);
        // Official VRMC_vrm_animation retargeting: q_norm = R_parent_world * q_local * R_world^-1.
        self.parent_rest.mul(local).mul(self.world_rest_inv).normalized()
    }
}

#[derive(Debug, Clone)]
struct Vec3Track {
    times: Vec<f64>,
    values: Vec<V3>,
    interp: Interp,
}

impl Vec3Track {
    fn sample(&self, t: f64) -> V3 {
        sample_vec3(&self.times, &self.values, self.interp, t)
    }
}

/// Parsed `.vrma` (`VRMC_vrm_animation`) animation clip ready to retarget onto any VRM 0.x or 1.0 avatar.
#[derive(Debug, Clone)]
pub struct VrmaClip {
    pub name: String,
    pub duration: f64,
    bone_rotations: Vec<(usize, QuatTrack)>,
    hips_translation: Option<Vec3Track>,
    /// Rest local translation of the animation's hips node.
    hips_rest_local: V3,
    /// Rest world Y of the animation's hips node (used to scale hips translation to target avatar height).
    hips_rest_world_y: f64,
    /// Rest world rotation of the hips node's parent (transforms hips local translation delta to world).
    hips_parent_world_rot: Quat,
    /// Rest world scale of the hips node's parent.
    hips_parent_world_scale: V3,
    /// Expression tracks (`translation.x` of expression nodes -> weight 0..1).
    expressions: Vec<(String, Vec3Track)>,
    /// Optional `VRMC_vrm_animation.lookAt` rotation track.
    look_at: Option<QuatTrack>,
}

impl VrmaClip {
    /// Parses a binary `.vrma` (glTF 2.0 GLB containing `VRMC_vrm_animation`).
    pub fn load(bytes: &[u8], file_name: &str) -> Result<Self, Refused> {
        let glb = glb::check_glb(bytes, file_name)?;
        let Some(ext) = glb.at("/extensions/VRMC_vrm_animation") else {
            return Err(Refused::new(
                "not-a-model",
                file_name,
                "is not a .vrma animation (missing VRMC_vrm_animation extension)",
            ));
        };
        let nodes = read_nodes(&glb);
        let (world_mats, parent_world_mats) = compute_world_rest(&nodes);

        // Map animation node index -> canonical VRM 1.0 bone index.
        let mut node_to_bone: HashMap<usize, usize> = HashMap::new();
        let mut hips_node: Option<usize> = None;
        if let Some(human_bones) = ext.pointer("/humanoid/humanBones").and_then(Value::as_object) {
            for (bone_name, def) in human_bones {
                let Some(bidx) = bone_index(bone_name) else { continue };
                let Some(node_idx) = def
                    .get("node")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&n| n < nodes.len())
                else {
                    continue;
                };
                node_to_bone.insert(node_idx, bidx);
                if bidx == bone::HIPS {
                    hips_node = Some(node_idx);
                }
            }
        }

        // Map animation node index -> expression name (`preset` and `custom`).
        let mut node_to_expr: HashMap<usize, String> = HashMap::new();
        for kind in ["preset", "custom"] {
            if let Some(map) = ext.pointer(&format!("/expressions/{kind}")).and_then(Value::as_object) {
                for (expr_name, def) in map {
                    if let Some(node_idx) = def
                        .get("node")
                        .and_then(Value::as_u64)
                        .and_then(|n| usize::try_from(n).ok())
                        .filter(|&n| n < nodes.len())
                    {
                        node_to_expr.insert(node_idx, expr_name.clone());
                    }
                }
            }
        }
        let look_at_node = ext
            .pointer("/lookAt/node")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < nodes.len());

        let animations = glb.list("animations");
        let Some(anim) = animations.first() else {
            return Err(Refused::new("invalid", file_name, "has no animation tracks"));
        };
        let clip_name = derive_clip_name(file_name, anim.get("name").and_then(Value::as_str));

        let samplers = anim.get("samplers").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let channels = anim.get("channels").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);

        let mut bone_rotations_map: BTreeMap<usize, QuatTrack> = BTreeMap::new();
        let mut hips_translation: Option<Vec3Track> = None;
        let mut expressions_map: BTreeMap<String, Vec3Track> = BTreeMap::new();
        let mut look_at: Option<QuatTrack> = None;
        let mut duration = 0.0f64;

        for channel in channels {
            let Some(sampler_idx) = channel.get("sampler").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()) else {
                continue;
            };
            let Some(sampler) = samplers.get(sampler_idx) else { continue };
            let Some(target) = channel.get("target") else { continue };
            let Some(node_idx) = target
                .get("node")
                .and_then(Value::as_u64)
                .and_then(|i| usize::try_from(i).ok())
                .filter(|&i| i < nodes.len())
            else {
                continue;
            };
            let Some(path) = target.get("path").and_then(Value::as_str) else { continue };
            let Some(in_acc) = sampler.get("input").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()) else {
                continue;
            };
            let Some(out_acc) = sampler.get("output").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()) else {
                continue;
            };
            let interp = match sampler.get("interpolation").and_then(Value::as_str) {
                Some("STEP") => Interp::Step,
                Some("CUBICSPLINE") => Interp::CubicSpline,
                _ => Interp::Linear,
            };

            let times: Vec<f64> = glb.accessor(in_acc)?.floats().into_iter().map(f64::from).collect();
            if times.is_empty() {
                continue;
            }
            if let Some(&last) = times.last() {
                duration = duration.max(last);
            }
            let floats = glb.accessor(out_acc)?.floats();

            match path {
                "rotation" => {
                    let values: Vec<Quat> = floats
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| Quat([c[0] as f64, c[1] as f64, c[2] as f64, c[3] as f64]).normalized())
                        .collect();
                    let expected = if interp == Interp::CubicSpline { times.len() * 3 } else { times.len() };
                    if values.len() < expected || values.is_empty() {
                        continue;
                    }
                    let parent_rest = parent_world_mats[node_idx].decompose().1.normalized();
                    let world_rest_inv = world_mats[node_idx].decompose().1.normalized().inverse();
                    let track = QuatTrack { times, values, interp, parent_rest, world_rest_inv };
                    if let Some(&bidx) = node_to_bone.get(&node_idx) {
                        bone_rotations_map.insert(bidx, track);
                    } else if look_at_node == Some(node_idx) {
                        look_at = Some(track);
                    }
                }
                "translation" => {
                    let values: Vec<V3> = floats
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|c| V3::new(c[0] as f64, c[1] as f64, c[2] as f64))
                        .collect();
                    let expected = if interp == Interp::CubicSpline { times.len() * 3 } else { times.len() };
                    if values.len() < expected || values.is_empty() {
                        continue;
                    }
                    if hips_node == Some(node_idx) {
                        hips_translation = Some(Vec3Track { times, values, interp });
                    } else if let Some(expr_name) = node_to_expr.get(&node_idx) {
                        expressions_map.insert(expr_name.clone(), Vec3Track { times, values, interp });
                    }
                }
                _ => {}
            }
        }

        if bone_rotations_map.is_empty() && hips_translation.is_none() && expressions_map.is_empty() && look_at.is_none() {
            return Err(Refused::new(
                "invalid",
                file_name,
                "contains no usable humanoid bone, lookAt, or expression animation tracks",
            ));
        }

        let (hips_rest_local, hips_rest_world_y, hips_parent_world_rot, hips_parent_world_scale) = match hips_node {
            Some(idx) => {
                let (_, p_rot, p_scale) = parent_world_mats[idx].decompose();
                (
                    nodes[idx].position,
                    world_mats[idx].position().y().abs(),
                    p_rot.normalized(),
                    p_scale,
                )
            }
            None => (V3::new(0.0, 1.0, 0.0), 1.0, Quat::IDENTITY, V3::new(1.0, 1.0, 1.0)),
        };

        Ok(Self {
            name: clip_name,
            duration: duration.max(1e-3),
            bone_rotations: bone_rotations_map.into_iter().collect(),
            hips_translation,
            hips_rest_local,
            hips_rest_world_y,
            hips_parent_world_rot,
            hips_parent_world_scale,
            expressions: expressions_map.into_iter().collect(),
            look_at,
        })
    }

    pub fn info(&self, id: String) -> VrmMotionInfo {
        VrmMotionInfo {
            id,
            name: self.name.clone(),
            duration: self.duration,
            tracks: self.bone_rotations.len() as u32
                + u32::from(self.hips_translation.is_some())
                + u32::from(self.look_at.is_some()),
            has_hips_translation: self.hips_translation.is_some(),
            has_look_at: self.look_at.is_some(),
            expressions: self.expressions.iter().map(|(k, _)| k.clone()).collect(),
        }
    }

    /// Evaluates the clip at time `t` (seconds), scaling hips translation to `target_hips_y`.
    pub fn sample(&self, t: f64, target_hips_y: f64) -> MotionSample {
        let mut bones = [None; BONE_COUNT];
        for (bidx, track) in &self.bone_rotations {
            bones[*bidx] = Some(track.sample(t));
        }
        let hips_offset = if let Some(track) = &self.hips_translation {
            let local_delta = track.sample(t) - self.hips_rest_local;
            let world_delta = local_delta
                .mul_components(self.hips_parent_world_scale)
                .rotated(self.hips_parent_world_rot);
            let scale = if self.hips_rest_world_y > 1e-4 && target_hips_y > 1e-4 {
                (target_hips_y / self.hips_rest_world_y).clamp(0.2, 5.0)
            } else {
                1.0
            };
            world_delta.scale(scale)
        } else {
            V3::ZERO
        };
        let mut expressions = BTreeMap::new();
        for (name, track) in &self.expressions {
            expressions.insert(name.clone(), track.sample(t).x().clamp(0.0, 1.0));
        }
        let look_at = self.look_at.as_ref().map(|track| {
            let q = track.sample(t);
            let dir = V3::Z.rotated(q).normalized();
            let yaw = dir.x().atan2(dir.z()).to_degrees();
            let pitch = (-dir.y()).atan2(dir.x().hypot(dir.z())).to_degrees();
            (yaw, pitch)
        });
        MotionSample {
            bones,
            hips_offset,
            expressions,
            look_at,
            follow_root: false,
        }
    }
}

pub(crate) fn slugify_clip_id(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if (ch == '-' || ch == '_' || ch == ' ') && !out.is_empty() && !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { "clip".to_string() } else { trimmed }
}

fn derive_clip_name(file_name: &str, anim_name: Option<&str>) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let lower = base.to_ascii_lowercase();
    let stem = if lower.ends_with(".vrma") {
        &base[..base.len() - 5]
    } else if lower.ends_with(".glb") {
        &base[..base.len() - 4]
    } else {
        base
    };
    let clean_stem = if let Some((prefix, suffix)) = stem.rsplit_once('-')
        && !prefix.is_empty()
        && suffix.len() == 8
        && suffix.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && suffix.bytes().any(|b| b.is_ascii_digit())
    {
        prefix
    } else {
        stem
    };

    if let Some(raw) = anim_name.map(str::trim).filter(|s| !s.is_empty()) {
        let low = raw.to_ascii_lowercase();
        let is_generic = matches!(
            low.as_str(),
            "clip"
                | "animation"
                | "anim"
                | "action"
                | "take 001"
                | "take001"
                | "default"
                | "scene"
                | "mixamo.com"
                | "armatureaction"
                | "unnamed"
        );
        if !is_generic {
            return raw.to_string();
        }
    }
    if clean_stem.is_empty() {
        "motion".to_string()
    } else {
        clean_stem.to_string()
    }
}

fn compute_world_rest(nodes: &[NodeRest]) -> (Vec<Mat4>, Vec<Mat4>) {
    let mut world = vec![Mat4::IDENTITY; nodes.len()];
    let mut parent_world = vec![Mat4::IDENTITY; nodes.len()];
    let mut visited = vec![false; nodes.len()];
    fn dfs(i: usize, under: Mat4, nodes: &[NodeRest], world: &mut [Mat4], pworld: &mut [Mat4], visited: &mut [bool]) {
        if visited[i] {
            return;
        }
        visited[i] = true;
        pworld[i] = under;
        world[i] = under.mul(nodes[i].own());
        for &c in &nodes[i].children {
            dfs(c, world[i], nodes, world, pworld, visited);
        }
    }
    for i in 0..nodes.len() {
        if nodes[i].parent.is_none() {
            dfs(i, Mat4::IDENTITY, nodes, &mut world, &mut parent_world, &mut visited);
        }
    }
    for i in 0..nodes.len() {
        if !visited[i] {
            dfs(i, Mat4::IDENTITY, nodes, &mut world, &mut parent_world, &mut visited);
        }
    }
    (world, parent_world)
}

fn find_keyframe(times: &[f64], t: f64) -> (usize, usize, f64) {
    if times.len() <= 1 || t <= times[0] {
        return (0, 0, 0.0);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return (last, last, 0.0);
    }
    let idx = times.partition_point(|&x| x <= t);
    let i0 = idx.saturating_sub(1);
    let i1 = idx.min(last);
    let span = times[i1] - times[i0];
    let u = if span > 1e-12 { ((t - times[i0]) / span).clamp(0.0, 1.0) } else { 0.0 };
    (i0, i1, u)
}

/// Evaluates cubic Hermite spline interpolation component-wise for `N`-element vectors.
fn hermite<const N: usize>(v0: [f64; N], b0: [f64; N], a1: [f64; N], v1: [f64; N], u: f64, dt: f64) -> [f64; N] {
    let u2 = u * u;
    let u3 = u2 * u;
    let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
    let h10 = (u3 - 2.0 * u2 + u) * dt;
    let h01 = -2.0 * u3 + 3.0 * u2;
    let h11 = (u3 - u2) * dt;
    let mut out = [0.0; N];
    for k in 0..N {
        out[k] = h00 * v0[k] + h10 * b0[k] + h01 * v1[k] + h11 * a1[k];
    }
    out
}

fn sample_quat(times: &[f64], values: &[Quat], interp: Interp, t: f64) -> Quat {
    let (i0, i1, u) = find_keyframe(times, t);
    match interp {
        Interp::Step => values[i0],
        Interp::Linear => values[i0].slerp(values[i1], u),
        Interp::CubicSpline => {
            let dt = (times[i1] - times[i0]).max(0.0);
            Quat(hermite(values[i0 * 3 + 1].0, values[i0 * 3 + 2].0, values[i1 * 3].0, values[i1 * 3 + 1].0, u, dt))
                .normalized()
        }
    }
}

fn sample_vec3(times: &[f64], values: &[V3], interp: Interp, t: f64) -> V3 {
    let (i0, i1, u) = find_keyframe(times, t);
    match interp {
        Interp::Step => values[i0],
        Interp::Linear => values[i0].lerp(values[i1], u),
        Interp::CubicSpline => {
            let dt = (times[i1] - times[i0]).max(0.0);
            V3(hermite(values[i0 * 3 + 1].0, values[i0 * 3 + 2].0, values[i1 * 3].0, values[i1 * 3 + 1].0, u, dt))
        }
    }
}

#[cfg(test)]
pub(crate) fn synth_vrma_glb() -> Vec<u8> {
    let times: [f32; 2] = [0.0, 1.0];
    let rots: [f32; 8] = [0.0, 0.0, 0.0, 1.0, 0.0, (0.5f32).sin(), 0.0, (0.5f32).cos()];
    let hips_pos: [f32; 6] = [0.0, 1.0, 0.0, 0.0, 1.15, 0.0];
    let expr_pos: [f32; 6] = [0.0, 0.0, 0.0, 0.8, 0.0, 0.0];
    let mut bin = Vec::new();
    let mut push_f32s = |slice: &[f32]| -> (usize, usize) {
        let off = bin.len();
        for v in slice {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        (off, bin.len() - off)
    };
    let (t_off, t_len) = push_f32s(&times);
    let (r_off, r_len) = push_f32s(&rots);
    let (h_off, h_len) = push_f32s(&hips_pos);
    let (e_off, e_len) = push_f32s(&expr_pos);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "extensionsUsed": ["VRMC_vrm_animation"],
        "extensions": {
            "VRMC_vrm_animation": {
                "specVersion": "1.0",
                "humanoid": {
                    "humanBones": {
                        "hips": { "node": 0 },
                        "leftUpperLeg": { "node": 1 }
                    }
                },
                "expressions": {
                    "preset": {
                        "happy": { "node": 2 }
                    }
                }
            }
        },
        "nodes": [
            { "name": "Hips", "translation": [0.0, 1.0, 0.0], "children": [1] },
            { "name": "LeftUpperLeg", "translation": [0.1, -0.1, 0.0] },
            { "name": "ExprHappy", "translation": [0.0, 0.0, 0.0] }
        ],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": t_off, "byteLength": t_len },
            { "buffer": 0, "byteOffset": r_off, "byteLength": r_len },
            { "buffer": 0, "byteOffset": h_off, "byteLength": h_len },
            { "buffer": 0, "byteOffset": e_off, "byteLength": e_len }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
            { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" },
            { "bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3" },
            { "bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3" }
        ],
        "animations": [{
            "name": "TestWalk",
            "samplers": [
                { "input": 0, "output": 1, "interpolation": "LINEAR" },
                { "input": 0, "output": 2, "interpolation": "LINEAR" },
                { "input": 0, "output": 3, "interpolation": "LINEAR" }
            ],
            "channels": [
                { "sampler": 0, "target": { "node": 1, "path": "rotation" } },
                { "sampler": 1, "target": { "node": 0, "path": "translation" } },
                { "sampler": 2, "target": { "node": 2, "path": "translation" } }
            ]
        }]
    });
    pack_glb(&json, &bin)
}

#[cfg(test)]
fn pack_glb(json: &Value, bin: &[u8]) -> Vec<u8> {
    let mut json_bytes = serde_json::to_vec(json).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(&0x46546c67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4e4f534au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004e4942u32.to_le_bytes());
    glb.extend_from_slice(bin);
    glb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vrma_parses_retargets_and_scales_hips_translation() {
        let glb = synth_vrma_glb();
        let clip = VrmaClip::load(&glb, "test.vrma").expect("valid vrma");
        let meta = clip.info(String::new());
        assert_eq!(meta.name, "TestWalk");
        assert!((meta.duration - 1.0).abs() < 1e-5);
        assert!(meta.has_hips_translation);
        assert_eq!(meta.expressions, vec!["happy".to_string()]);

        let s = clip.sample(0.5, 0.8);
        assert!((s.hips_offset.y() - 0.06).abs() < 1e-4, "got {:?}", s.hips_offset);
        assert!((s.expressions["happy"] - 0.4).abs() < 1e-4);
        let leg = s.bones[bone::LEFT_UPPER_LEG].expect("leftUpperLeg");
        assert!(leg.0[1].abs() > 0.2, "expected Y rotation, got {:?}", leg);
    }

    #[test]
    fn clip_naming_falls_back_on_generic_names_and_strips_bundler_hashes() {
        assert_eq!(derive_clip_name("appearing-7KKFBBJ2.vrma", Some("Clip")), "appearing");
        assert_eq!(derive_clip_name("liked-I5PMMZDS.vrma", Some("Clip")), "liked");
        assert_eq!(derive_clip_name("waiting-3ESXHYFP.vrma", Some("Clip")), "waiting");
        assert_eq!(derive_clip_name("VRMA_01.vrma", Some("animation")), "VRMA_01");
        assert_eq!(derive_clip_name("foo.vrma", Some("TestWalk")), "TestWalk");
    }

    #[test]
    fn bundled_vrma_assets_parse_lookat_expressions_and_distinct_names() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/vrma");
        let greet_bytes = std::fs::read(dir.join("demo_greeting.vrma")).expect("demo_greeting.vrma");
        let groove_bytes = std::fs::read(dir.join("demo_groove.vrma")).expect("demo_groove.vrma");
        let greet = VrmaClip::load(&greet_bytes, "demo_greeting.vrma").expect("load demo_greeting");
        let groove = VrmaClip::load(&groove_bytes, "demo_groove.vrma").expect("load demo_groove");
        assert_eq!(greet.name, "Greeting Wave");
        assert_eq!(groove.name, "Rhythm Groove");
        assert!(greet.info(String::new()).has_hips_translation);
        assert!(greet.info(String::new()).has_look_at);
        assert!(groove.info(String::new()).has_look_at);
        let s = greet.sample(1.35, 0.9);
        assert!(s.look_at.is_some());
        assert!(s.expressions.contains_key("blink"));
        assert!(s.expressions.contains_key("happy"));
        assert!(s.expressions.contains_key("aa"));
        for q in s.bones.iter().flatten() {
            let len = (q.0[0] * q.0[0] + q.0[1] * q.0[1] + q.0[2] * q.0[2] + q.0[3] * q.0[3]).sqrt();
            assert!((len - 1.0).abs() < 1e-4, "non-unit quat: {len}");
        }
    }

    #[test]
    fn vrma_with_out_of_range_channel_target_node_is_refused_without_panicking() {
        let mut bin = Vec::new();
        for v in [0.0f32, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let json = serde_json::json!({
            "asset": { "version": "2.0" },
            "extensionsUsed": ["VRMC_vrm_animation"],
            "extensions": { "VRMC_vrm_animation": { "specVersion": "1.0", "humanoid": { "humanBones": {} } } },
            "nodes": [{ "name": "OnlyNode" }],
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 8 },
                { "buffer": 0, "byteOffset": 8, "byteLength": 32 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" }
            ],
            "animations": [{
                "name": "BadTarget",
                "samplers": [{ "input": 0, "output": 1, "interpolation": "LINEAR" }],
                "channels": [{ "sampler": 0, "target": { "node": 999, "path": "rotation" } }]
            }]
        });
        let glb = pack_glb(&json, &bin);
        assert_eq!(VrmaClip::load(&glb, "bad.vrma").expect_err("refused").code, "invalid");
    }
}
