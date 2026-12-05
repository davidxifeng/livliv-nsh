//! View-independent VRM pose evaluation (`VrmPose`): turns the humanoid rig,
//! drives eye bones, updates scene world transforms, steps spring bones, and
//! accumulates morph target weights. The picture itself is drawn by `vrm_draw`.

use std::collections::BTreeMap;

use crate::{
    math3::{Mat4, Quat, V3},
    params::Params,
    vrm::{NodePose, RigPose, VrmAsset, VrmFit, bone},
    vrm_anim::MotionSample,
    vrm_meta::{Expression, OverrideMode},
    vrm_spring::SpringState,
};

/// Mutable per-body pose state of a VRM avatar, decoupled from any view's camera/aspect.
pub struct VrmPose {
    pub nodes: Vec<NodePose>,
    pub rig: RigPose,
    pub scene: Mat4,
    pub look: (f64, f64),
    /// Active weight per `VrmAsset::expr_defs` entry (reused in place, zero per-frame allocs).
    pub expr_values: Vec<f64>,
    /// Active morph target weights per surface (reused in place, zero per-frame allocs).
    pub morph: Vec<Vec<f32>>,
    /// World-space XZ root offset `(wx, wz)` when `follow_root` is active, consumed per-view by `Frame`.
    pub root_follow_xz: Option<(f64, f64)>,
    spring_state: SpringState,
}

impl VrmPose {
    /// Initializes a rest-pose `VrmPose` for `asset`.
    pub fn new(asset: &VrmAsset) -> Self {
        let nodes = asset.nodes.iter().map(NodePose::from_rest).collect();
        let rig = RigPose::new(&asset.rig, asset.flip);
        let morph = asset.surfaces.iter().map(|s| s.morph_weights.clone()).collect();
        Self {
            nodes,
            rig,
            scene: Mat4::IDENTITY,
            look: (0.0, 0.0),
            expr_values: vec![0.0; asset.expr_defs.len()],
            morph,
            root_follow_xz: None,
            spring_state: asset.springs.init_state(),
        }
    }

    /// Evaluates one view-independent pose tick: rig, eye bones, scene world matrices,
    /// spring physics (`dt > 0`), and expression morph target weights.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        asset: &VrmAsset,
        params: &Params,
        expr: &BTreeMap<String, f64>,
        moved: (f64, f64, f64),
        motion: Option<&MotionSample>,
        fit: VrmFit,
        dt: f64,
    ) {
        let s = asset.flip;
        let d = std::f64::consts::PI / 180.0;
        let hk = if asset.rig.index_of(bone::NECK).is_some() { 0.65 } else { 1.0 };

        if let Some(sample) = motion {
            self.rig.clear_rotations();
            self.rig.hips_offset = MotionSample::convert_offset(sample.hips_offset, s);
            for (bidx, q_opt) in sample.bones.iter().enumerate() {
                if let Some(q_v1) = *q_opt {
                    self.rig.set_rotation(&asset.rig, bidx, MotionSample::convert_quat(q_v1, s));
                }
            }
        } else {
            self.rig.reset_to_rest(&asset.rig, s);
            self.rig.turn(&asset.rig, bone::SPINE, 0.0, params.body_x * d * 0.8, -s * params.body_z * d * 0.8);
        }

        // Additive gaze / head-turn / breathing offsets (identical in rest pose since neck/head/chest start at identity).
        self.rig.turn_add(&asset.rig, bone::NECK, -s * params.angle_y * d * 0.35, params.angle_x * d * 0.35, -s * params.angle_z * d * 0.35);
        self.rig.turn_add(&asset.rig, bone::HEAD, -s * params.angle_y * d * hk, params.angle_x * d * hk, -s * params.angle_z * d * hk);
        self.rig.turn_add(&asset.rig, bone::CHEST, -s * (params.breath - 0.5) * 0.02, 0.0, 0.0);

        let frame_h = asset.framing.frame_height(fit);
        let turn = if s < 0.0 { Quat::from_euler(0.0, std::f64::consts::PI, 0.0) } else { Quat::IDENTITY };
        self.scene = Mat4::compose(V3::new(moved.0 * frame_h * 0.5, moved.1 * frame_h, 0.0), turn, V3::new(moved.2, moved.2, moved.2));

        self.root_follow_xz = motion
            .filter(|m| m.follow_root)
            .map(|sample| (sample.hips_offset.x() * moved.2, sample.hips_offset.z() * moved.2));

        // Look pitch is positive looking down; VRMA lookAt track overrides idle/manual gaze.
        self.look = motion
            .and_then(|m| m.look_at)
            .unwrap_or((params.eye_ball_x * 25.0, -params.eye_ball_y * 15.0));

        self.compute_expr_values(asset, params, expr, motion);

        self.rig.apply_to_nodes(&asset.rig, &mut self.nodes);
        // Apply eye bone lookAt AFTER `apply_to_nodes` so `leftEye`/`rightEye` are not overwritten.
        if asset.look_bones == Some(true) {
            self.turn_eyes(asset, self.look);
        }
        for &(n, parent) in &asset.in_scene {
            let under = parent.map_or(self.scene, |p| self.nodes[p].world);
            self.nodes[n].world = under.mul(self.nodes[n].own(asset.nodes[n].scale));
        }
        #[cfg(test)]
        self.rig.place(&asset.rig, self.scene);
        self.spring_state.update(&asset.springs, &asset.nodes, &mut self.nodes, dt);
        self.compute_morph_weights(asset);
    }

    fn compute_expr_values(
        &mut self,
        asset: &VrmAsset,
        params: &Params,
        expr: &BTreeMap<String, f64>,
        motion: Option<&MotionSample>,
    ) {
        self.expr_values.fill(0.0);
        let slots = &asset.expr_slots;
        let mut set_slot = |slot: Option<usize>, value: f64| {
            if let Some(i) = slot {
                self.expr_values[i] = value.clamp(0.0, 1.0);
            }
        };
        let anim_expr = |id: &str| motion.and_then(|m| m.expressions.get(id).copied());
        let anim_blink = anim_expr("blink");
        let anim_bl = anim_expr("blinkLeft");
        let anim_br = anim_expr("blinkRight");
        let param_bl = 1.0 - params.eye_l_open;
        let param_br = 1.0 - params.eye_r_open;

        if let Some(ab) = anim_blink
            && anim_bl.is_none()
            && anim_br.is_none()
            && slots.blink.is_some()
        {
            set_slot(slots.blink, ab.max(1.0 - params.eye_l_open.max(params.eye_r_open)));
        } else if asset.blink_both {
            let ab = anim_blink.unwrap_or(0.0).max(anim_bl.unwrap_or(0.0)).max(anim_br.unwrap_or(0.0));
            set_slot(slots.blink, (1.0 - params.eye_l_open.max(params.eye_r_open)).max(ab));
        } else {
            let ab = anim_blink.unwrap_or(0.0);
            set_slot(slots.blink_left, param_bl.max(anim_bl.unwrap_or(0.0)).max(ab));
            set_slot(slots.blink_right, param_br.max(anim_br.unwrap_or(0.0)).max(ab));
        }

        let (open, vowel) = (params.mouth_open, params.vowel);
        let lip_aa = open * (1.0 - vowel.abs() * 0.6);
        let lip_wide = open * vowel.max(0.0) * 0.7;
        let lip_round = open * (-vowel).max(0.0) * 0.7;
        let (lip_ee, lip_ih) = if asset.has.contains("ee") { (lip_wide, 0.0) } else { (0.0, lip_wide) };
        let (lip_ou, lip_oh) = if asset.has.contains("ou") { (lip_round, 0.0) } else { (0.0, lip_round) };
        set_slot(slots.aa, lip_aa.max(anim_expr("aa").unwrap_or(0.0)));
        set_slot(slots.ee, lip_ee.max(anim_expr("ee").unwrap_or(0.0)));
        set_slot(slots.ih, lip_ih.max(anim_expr("ih").unwrap_or(0.0)));
        set_slot(slots.ou, lip_ou.max(anim_expr("ou").unwrap_or(0.0)));
        set_slot(slots.oh, lip_oh.max(anim_expr("oh").unwrap_or(0.0)));

        // Smile param is scaled to 0.6 so it does not fully close eyes on models whose happy closes eyes.
        set_slot(
            slots.happy,
            (params.smile * 0.6)
                .max(expr.get("happy").copied().unwrap_or(0.0))
                .max(anim_expr("happy").unwrap_or(0.0)),
        );
        for &(feeling, idx) in &slots.feelings {
            let w = expr.get(feeling).copied().unwrap_or(0.0).max(anim_expr(feeling).unwrap_or(0.0));
            set_slot(Some(idx), w);
        }
        if let Some(neutral_w) = anim_expr("neutral") {
            set_slot(slots.neutral, neutral_w);
        }
        for (id, name, idx) in &slots.custom {
            let aw = anim_expr(id).or_else(|| anim_expr(name)).unwrap_or(0.0);
            let w = expr.get(id).copied().unwrap_or(0.0).max(aw);
            set_slot(Some(*idx), w);
        }

        if asset.look_bones != Some(true) {
            let [up, down, left, right] = look_values(self.look, &asset.look_map);
            set_slot(slots.look_up, up);
            set_slot(slots.look_down, down);
            set_slot(slots.look_left, left);
            set_slot(slots.look_right, right);
        }

        if let Some(sample) = motion {
            for (name, &w) in &sample.expressions {
                let Some(&idx) = slots.by_name.get(name.as_str()) else { continue };
                let f = slots.flags[idx];
                if f.is_blink || f.is_mouth || (asset.look_bones == Some(true) && f.is_look) {
                    continue;
                }
                if self.expr_values[idx] == 0.0 {
                    self.expr_values[idx] = w.clamp(0.0, 1.0);
                }
            }
        }
    }

    /// Eye bone lookAt rotation about each eye's cached parent rest frame.
    fn turn_eyes(&mut self, asset: &VrmAsset, (yaw, pitch): (f64, f64)) {
        let degrees = std::f64::consts::PI / 180.0;
        let map = |value: f64, index: usize| (value / asset.look_map[index][0]).clamp(0.0, 1.0) * asset.look_map[index][1] * degrees;
        let x = asset.flip * if pitch < 0.0 { -map(-pitch, 3) } else { map(pitch, 2) };
        for (bidx, y) in [
            (bone::LEFT_EYE, if yaw < 0.0 { -map(-yaw, 0) } else { map(yaw, 1) }),
            (bone::RIGHT_EYE, if yaw < 0.0 { -map(-yaw, 1) } else { map(yaw, 0) }),
        ] {
            let Some(i) = asset.rig.index_of(bidx) else { continue };
            let def = &asset.rig.bones[i];
            if asset.nodes[def.node].parent.is_none() {
                continue;
            }
            let rest = self.nodes[def.node].quaternion;
            let turn = Quat::from_euler(x, y, 0.0);
            self.nodes[def.node].quaternion = def.under_inv.mul(turn).mul(def.under).mul(rest);
        }
    }

    /// Evaluates active morph target weights in place across all surfaces.
    fn compute_morph_weights(&mut self, asset: &VrmAsset) {
        let output = |expr: &Expression, raw: f64| {
            let v = raw.clamp(0.0, 1.0);
            if expr.binary {
                if v > 0.5 { 1.0 } else { 0.0 }
            } else {
                v
            }
        };
        let amount = |mode: OverrideMode, out_val: f64| match mode {
            OverrideMode::None => 0.0,
            OverrideMode::Block => f64::from(out_val > 0.0),
            OverrideMode::Blend => out_val,
        };

        let (mut blink, mut look, mut mouth) = (1.0, 1.0, 1.0);
        for (idx, expression) in asset.expr_defs.iter().enumerate() {
            let out_val = output(expression, self.expr_values[idx]);
            blink -= amount(expression.over[0], out_val);
            look -= amount(expression.over[1], out_val);
            mouth -= amount(expression.over[2], out_val);
        }
        let (blink, look, mouth) = (blink.max(0.0), look.max(0.0), mouth.max(0.0));

        // Restore rest weights in place without reallocating outer or inner Vecs.
        for (dst, surface) in self.morph.iter_mut().zip(&asset.surfaces) {
            dst.copy_from_slice(&surface.morph_weights);
        }

        // Reset morph targets bound by any expression before accumulating.
        for expression in &asset.expr_defs {
            for &(surface, target, _) in &expression.binds {
                if let Some(slot) = self.morph.get_mut(surface).and_then(|targets| targets.get_mut(target)) {
                    *slot = 0.0;
                }
            }
        }

        // Accumulate across all expressions so shared morph targets never clobber each other.
        for (idx, expression) in asset.expr_defs.iter().enumerate() {
            let f = asset.expr_slots.flags[idx];
            let mut multiplier = 1.0;
            if f.is_blink {
                multiplier *= blink;
            }
            if f.is_look {
                multiplier *= look;
            }
            if f.is_mouth {
                multiplier *= mouth;
            }
            let mut actual = output(expression, self.expr_values[idx]) * multiplier;
            if expression.binary && actual < 1.0 {
                actual = 0.0;
            }
            if actual == 0.0 {
                continue;
            }
            for &(surface, target, weight) in &expression.binds {
                if let Some(slot) = self.morph.get_mut(surface).and_then(|targets| targets.get_mut(target)) {
                    *slot += (actual * f64::from(weight)) as f32;
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn expr_value(&self, asset: &VrmAsset, name: &str) -> f64 {
        asset.expr_slots.by_name.get(name).map_or(0.0, |&i| self.expr_values[i])
    }

    #[cfg(test)]
    pub(crate) fn head_in(&self, asset: &VrmAsset, frame: &crate::vrm::Frame) -> (f64, f64, f64, f64) {
        let Some(i) = asset.rig.index_of(bone::HEAD) else { return (0.5, 0.25, 0.14, 0.1) };
        let p = self.rig.worlds[i].position();
        let (x, y) = frame.project(V3::new(p.x(), p.y() + 0.06, p.z()));
        (x, y, 0.14, 0.1)
    }

    #[cfg(test)]
    pub(crate) fn anchor_in(&self, asset: &VrmAsset, frame: &crate::vrm::Frame, height_over_width: f64, name: &str) -> Option<(f64, f64, f64, f64)> {
        let (k, rig_i) = match name {
            "head" => (0, asset.rig.index_of(bone::HEAD)?),
            "body" => (1, asset.rig.index_of(bone::CHEST).or_else(|| asset.rig.index_of(bone::SPINE))?),
            _ => return None,
        };
        let point = |x: f64| {
            let local = V3::new(x, if k == 0 { frame.height * 0.075 } else { 0.0 }, 0.0);
            frame.project(local.through(&self.rig.worlds[rig_i]))
        };
        let (center, right) = (point(0.0), point(frame.height * if k == 0 { 0.1 } else { 0.2 } * asset.flip));
        let (dx, dy) = (right.0 - center.0, (right.1 - center.1) * height_over_width);
        Some((center.0, center.1, dy.atan2(dx), (dx * dx + dy * dy).sqrt() * 2.0))
    }
}

/// Look expressions `[lookUp, lookDown, lookLeft, lookRight]` weights from `(yaw, pitch)`.
fn look_values((yaw, pitch): (f64, f64), map: &[[f64; 2]; 4]) -> [f64; 4] {
    let mapped = |value: f64, index: usize| (value / map[index][0]).clamp(0.0, 1.0) * map[index][1];
    let (up, down) = if pitch < 0.0 { (mapped(-pitch, 3), 0.0) } else { (0.0, mapped(pitch, 2)) };
    let (left, right) = if yaw < 0.0 { (0.0, mapped(-yaw, 1)) } else { (mapped(yaw, 1), 0.0) };
    [up, down, left, right]
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{
        vrm::{Frame, Vrm, VrmCamera},
        vrm_spring::Shape,
    };

    fn posed(fixture: &str) -> (Vrm, Frame) {
        let mut vrm = Vrm::load(&[(fixture.to_owned(), std::fs::read(format!("tests/golden/vrm/{fixture}")).unwrap())]).expect("it loads");
        vrm.pose.update(&vrm.asset, &Params::default(), &BTreeMap::new(), (0.0, 0.0, 1.0), None, VrmFit::Bust, 0.0);
        let frame = vrm.asset.framing.frame_for(VrmFit::Bust, VrmCamera::default(), 120.0 / 180.0, vrm.pose.root_follow_xz);
        (vrm, frame)
    }

    fn close(got: &Value, want: &Value, what: &str) {
        match (got, want) {
            (Value::Number(a), Value::Number(b)) => assert!((a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-12, "{what}: {got} vs {want}"),
            (Value::Object(a), Value::Object(b)) => {
                assert_eq!(a.len(), b.len(), "{what}: {got} vs {want}");
                for (key, value) in a {
                    close(value, &b[key], &format!("{what}.{key}"));
                }
            }
            _ => assert_eq!(got, want, "{what}"),
        }
    }

    #[test]
    fn what_the_web_player_resolves_with_and_where_it_puts_the_head() {
        for (fixture, case) in [("tiny1.vrm", "vrm1"), ("tiny0.vrm", "vrm0"), ("tiny1-mtoon.vrm", "vrm1-mtoon"), ("tiny0-mtoon.vrm", "vrm0-mtoon")] {
            let want: Value = serde_json::from_str(&std::fs::read_to_string(format!("tests/golden/{case}.json")).unwrap()).unwrap();
            let (vrm, frame) = posed(fixture);
            assert_eq!(vrm.asset.name, want["loaded"]["name"].as_str().unwrap(), "{case}");
            let expressions: Vec<Value> = vrm.asset.expressions.iter().map(|e| json!({ "id": e.id, "label": e.label })).collect();
            assert_eq!(serde_json::Value::Array(expressions), want["loaded"]["expressions"], "{case}");
            assert_eq!(vrm.asset.terms.as_ref().expect("terms").to_json(), want["loaded"]["meta"], "{case}");
            let (x, y, rx, ry) = vrm.pose.head_in(&vrm.asset, &frame);
            close(&json!({ "x": x, "y": y, "rx": rx, "ry": ry }), &want["head"], &format!("{case}: head"));
            for name in ["head", "body"] {
                let (x, y, rotation, scale) = vrm.pose.anchor_in(&vrm.asset, &frame, 180.0 / 120.0, name).expect("an anchor");
                close(&json!({ "x": x, "y": y, "rotation": rotation, "scale": scale }), &want["anchors"][name], &format!("{case}: {name}"));
            }
        }
    }

    #[test]
    fn childless_spring_bones_and_colliders_stay_stable() {
        let candidates: Vec<(String, std::path::PathBuf)> = vec![
            ("tiny0-mtoon.vrm".into(), std::path::PathBuf::from("tests/golden/vrm/tiny0-mtoon.vrm")),
            ("tiny1-mtoon.vrm".into(), std::path::PathBuf::from("tests/golden/vrm/tiny1-mtoon.vrm")),
            ("sendagaya_shino.vrm".into(), std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/vrm/sendagaya_shino.vrm")),
        ];
        for (name, path) in candidates {
            let bytes = std::fs::read(&path).expect("read vrm");
            let mut vrm = Vrm::load(&[(name.clone(), bytes)]).expect("load vrm");
            assert!(!vrm.asset.springs.joints.is_empty(), "{name}: expected spring joints");
            assert!(!vrm.asset.springs.colliders.is_empty(), "{name}: expected colliders (VRM 0.x & 1.0)");
            let any_nonzero_offset = vrm.asset.springs.colliders.iter().any(|c| match c.shape {
                Shape::Sphere { offset, .. } | Shape::Capsule { offset, .. } | Shape::Plane { offset, .. } => offset.length() > 1e-4,
            });
            assert!(any_nonzero_offset, "{name}: collider offsets were all zero");

            let mut prev_quats: Vec<Quat> = Vec::new();
            for frame in 0..60 {
                let params = Params { angle_x: (frame as f64 * 0.1).sin() * 8.0, ..Params::default() };
                vrm.pose.update(&vrm.asset, &params, &BTreeMap::new(), (0.0, 0.0, 1.0), None, VrmFit::Bust, 1.0 / 60.0);
                let cur_quats: Vec<Quat> = vrm.asset.springs.joints.iter().map(|j| vrm.pose.nodes[j.node].quaternion).collect();
                for (si, q) in cur_quats.iter().enumerate() {
                    assert!(q.0.iter().all(|v| v.is_finite()), "{name}: spring {si} produced NaN/inf");
                    if frame > 2 {
                        let p = prev_quats[si];
                        let dot = (p.0[0] * q.0[0] + p.0[1] * q.0[1] + p.0[2] * q.0[2] + p.0[3] * q.0[3]).abs();
                        assert!(
                            dot > 0.98,
                            "{name}: spring {si} (node {}, child {:?}) flickered violently at frame {frame}: dot={dot:.6}",
                            vrm.asset.springs.joints[si].node,
                            vrm.asset.springs.joints[si].child
                        );
                    }
                }
                prev_quats = cur_quats;
            }
        }
    }

    #[test]
    fn vrm_expressions_accumulate_and_scale_vrm0_percent_weights() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/vrm/sendagaya_shino.vrm");
        let bytes = std::fs::read(&path).expect("read sendagaya_shino.vrm");
        let mut vrm = Vrm::load(&[("sendagaya_shino.vrm".to_owned(), bytes)]).expect("load vrm");
        for feeling in ["happy", "angry", "sad", "relaxed"] {
            let mut expr = BTreeMap::new();
            expr.insert(feeling.to_string(), 1.0);
            vrm.pose.update(&vrm.asset, &Params::default(), &expr, (0.0, 0.0, 1.0), None, VrmFit::Bust, 0.0);
            let mut active = 0usize;
            let mut max_w = 0.0f32;
            for surface_weights in &vrm.pose.morph {
                for &w in surface_weights {
                    if w > 0.01 {
                        active += 1;
                        max_w = max_w.max(w);
                    }
                }
            }
            assert!(active > 0, "sendagaya_shino.vrm: expression `{feeling}` produced zero active morph weights");
            assert!(max_w <= 1.05, "sendagaya_shino.vrm: expression `{feeling}` morph weight out of [0,1] range: {max_w}");
        }
    }

    #[test]
    fn vrma_blink_aa_lookat_and_follow_root_work_together() {
        let (mut vrm, _) = posed("tiny1-drive.vrm");
        let left_eye = vrm.asset.rig.index_of(bone::LEFT_EYE).map(|i| vrm.asset.rig.bones[i].node).expect("leftEye");
        let rest_eye_q = vrm.pose.nodes[left_eye].quaternion;

        let mut exprs = BTreeMap::new();
        exprs.insert("blink".to_string(), 1.0);
        exprs.insert("aa".to_string(), 0.75);
        let sample = MotionSample {
            hips_offset: V3::new(1.9, 0.0, 0.0),
            expressions: exprs,
            look_at: Some((45.0, -15.0)),
            follow_root: true,
            ..MotionSample::default()
        };
        vrm.pose.update(&vrm.asset, &Params::default(), &BTreeMap::new(), (0.0, 0.0, 1.0), Some(&sample), VrmFit::Full, 0.0);
        let frame = vrm.asset.framing.frame_for(VrmFit::Full, VrmCamera::default(), 400.0 / 600.0, vrm.pose.root_follow_xz);

        // `tiny1-drive.vrm` uses `blinkLeft`/`blinkRight` (not `blink`), so `blink=1` must drive both.
        assert!((vrm.pose.expr_value(&vrm.asset, "blinkLeft") - 1.0).abs() < 1e-6);
        assert!((vrm.pose.expr_value(&vrm.asset, "blinkRight") - 1.0).abs() < 1e-6);
        assert!((vrm.pose.expr_value(&vrm.asset, "aa") - 0.75).abs() < 1e-6);

        let moved_eye_q = vrm.pose.nodes[left_eye].quaternion;
        let dot = (rest_eye_q.0[0] * moved_eye_q.0[0]
            + rest_eye_q.0[1] * moved_eye_q.0[1]
            + rest_eye_q.0[2] * moved_eye_q.0[2]
            + rest_eye_q.0[3] * moved_eye_q.0[3])
            .abs();
        assert!(dot < 0.999995, "eye bone did not rotate for lookAt: dot={dot}");

        // With `follow_root`, large hips_offset.x = 1.9m keeps head inside the viewport.
        let (hx, _, _, _) = vrm.pose.head_in(&vrm.asset, &frame);
        assert!((0.15..=0.85).contains(&hx), "head went off-screen horizontally: hx={hx}");
    }

    #[test]
    fn malformed_vrm_skin_and_spring_node_indices_do_not_panic() {
        // Patch tiny1-mtoon.vrm JSON to inject out-of-range node.skin and spring collider/joint node indices.
        let glb = std::fs::read("tests/golden/vrm/tiny1-mtoon.vrm").unwrap();
        let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
        let mut json: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        // Set an invalid skin index on node 0.
        json["nodes"][0]["skin"] = json!(999);
        // Inject out-of-range spring colliders & joints.
        json["extensions"]["VRMC_springBone"]["colliders"] = json!([
            { "node": 9999, "shape": { "sphere": { "offset": [0, 0, 0], "radius": 0.1 } } },
            { "node": 0, "shape": { "sphere": { "offset": [0, 0, 0], "radius": 0.1 } } }
        ]);
        json["extensions"]["VRMC_springBone"]["colliderGroups"] = json!([{ "colliders": [0, 1, 50] }]);
        json["extensions"]["VRMC_springBone"]["springs"] = json!([{
            "center": 8888,
            "colliderGroups": [0, 99],
            "joints": [
                { "node": 7777, "hitRadius": 0.05 },
                { "node": 0, "hitRadius": 0.05 },
                { "node": 6666, "hitRadius": 0.05 }
            ]
        }]);
        let mut json_bytes = serde_json::to_vec(&json).unwrap();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let bin = &glb[20 + json_len..];
        let total = 20 + json_bytes.len() + bin.len();
        let mut out = glb[..20].to_vec();
        out[8..12].copy_from_slice(&(total as u32).to_le_bytes());
        out[12..16].copy_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(bin);

        let mut vrm = Vrm::load(&[("damaged.vrm".into(), out)]).expect("loads with invalid spring/skin indices sanitized");
        // Stepping springs must never panic.
        for _ in 0..5 {
            vrm.pose.update(&vrm.asset, &Params::default(), &BTreeMap::new(), (0.0, 0.0, 1.0), None, VrmFit::Bust, 1.0 / 60.0);
        }
    }
}
