//! The head-turn keyforms (`keyforms.json`): for each key pose one displacement
//! field per layer group, measured from a generated video. A direct port of the
//! player's `KeyformFile`, `keyformsFit`, `prepareKeyforms` and its sampling.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{
    deform::{deform, fringe_scale, hair_rest_of, Frame},
    lattice::decode64,
    model::{Group, Rig},
    params::{Params, Tuning},
    sim::{Body, Bust, Chains},
    weights::Built,
};

/// keyforms.json: one field per layer group on a `cell` px grid, int16 dx, dy in `units` px, base64.
#[derive(Debug, Clone, Deserialize)]
pub struct KeyformFile {
    pub version: u32,
    pub cell: f64,
    pub cols: usize,
    pub rows: usize,
    pub units: f64,
    /// The turn tuning the keys were measured at.
    pub turn: f64,
    /// The nod tuning the keys were measured at.
    pub nod: f64,
    pub keys: Vec<KeyDef>,
    /// Per group, on the same grid (uint8, 255 = all of it, base64): how much of the pose a vertex takes.
    #[serde(default)]
    pub mask: BTreeMap<String, String>,
    /// `'hermite'`: the two keys of an angle blend so the motion's speed is the same either side of 0.
    #[serde(default)]
    pub interp: Option<String>,
}

/// One key pose: a param at `value`, and the fields of the groups it measured.
#[derive(Debug, Clone, Deserialize)]
pub struct KeyDef {
    pub param: String,
    pub value: f64,
    pub fields: BTreeMap<String, String>,
    /// Groups whose field is the head's, stored once.
    #[serde(default)]
    pub same: Vec<String>,
}

/// A key pose with the tuning of today: a change of turn / nod scales the rig's turn, and the key with it.
#[derive(Debug, Clone)]
pub struct Key {
    pub param: String,
    pub value: f64,
    pub scale: f64,
}

/// The keys, and `interp: 'hermite'`'s pairing (-1: none).
#[derive(Debug, Clone, Default)]
pub struct Keys {
    pub keys: Vec<Key>,
    pub pair: Option<Vec<i64>>,
}

/// `keyformsFit`: whether this is a file the player reads.
pub fn fits(k: &KeyformFile) -> bool {
    let int = |v: f64, lo: f64, hi: f64| v.fract() == 0.0 && v >= lo && v <= hi;
    let pos = |v: f64| v.is_finite() && v > 0.0;
    if k.version != 1 || !int(k.cols as f64, 2.0, 4096.0) || !int(k.rows as f64, 2.0, 4096.0) || k.cols * k.rows > 1 << 22 {
        return false;
    }
    if ![k.cell, k.units, k.turn, k.nod].iter().all(|v| pos(*v)) || k.keys.len() > 32 {
        return false;
    }
    let b64 = |bytes: usize| bytes.div_ceil(3) * 4;
    let (field, mask) = (b64(k.cols * k.rows * 4), b64(k.cols * k.rows));
    for key in &k.keys {
        if !matches!(key.param.as_str(), "angleX" | "angleY" | "diag") || !key.value.is_finite() {
            return false;
        }
        if key.param != "diag" && key.value == 0.0 {
            return false;
        }
        if key.fields.values().any(|v| v.len() != field) {
            return false;
        }
    }
    k.mask.values().all(|v| v.len() == mask)
}

/// The measured offsets of every key, into each mesh (`prepareKeyforms`).
pub fn prepare(built: &mut Built, file: &KeyformFile, rig: &Rig, tuning: &Tuning) -> Keys {
    let mut out = Keys::default();
    let (b, tt) = (&rig.body, tuning.turn);
    // Decode each group mask once across all keys and meshes.
    let masks: BTreeMap<&str, Vec<u8>> = file.mask.iter().map(|(k, v)| (k.as_str(), decode64(v))).collect();
    for mesh in &mut built.meshes {
        mesh.kf.resize(file.keys.len(), None);
    }
    for (ki, key) in file.keys.iter().enumerate() {
        // The rig alone at the key pose: the params of the key, the body's own turn, the springs at rest.
        let mut p = Params::default();
        match key.param.as_str() {
            "angleX" => p.angle_x = key.value,
            "angleY" => p.angle_y = key.value,
            _ => {}
        }
        let body = Body { yaw: p.body_x + p.angle_x * b.yaw * tt, roll: p.body_z + p.angle_z * b.roll * tt };
        let empty = BTreeMap::new();
        let frame = Frame {
            fb: None,
            runs: &[],
            soft: None,
            params: &p,
            tuning,
            rig,
            body: &body,
            bust: &Bust::default(),
            chains: &Chains::default(),
            sway_x: 0.0,
            chin_dx: 0.0,
            neck_body: [0.0; 2],
            roll: 0.0,
            jaw_drop: 0.0,
            brow_lift: [0.0; 2],
            hold_k: hair_rest_of(tuning),
            fringe_b: fringe_scale(built.bangs_depth, tuning.fringe),
            expr: &empty,
            smile_shown: 0.0,
            mouth_frame: 0,
            talk_left: 0.0,
            keys: &[],
            kf_pair: None,
            kf_off: true,
        };
        deform(built, &frame);
        // Decode each field group once per key rather than once per mesh.
        let mut decoded_fields: BTreeMap<&str, Vec<i16>> = BTreeMap::new();
        for mesh in &mut built.meshes {
            let layer = &built.def.layers[mesh.layer];
            let has = |f: &str| key.fields.contains_key(f) || key.same.iter().any(|s| s == f);
            let group: &str = if key.fields.contains_key(&layer.id) {
                layer.id.as_str()
            } else if layer.group == Group::Head {
                "head"
            } else if layer.group.is_hair() {
                "hair"
            } else if layer.group == Group::Body && has("torso") {
                "torso"
            } else {
                layer.id.as_str()
            };
            let field_key: Option<&str> = if key.fields.contains_key(group) {
                Some(group)
            } else if key.same.iter().any(|s| s == group) && key.fields.contains_key("head") {
                Some("head")
            } else {
                None
            };
            let Some(field_key) = field_key else { continue };
            let field = decoded_fields.entry(field_key).or_insert_with(|| {
                let raw = decode64(&key.fields[field_key]);
                raw.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect()
            });
            let mask = masks.get(group);
            let mut d = vec![0.0f32; mesh.rest.len()];
            for i in 0..mesh.n() {
                let (dx, dy) = sample_field(field, file, mesh.rest[2 * i] as f64, mesh.rest[2 * i + 1] as f64);
                let w = mask.map(|m| sample_mask(m, file, mesh.rest[2 * i] as f64, mesh.rest[2 * i + 1] as f64)).unwrap_or(1.0);
                d[2 * i] = (mesh.rest[2 * i] as f64 + dx - mesh.out[2 * i] as f64) as f32 * w as f32;
                d[2 * i + 1] = (mesh.rest[2 * i + 1] as f64 + dy - mesh.out[2 * i + 1] as f64) as f32 * w as f32;
            }
            mesh.kf[ki] = Some(d);
        }
        // The key's angle in the tuning of today.
        let nod = key.param == "angleY";
        out.keys.push(Key {
            param: key.param.clone(),
            value: key.value,
            scale: (tt * if nod { tuning.nod.unwrap_or(1.0) } else { 1.0 }) / (file.turn * if nod { file.nod } else { 1.0 }),
        });
    }
    if file.interp.as_deref() == Some("hermite") {
        out.pair = Some(
            out.keys
                .iter()
                .map(|k| {
                    if k.param == "diag" {
                        return -1;
                    }
                    out.keys.iter().position(|o| o.param == k.param && o.value == -k.value).map(|j| j as i64).unwrap_or(-1)
                })
                .collect(),
        );
    }
    out
}

/// A field's displacement at `(x, y)`, model px (`sampleField`): bilinear between the grid points.
fn sample_field(f: &[i16], k: &KeyformFile, x: f64, y: f64) -> (f64, f64) {
    let (gx, gy) = ((x / k.cell).clamp(0.0, k.cols as f64 - 1.001), (y / k.cell).clamp(0.0, k.rows as f64 - 1.001));
    let (c, r) = (gx.floor() as usize, gy.floor() as usize);
    let (tx, ty) = (gx - c as f64, gy - r as f64);
    let at = |cc: usize, rr: usize, j: usize| f[2 * (rr * k.cols + cc) + j] as f64;
    let v = |j: usize| {
        (at(c, r, j) * (1.0 - tx) + at(c + 1, r, j) * tx) * (1.0 - ty)
            + (at(c, r + 1, j) * (1.0 - tx) + at(c + 1, r + 1, j) * tx) * ty
    };
    (v(0) * k.units, v(1) * k.units)
}

/// A keyform mask (0-1) at `(x, y)`, model px (`sampleMask`).
fn sample_mask(m: &[u8], k: &KeyformFile, x: f64, y: f64) -> f64 {
    let (gx, gy) = ((x / k.cell).clamp(0.0, k.cols as f64 - 1.001), (y / k.cell).clamp(0.0, k.rows as f64 - 1.001));
    let (c, r) = (gx.floor() as usize, gy.floor() as usize);
    let (tx, ty) = (gx - c as f64, gy - r as f64);
    let at = |cc: usize, rr: usize| m[rr * k.cols + cc] as f64;
    ((at(c, r) * (1.0 - tx) + at(c + 1, r) * tx) * (1.0 - ty) + (at(c, r + 1) * (1.0 - tx) + at(c + 1, r + 1) * tx) * ty) / 255.0
}

/// The file's fields, as the model names them (`model.keyforms`).
pub fn read(text: &str) -> Option<KeyformFile> {
    let file: KeyformFile = serde_json::from_str(text).ok()?;
    if fits(&file) { Some(file) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::LayerImages;
    use crate::pixels::Pixels;

    fn encode64(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
            let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
            out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
        }
        out
    }

    fn field_b64(pairs: &[(i16, i16)]) -> String {
        let mut bytes = Vec::with_capacity(pairs.len() * 4);
        for &(dx, dy) in pairs {
            bytes.extend_from_slice(&dx.to_le_bytes());
            bytes.extend_from_slice(&dy.to_le_bytes());
        }
        encode64(&bytes)
    }

    fn valid_file() -> KeyformFile {
        // 2×2 grid on 16×16 canvas (cell = 16, units = 0.5).
        let mut fields_pos = BTreeMap::new();
        fields_pos.insert("head".to_string(), field_b64(&[(10, 0), (20, 4), (10, 8), (20, 12)]));
        let mut fields_neg = BTreeMap::new();
        fields_neg.insert("head".to_string(), field_b64(&[(-10, 0), (-20, -4), (-10, -8), (-20, -12)]));
        let mut mask = BTreeMap::new();
        mask.insert("head".to_string(), encode64(&[255, 255, 255, 255]));
        KeyformFile {
            version: 1,
            cell: 16.0,
            cols: 2,
            rows: 2,
            units: 0.5,
            turn: 1.0,
            nod: 1.0,
            keys: vec![
                KeyDef { param: "angleX".into(), value: 20.0, fields: fields_pos, same: Vec::new() },
                KeyDef { param: "angleX".into(), value: -20.0, fields: fields_neg, same: Vec::new() },
                KeyDef { param: "diag".into(), value: 0.0, fields: BTreeMap::new(), same: Vec::new() },
            ],
            mask,
            interp: Some("hermite".into()),
        }
    }

    #[test]
    fn fits_validates_schema_dimensions_and_payload_lengths() {
        let base = valid_file();
        assert!(fits(&base));

        let mut bad_ver = base.clone();
        bad_ver.version = 2;
        assert!(!fits(&bad_ver));

        let mut bad_cols = base.clone();
        bad_cols.cols = 1;
        assert!(!fits(&bad_cols));

        let mut zero_angle = base.clone();
        zero_angle.keys[0].value = 0.0;
        assert!(!fits(&zero_angle));

        let mut bad_param = base.clone();
        bad_param.keys[0].param = "angleZ".into();
        assert!(!fits(&bad_param));

        let mut bad_field = base.clone();
        bad_field.keys[0].fields.insert("head".into(), "AAAA".into());
        assert!(!fits(&bad_field));

        let mut bad_mask = base;
        bad_mask.mask.insert("head".into(), "AA==".into());
        assert!(!fits(&bad_mask));
    }

    #[test]
    fn sample_field_and_mask_interpolate_bilinearly_and_clamp() {
        let file = valid_file();
        // Grid values: (0,0)->(10,0), (1,0)->(20,4), (0,1)->(10,8), (1,1)->(20,12), units=0.5.
        let field = vec![10, 0, 20, 4, 10, 8, 20, 12];
        assert_eq!(sample_field(&field, &file, 0.0, 0.0), (5.0, 0.0));
        // Midpoint (8, 8) -> gx=0.5, gy=0.5 -> avg=(15, 6) * 0.5 = (7.5, 3.0).
        let (dx, dy) = sample_field(&field, &file, 8.0, 8.0);
        assert!((dx - 7.5).abs() < 1e-6 && (dy - 3.0).abs() < 1e-6, "got ({dx}, {dy})");
        // Negative coordinates clamp to (0, 0).
        assert_eq!(sample_field(&field, &file, -10.0, -10.0), (5.0, 0.0));

        let mask = [0u8, 255, 0, 255];
        let mid = sample_mask(&mask, &file, 8.0, 8.0);
        assert!((mid - 0.5).abs() < 1e-6, "got {mid}");
    }

    #[test]
    fn prepare_pairs_opposite_hermite_keys_and_populates_mesh_offsets() {
        let model = crate::load::tests::test_model(
            "KF",
            16.0,
            vec![LayerImages {
                tex: Pixels { width: 16, height: 16, rgba: vec![255u8; 16 * 16 * 4] },
                frames: Vec::new(),
                mask: None,
                talk: None,
                full: None,
            }],
        );
        let mut built = crate::weights::build(&model);
        let file = valid_file();
        let keys = prepare(&mut built, &file, &model.def.rig(), &model.def.tuning());
        assert_eq!(keys.keys.len(), 3);
        assert_eq!(keys.pair.as_deref(), Some(&[1, 0, -1][..]));
        assert!(built.meshes[0].kf[0].is_some());
        assert!(built.meshes[0].kf[1].is_some());
        assert!(built.meshes[0].kf[2].is_none());
    }
}