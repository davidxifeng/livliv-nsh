//! A model's layers as meshes on the lattice, and each vertex's weights:
//! head follow, hair springs, long-hair sway, jaw, brows, neck, twist,
//! hand-rigged chains (`rig.chains`), keyforms, and soft parts (`rig.parts`).

use std::collections::BTreeMap;

use crate::{
    lattice::{
        alpha_grid, cover_field, field_at, hanging_cells, hangs_at, lattice_of, Field, Hang, SWAY_BRIDGE,
    },
    load::Model,
    model::{Group, LayerDef, ModelDef, RestImage},
    params::smooth,
    pixels::Pixels,
};

/// The long hair's swing (`SWAY`): where it starts below the neck, how fast it swings and how far.
pub const SWAY: [f64; 6] = [0.5, 1.3, 1.1, 0.2, 1.0, 0.35]; // top, curve, freq, damp, drive, limit
/// How much of the swing the body takes away (`SWAY.body`).
const SWAY_BODY: f64 = 0.75;
/// The chin as one piece while talking and nodding (`Puppet.chinFollow` and its shares).
const CHIN_FOLLOW: bool = true;
const CHIN_NECK: f64 = 0.08;
const CHIN_NECK_X: [f64; 2] = [0.2, 0.34];
/// The shoulders by the neck tilt with the head's roll (`Puppet.neckFollow`).
const NECK_FOLLOW: f64 = 0.2;
const NECK_FOLLOW_Y: f64 = 0.6;
const NECK_FOLLOW_X: [f64; 2] = [0.6, 1.3];
/// The jaw drop for builds whose edits measured none (`Puppet.procJaw`).
const PROC_JAW: f64 = 0.015;

/// One layer's mesh: its vertices at rest, their weights, and where they are drawn this frame.
pub struct Mesh {
    /// The layer's index in `model.def.layers`.
    pub layer: usize,
    pub rest: Vec<f32>,
    pub uv: Vec<f32>,
    pub index: Vec<u32>,
    pub out: Vec<f32>,
    pub w_head: Vec<f32>,
    pub dep: Vec<f32>,
    pub w_phys1: Vec<f32>,
    pub w_phys2: Vec<f32>,
    pub w_front: Vec<f32>,
    pub w_sway: Vec<f32>,
    /// Resting on the body: one field of position for every hair layer.
    pub w_hold: Option<Vec<f32>>,
    pub w_jaw: Vec<f32>,
    pub w_brow: Vec<f32>,
    pub brow_side: Vec<i8>,
    pub brow_cap: Vec<f32>,
    pub w_neck: Option<Vec<f32>>,
    pub w_twist: Option<Vec<f32>>,
    /// Over the bangs: as the front hair moves at this point (`fol`).
    pub fol: Option<Vec<f32>>,
    /// The front hair's own weights at this vertex (`alt`), five a vertex.
    pub alt: Option<Vec<f32>>,
    /// Which image the layer shows at rest.
    pub tex: RestImage,
    /// The measured keyforms' offsets, one per key (`None` where a key has none), two a vertex.
    pub kf: Vec<Option<Vec<f32>>>,
    /// The closed lash's line under each vertex, and at the eye's centre (`lidCurve`).
    pub piv_y: Option<Vec<f32>>,
    pub piv_c: Option<f32>,
}

impl Mesh {
    pub fn n(&self) -> usize {
        self.rest.len() / 2
    }
}

/// How a layer is drawn this frame (`render()`'s per-layer choices).
#[derive(Debug, Clone, Copy)]
pub struct LayerDraw {
    /// Whether the layer is drawn at all (`shown()`).
    pub visible: bool,
    /// Its opacity: an expression's, the lids', the fades.
    pub alpha: f32,
    /// A mouth's frame to show (`Puppet.mouthFrame`).
    pub frame: usize,
    /// An expression drawn without its own mouth while the character talks.
    pub talk: bool,
    /// How far an iris sits off its eye, for the mask's soft edge.
    pub soft: f32,
}

impl Default for LayerDraw {
    fn default() -> Self {
        LayerDraw { visible: true, alpha: 1.0, frame: 0, talk: false, soft: 0.0 }
    }
}

/// What a built model adds to its layers: the fields the weights read.
pub struct Built {
    /// The model's own manifest, which the layers' defs are read from.
    pub def: ModelDef,
    pub meshes: Vec<Mesh>,
    /// The bangs' own depth, which `tuning.fringe` scales.
    pub bangs_depth: f64,
    /// The jaw drop each mouth frame was drawn with, and each frame's kind.
    pub frame_jaw: Vec<f64>,
    pub frame_kind: Vec<String>,
    /// Pre-resolved indices of `"round"`, `"wide"`, and `"shut"` mouth frames.
    pub mouth_round: Option<usize>,
    pub mouth_wide: Option<usize>,
    pub mouth_shut: Option<usize>,
    /// How each layer is drawn this frame.
    pub draw: Vec<LayerDraw>,
    /// Each iris's room toward the nose, by eye side (`nasal`).
    pub nasal: BTreeMap<char, crate::deform::Nasal>,
    /// The soft parts a load plays (`rig.parts`), in order.
    pub soft_parts: Vec<crate::parts::Part>,
    /// Each layer's vertices inside a soft part's field: the part's index in `soft_parts`, the vertices and what each
    /// keeps at rest (`parts.ts` vertexData).
    pub soft: Vec<SoftLayer>,
    /// The model's swinging pieces (`rig.chains`), at rest.
    pub chain_runs: Vec<crate::sim::ChainRun>,
    /// Per layer, the vertices the chains bend (`skinOf`), if the layer names any.
    pub chain_skin: Vec<Option<crate::sim::Skin>>,
}

/// A layer's vertices inside a soft part's field (`parts.ts` vertexData).
pub struct SoftLayer {
    pub run: usize,
    /// The layer's mesh in `Built::meshes`.
    pub mesh: usize,
    pub idx: Vec<u32>,
    pub data: Vec<f32>,
}

/// Builds every layer's mesh and weights (`build()` then `buildLayer()`).
pub fn build(model: &Model) -> Built {
    let def = &model.def;
    let cell = lattice_of(def.canvas, def.rig.as_ref().and_then(|r| r.lattice));
    let face_width = def.anchors.face[2] - def.anchors.face[0];
    // Where the long hair ends: the lowest hair layer's box, the drawing's bottom at most.
    let hair_boxes: Vec<&LayerDef> = def
        .layers
        .iter()
        .filter(|l| matches!(l.group, Group::HairBack | Group::HairSide | Group::HairInner) && l.rigid.is_none())
        .collect();
    let bottom = def.anchors.hair_bottom_y.unwrap_or(def.anchors.bottom_y);
    let sway_bottom = bottom.min(if hair_boxes.is_empty() {
        def.anchors.bottom_y
    } else {
        hair_boxes.iter().map(|l| l.y + l.h).fold(f64::NEG_INFINITY, f64::max)
    });
    let body_cover = def
        .layers
        .iter()
        .position(|l| l.id == "body")
        .and_then(|i| model.layers.get(i).map(|images| body_cover_of(&images.tex, &def.layers[i], def.canvas, face_width)));
    let hair_hang = hair_hang_of(model, cell, face_width);
    let mouth = def.layers.iter().find(|l| l.role.as_deref() == Some("mouth"));
    let frame_kind: Vec<String> = match mouth {
        // `mouth?.frames || ['', '', '']`: a mouth with no frames has none, no mouth has three.
        None => ["closed", "half", "open"].iter().map(|k| k.to_string()).collect(),
        Some(m) if m.frames.is_empty() => Vec::new(),
        Some(m) => (0..m.frames.len())
            .map(|i| {
                m.visemes
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| ["closed", "half", "open"][i.min(2)].to_string())
            })
            .collect(),
    };
    let jaw = def.anchors.jaw;
    let mut frame_jaw: Vec<f64> = frame_kind
        .iter()
        .map(|k| match jaw {
            Some(j) if k != "closed" && (k != "half" || j.open > 0.0) => match k.as_str() {
                "half" => j.half,
                "open" => j.open,
                "round" => j.round.unwrap_or(0.0),
                "wide" => j.wide.unwrap_or(0.0),
                _ => 0.0,
            },
            _ => 0.0,
        })
        .collect();
    if jaw.is_some() && mouth.is_some() && PROC_JAW > 0.0 && !frame_jaw.iter().any(|j| *j > 0.0) {
        let fh = def.anchors.face[3] - def.anchors.face[1];
        let amount = |k: &str| match k {
            "half" => 0.45,
            "open" => 1.0,
            "round" => 0.7,
            "wide" => 0.35,
            _ => 0.0,
        };
        frame_jaw = frame_kind.iter().map(|k| PROC_JAW * fh * amount(k)).collect();
    }
    let brow_layer = def.layers.iter().any(|l| l.id == "brows");
    let bangs = def
        .layers
        .iter()
        .position(|l| l.group == Group::HairFront)
        .map(|i| (i, &def.layers[i]));
    let bangs_depth = bangs.map(|(_, l)| l.depth).unwrap_or(0.0);
    let mut meshes = Vec::new();
    for (i, layer) in def.layers.iter().enumerate() {
        let Some(tex) = layer.at_rest() else { continue };
        let Some(images) = model.layers.get(i) else { continue };
        let main = match tex {
            RestImage::Texture => &images.tex,
            RestImage::Frame(k) => &images.frames[k],
        };
        let bangs_for = if layer.id == "brows" || layer.role.as_deref() == Some("expr_brows") || layer.brow_tex.is_some() {
            bangs
        } else {
            None
        };
        meshes.push(build_layer(
            model,
            i,
            main,
            bangs_for,
            cell,
            &body_cover,
            &hair_hang,
            sway_bottom,
            bangs_depth,
            &frame_jaw,
            brow_layer,
        ));
    }
    // Each iris's room toward the nose: the nose lies toward the eyes' midpoint.
    let mut nasal = BTreeMap::new();
    if def.anchors.eyes.len() >= 2 {
        let mid = def.anchors.eyes.iter().map(|b| (b[0] + b[2]) / 2.0).sum::<f64>() / def.anchors.eyes.len() as f64;
        for (i, layer) in def.layers.iter().enumerate() {
            let side = match layer.role.as_deref().and_then(|r| r.strip_prefix("iris_")) {
                Some(s) => s,
                None => continue,
            };
            let sign = if mid > layer.x + layer.w / 2.0 { 1.0 } else { -1.0 };
            let key = side.chars().next().unwrap_or('?');
            if nasal.contains_key(&key) || layer.range.is_none() {
                continue;
            }
            let j = layer.clip.as_ref().and_then(|id| def.layers.iter().position(|l| &l.id == id));
            let Some(j) = j else { continue };
            let Some(eye) = def.layers.get(j) else { continue };
            let (Some(images), Some(mask)) = (model.layers.get(i), model.layers[j].mask.as_ref()) else { continue };
            if let Some(n) = crate::deform::nasal_room(&images.tex, layer, mask, eye, sign) {
                nasal.insert(key, n);
            }
        }
    }
    // The closed lash line, when the model is drawn for one: the eye squashes toward it.
    if crate::deform::lid_curve_fits(def) {
        for side in ['L', 'R'] {
            let lid = def.layers.iter().position(|l| l.role.as_deref() == Some(if side == 'L' { "lid_L" } else { "lid_R" }));
            let line = lid
                .and_then(|i| model.layers.get(i))
                .and_then(|imgs| {
                    let image = imgs.full.as_ref().unwrap_or(&imgs.tex);
                    crate::deform::closed_lash_line(image, &def.layers[lid.expect("checked")])
                });
            let Some(line) = line else { continue };
            for mesh in meshes.iter_mut() {
                let layer = &def.layers[mesh.layer];
                let role = layer.role.as_deref().unwrap_or("");
                let mine = role.ends_with(&format!("_{side}"));
                if !mine || !(role.starts_with("eye_") || role.starts_with("iris_") || role.starts_with("shine_")) {
                    continue;
                }
                mesh.piv_y = Some((0..mesh.n()).map(|i| line.at(mesh.rest[2 * i] as f64) as f32).collect());
                mesh.piv_c = Some(line.at(layer.x + layer.w / 2.0) as f32);
            }
        }
    }
    let draw = vec![LayerDraw::default(); meshes.len()];
    // The soft parts (`rig.parts`): the fields of the parts a load can weigh, and each layer's vertices inside them.
    let mut warn = |why: String| eprintln!("{why}");
    let raw = serde_json::json!({
        "canvas": def.canvas,
        "rig": def.rig.as_ref().map(|r| serde_json::json!({ "parts": r.parts }))
    });
    let parts = crate::parts::read_parts(&raw, &mut warn);
    let boxes: Vec<(f64, f64, f64, f64)> = def.layers.iter().map(|l| (l.x, l.y, l.w, l.h)).collect();
    let kept = crate::parts::within_budget(&parts, &boxes, cell, &mut warn);
    let mut soft = Vec::new();
    for (k, p) in kept.iter().enumerate() {
        if matches!(p, crate::parts::Part::Other { .. }) {
            continue;
        }
        for (mi, m) in meshes.iter().enumerate() {
            let mut idx = Vec::new();
            let mut data = Vec::new();
            for (i, v) in m.rest.chunks_exact(2).enumerate() {
                let x = v[0] as f64;
                let y = v[1] as f64;
                let w = crate::parts::part_at(p, x, y);
                if w > 0.0 {
                    idx.push(i as u32);
                    data.extend(crate::parts::vertex_data(p, x, y, w));
                }
            }
            if !idx.is_empty() {
                soft.push(SoftLayer { run: k, mesh: mi, idx, data });
            }
        }
    }
    // The model's swinging pieces (`rig.chains`), and each layer's vertices on them (`skinOf`).
    let chain_runs: Vec<crate::sim::ChainRun> = def
        .rig
        .as_ref()
        .and_then(|r| r.chains.as_ref())
        .map(|cs| cs.iter().map(crate::sim::chain_run).collect())
        .unwrap_or_default();
    let chain_skin: Vec<Option<crate::sim::Skin>> = meshes
        .iter()
        .map(|m| crate::sim::skin_of(def.layers[m.layer].bones.as_ref(), &m.rest, &chain_runs))
        .collect();
    let mouth_round = frame_kind.iter().position(|n| n == "round");
    let mouth_wide = frame_kind.iter().position(|n| n == "wide");
    let mouth_shut = frame_kind.iter().position(|n| n == "shut");
    Built {
        def: def.clone(),
        meshes,
        bangs_depth,
        frame_jaw,
        frame_kind,
        mouth_round,
        mouth_wide,
        mouth_shut,
        draw,
        nasal,
        soft_parts: kept,
        soft,
        chain_runs,
        chain_skin,
    }
}

/// One layer's mesh and weights (`buildLayer()`).
#[allow(clippy::too_many_arguments)]
fn build_layer(
    model: &Model,
    layer: usize,
    main: &Pixels,
    bangs: Option<(usize, &LayerDef)>,
    cell: f64,
    body_cover: &Option<Field>,
    hair_hang: &Option<Hang>,
    sway_bottom: f64,
    bangs_depth: f64,
    frame_jaw: &[f64],
    brow_layer: bool,
) -> Mesh {
    let def = &model.def;
    let l = &def.layers[layer];
    let a = &def.anchors;
    let h = a.head;
    let gx0 = (l.x / cell).floor();
    let gy0 = (l.y / cell).floor();
    let cols = ((l.x + l.w) / cell).ceil() - gx0;
    let rows = ((l.y + l.h) / cell).ceil() - gy0;
    let (cols, rows) = (cols as usize, rows as usize);
    let mut images: Vec<&Pixels> = vec![main];
    let images_all = &model.layers[layer];
    images.extend(images_all.frames.iter());
    let occ = alpha_grid(&images, cols, rows, (l.x - gx0 * cell) / cell, (l.y - gy0 * cell) / cell, l.w / cell, l.h / cell);
    let mut vid = vec![-1i64; (cols + 1) * (rows + 1)];
    let mut pos: Vec<f32> = Vec::new();
    let mut uv: Vec<f32> = Vec::new();
    let mut idx: Vec<u32> = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            if occ[r * cols + c] == 0 {
                continue;
            }
            let corners = [(c, r), (c + 1, r), (c, r + 1), (c + 1, r + 1)];
            let mut v = [0u32; 4];
            for (k, (cc, rr)) in corners.into_iter().enumerate() {
                let at = rr * (cols + 1) + cc;
                if vid[at] < 0 {
                    vid[at] = (pos.len() / 2) as i64;
                    let (x, y) = ((gx0 + cc as f64) * cell, (gy0 + rr as f64) * cell);
                    pos.extend_from_slice(&[x as f32, y as f32]);
                    uv.extend_from_slice(&[((x - l.x) / l.w) as f32, ((y - l.y) / l.h) as f32]);
                }
                v[k] = vid[at] as u32;
            }
            idx.extend_from_slice(&[v[0], v[1], v[2], v[1], v[3], v[2]]);
        }
    }
    let n = pos.len() / 2;
    let mut mesh = Mesh {
        layer,
        rest: pos,
        uv,
        index: idx,
        out: vec![0.0; 2 * n],
        kf: Vec::new(),
        piv_y: None,
        piv_c: None,
        w_head: vec![0.0; n],
        dep: vec![0.0; n],
        w_phys1: vec![0.0; n],
        w_phys2: vec![0.0; n],
        w_front: vec![0.0; n],
        w_sway: vec![0.0; n],
        w_hold: None,
        w_jaw: vec![0.0; n],
        w_brow: vec![0.0; n],
        brow_side: vec![-1; n],
        brow_cap: vec![f32::INFINITY; n],
        w_neck: None,
        w_twist: None,
        fol: None,
        alt: None,
        tex: l.at_rest().expect("built for a layer at rest"),
    };
    if body_cover.is_some() && l.group != Group::Head && l.group != Group::Body {
        mesh.w_hold = Some(vec![0.0; n]);
    }
    if NECK_FOLLOW > 0.0 && l.group == Group::Body {
        mesh.w_neck = Some(vec![0.0; n]);
    }
    if def.rig.as_ref().and_then(|r| r.neck.as_ref()).is_some_and(|nt| nt.twist > 0.0) && l.group == Group::Body {
        mesh.w_twist = Some(vec![0.0; n]);
    }
    // The brows over the bangs: as the front hair moves at this point.
    let (fol, alt) = match bangs {
        Some((bi, bangs_def)) if l.id == "brows" || l.role.as_deref() == Some("expr_brows") => {
            let under = &model.layers[bi];
            let under_main = match bangs_def.at_rest() {
                Some(RestImage::Texture) => &under.tex,
                Some(RestImage::Frame(k)) => &under.frames[k],
                None => &under.tex,
            };
            let fol = cover_at(main, l, under_main, bangs_def, &mesh.rest, cell);
            (Some(fol), Some(vec![0.0; 5 * n]))
        }
        _ => (None, None),
    };
    mesh.fol = fol;
    mesh.alt = alt;
    let fw = a.face[2] - a.face[0];
    let hair_top = a.neck_y - 0.1 * h.ry;
    let hair_len = ((if a.body.is_some() { a.hair_bottom_y.unwrap_or(a.bottom_y) } else { a.bottom_y }) - hair_top).max(1.0);
    let sway_top = a.neck_y + SWAY[0] * h.ry;
    let sway_len = sway_bottom - sway_top;
    let jaw_on = a.jaw.is_some() && frame_jaw.iter().any(|j| *j > 0.0);
    let hair_front = matches!(l.group, Group::HairSide | Group::HairFront);
    let mouth_copy = CHIN_FOLLOW && l.role.as_deref() == Some("mouth");
    for i in 0..n {
        let x = mesh.rest[2 * i] as f64;
        let y = mesh.rest[2 * i + 1] as f64;
        let rr = ((x - h.cx) / h.rx).hypot((y - h.cy) / h.ry);
        mesh.dep[i] = if l.group == Group::Head {
            l.depth as f32
        } else if l.group == Group::HairFront {
            (l.depth * smooth(l.fall_end.unwrap_or(1.0), l.fall.unwrap_or(0.55), rr)) as f32
        } else {
            (l.depth * smooth(l.fall_end.unwrap_or(1.0), if l.fall_end.is_none() { 0.7 } else { l.fall.unwrap_or(0.7) }, rr)) as f32
        };
        let long_head = 1.0 - smooth(a.neck_y + 0.05 * h.ry, a.neck_y + 1.1 * h.ry, y);
        let tl = ((y - hair_top) / hair_len).clamp(0.0, 1.0);
        let (lp1, lp2) = (smooth(0.0, 0.55, tl), smooth(0.25, 1.0, tl).powf(1.3));
        let f = smooth(0.95, 0.7, rr) * (1.0 - smooth(a.neck_y - 0.2 * h.ry, a.neck_y + 0.3 * h.ry, y));
        let tb = smooth(a.hair_root_y + 0.25 * h.ry, h.cy + 0.7 * h.ry, y);
        if l.group == Group::Head {
            mesh.w_head[i] = 1.0;
        } else if l.group == Group::Body {
            mesh.w_head[i] = 0.0;
        } else {
            mesh.w_head[i] = (f + (1.0 - f) * long_head) as f32;
            mesh.w_phys1[i] = (f * tb + (1.0 - f) * lp1) as f32;
            mesh.w_phys2[i] = (f * tb * tb + (1.0 - f) * lp2) as f32;
            mesh.w_front[i] = f as f32;
            if l.group == Group::HairInner {
                mesh.w_head[i] *= 0.5;
                mesh.w_phys1[i] *= 0.35;
                mesh.w_phys2[i] *= 0.35;
            }
            if let Some(w_hold) = mesh.w_hold.as_mut() {
                w_hold[i] = ((1.0 - f) * field_at(body_cover.as_ref(), x, y) as f64 * smooth(a.neck_y - 0.1 * h.ry, a.neck_y + 0.35 * h.ry, y)) as f32;
            }
            mesh.w_sway[i] = if hangs_at(hair_hang.as_ref(), (x / cell).round(), (y / cell).round()) {
                sway_weight(y, sway_top, sway_len, f, field_at(body_cover.as_ref(), x, y) as f64) as f32
            } else {
                0.0
            };
        }
        if let Some(alt) = mesh.alt.as_mut() {
            let k = 5 * i;
            alt[k] = (bangs_depth * smooth(1.0, bangs.map(|(_, b)| b.fall.unwrap_or(0.55)).unwrap_or(0.55), rr)) as f32;
            alt[k + 1] = (f + (1.0 - f) * long_head) as f32;
            alt[k + 2] = (f * tb + (1.0 - f) * lp1) as f32;
            alt[k + 3] = (f * tb * tb + (1.0 - f) * lp2) as f32;
            alt[k + 4] = f as f32;
        }
        if (l.id == "face" || l.role.as_deref() == Some("expr") || hair_front || mouth_copy || l.role.as_deref() == Some("neck_shadow"))
            && jaw_on
        {
            let vy = smooth(a.jaw.unwrap().top - 0.02 * h.ry, a.jaw.unwrap().chin, y)
                * if hair_front {
                    1.0 - smooth(a.jaw.unwrap().chin, a.jaw.unwrap().chin + 0.15 * h.ry, y)
                } else {
                    1.0
                };
            let vx = 1.0 - smooth(0.22 * fw, 0.5 * fw, (x - h.cx).abs());
            mesh.w_jaw[i] = (vy * vx) as f32;
        }
        if l.role.as_deref() == Some("neck_shadow")
            && let Some(jaw) = a.jaw
        {
            let k = 1.0 - smooth(jaw.chin, jaw.chin + 0.08 * (a.face[3] - a.face[1]), y);
            mesh.w_head[i] = k as f32;
            mesh.w_jaw[i] *= k as f32;
        }
        if CHIN_FOLLOW && l.group == Group::Body && let Some(jaw) = a.jaw {
            let fh = a.face[3] - a.face[1];
            let wy = 1.0 - smooth(jaw.chin, jaw.chin + CHIN_NECK * fh, y);
            let wx = 1.0 - smooth(CHIN_NECK_X[0] * fw, CHIN_NECK_X[1] * fw, (x - h.cx).abs());
            let w = wy * wx;
            if w > 0.0 {
                mesh.w_head[i] = w as f32;
                if jaw_on {
                    let vy = smooth(jaw.top - 0.02 * h.ry, jaw.chin, y);
                    mesh.w_jaw[i] = (vy * (1.0 - smooth(0.22 * fw, 0.5 * fw, (x - h.cx).abs())) * w) as f32;
                }
            }
        }
        if let Some(w_neck) = mesh.w_neck.as_mut() {
            let fh = a.face[3] - a.face[1];
            w_neck[i] = (NECK_FOLLOW * (1.0 - smooth(a.neck_y, a.neck_y + NECK_FOLLOW_Y * fh, y))
                * (1.0 - smooth(NECK_FOLLOW_X[0] * fw, NECK_FOLLOW_X[1] * fw, (x - h.cx).abs()))
                - mesh.w_head[i] as f64)
                .max(0.0) as f32;
        }
        if let Some(w_twist) = mesh.w_twist.as_mut()
            && let Some(nt) = def.rig.as_ref().and_then(|r| r.neck.as_ref())
        {
            let fh = a.face[3] - a.face[1];
            let cy = a.jaw.map(|j| j.chin).unwrap_or(a.neck_y);
            w_twist[i] = (nt.twist * (1.0 - smooth(cy, cy + nt.reach.unwrap_or(0.45) * fh, y))
                * (1.0 - smooth(CHIN_NECK_X[0] * fw, CHIN_NECK_X[1] * fw, (x - h.cx).abs()))
                - mesh.w_head[i] as f64)
                .max(0.0) as f32;
        }
        if a.brows.is_some()
            && l.group == Group::Head
            && !l.role.as_deref().is_some_and(|r| r.starts_with("iris_"))
            && (!brow_layer || l.id == "brows")
        {
            for (side, brow) in a.brows.as_ref().into_iter().flatten().enumerate() {
                let Some(brow) = brow.as_ref() else { continue };
                let Some(line) = a.brow_lines.as_ref().and_then(|lines| lines.get(side)).and_then(|l| l.as_ref()) else {
                    continue;
                };
                let w = brow_weight(brow, line, x, y);
                if w > mesh.w_brow[i] as f64 {
                    mesh.w_brow[i] = w as f32;
                    mesh.brow_side[i] = side as i8;
                    let cap = line.cap.as_ref().map(|cap| interp(&line.x, cap, x) as f32);
                    mesh.brow_cap[i] = cap.unwrap_or(f32::INFINITY);
                }
            }
        }
    }
    if l.rigid.is_some() {
        mesh.w_phys1.fill(0.0);
        mesh.w_phys2.fill(0.0);
    }
    mesh
}

/// How much of the swing a hair vertex at height `y` takes (`swayWeight`).
fn sway_weight(y: f64, top: f64, len: f64, f: f64, cover: f64) -> f64 {
    (1.0 - f) * smooth(0.0, 1.0, (y - top) / len.max(1.0)).powf(SWAY[1]) * (1.0 - SWAY_BODY * cover)
}

/// A brow lift's weight at `(x, y)` (`browWeight`): fading out above the brow box, full down to the
/// brow's lowest pixel in this column and gone at the lash's highest.
fn brow_weight(b: &[f64; 4], line: &crate::model::BrowLine, x: f64, y: f64) -> f64 {
    let wx = crate::deform::brow_wx(b, x);
    if y < b[1] {
        return wx * (1.0 - smooth(0.0, crate::deform::brow_up(b), b[1] - y));
    }
    let bottom = interp(&line.x, &line.bottom, x);
    if y <= bottom {
        wx
    } else {
        wx * (1.0 - smooth(bottom, interp(&line.x, &line.lid, x), y))
    }
}

/// `y` at `x` along a line's samples, linear between them (`interp`).
fn interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    if x <= xs[0] {
        return ys[0];
    }
    for i in 1..xs.len() {
        if x <= xs[i] {
            return ys[i - 1] + ((ys[i] - ys[i - 1]) * (x - xs[i - 1])) / (xs[i] - xs[i - 1]);
        }
    }
    ys[ys.len() - 1]
}

/// The body's coverage from its texture's alpha (`bodyCoverOf`): a cell a sixteenth of the face wide.
fn body_cover_of(body: &Pixels, l: &LayerDef, canvas: [f64; 2], face_width: f64) -> Field {
    let g = (face_width / 16.0).max(4.0);
    let (w, h) = ((canvas[0] / g).ceil() as usize, (canvas[1] / g).ceil() as usize);
    let mut a = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            // The cell's model rect, over the body layer's box, as the browser's drawImage scales it.
            let (x0, x1) = (x as f64 * g, (x + 1) as f64 * g);
            let (y0, y1) = (y as f64 * g, (y + 1) as f64 * g);
            let (u0, u1) = (((x0 - l.x) / l.w).max(0.0), ((x1 - l.x) / l.w).min(1.0));
            let (v0, v1) = (((y0 - l.y) / l.h).max(0.0), ((y1 - l.y) / l.h).min(1.0));
            a[y * w + x] = box_alpha(body, u0, u1, v0, v1);
        }
    }
    cover_field(g, w, h, a, face_width)
}

/// The mean alpha of `pixels` over the rect `[u0, u1] × [v0, v1]` (shares of the image), 0 outside.
fn box_alpha(pixels: &Pixels, u0: f64, u1: f64, v0: f64, v1: f64) -> f32 {
    if u1 <= u0 || v1 <= v0 || u1 <= 0.0 || v1 <= 0.0 || u0 >= 1.0 || v0 >= 1.0 {
        return 0.0;
    }
    let (iw, ih) = (pixels.width as usize, pixels.height as usize);
    let (px0, px1) = ((u0.max(0.0) * iw as f64) as usize, ((u1.min(1.0) * iw as f64) as usize).min(iw));
    let (py0, py1) = ((v0.max(0.0) * ih as f64) as usize, ((v1.min(1.0) * ih as f64) as usize).min(ih));
    let (mut sum, mut n) = (0.0f32, 0u32);
    for y in py0..py1.max(py0 + 1).min(ih) {
        for x in px0..px1.max(px0 + 1).min(iw) {
            sum += pixels.rgba[4 * (y * iw + x) + 3] as f32 / 255.0;
            n += 1;
        }
    }
    if n == 0 {
        0.0
    } else {
        sum / n as f32
    }
}

/// Which hair cells hang from the head (`hairHangOf`).
fn hair_hang_of(model: &Model, cell: f64, face_width: f64) -> Option<Hang> {
    let def = &model.def;
    let hair: Vec<(usize, &LayerDef)> = def
        .layers
        .iter()
        .enumerate()
        .filter(|(i, l)| l.group.is_hair() && l.rigid.is_none() && model.layers.get(*i).is_some())
        .collect();
    if hair.is_empty() {
        return None;
    }
    let boxes: Vec<[i64; 4]> = hair
        .iter()
        .map(|(_, l)| {
            [
                (l.x / cell).floor() as i64,
                (l.y / cell).floor() as i64,
                ((l.x + l.w) / cell).ceil() as i64,
                ((l.y + l.h) / cell).ceil() as i64,
            ]
        })
        .collect();
    let (ox, oy) = (
        boxes.iter().map(|b| b[0]).min().unwrap(),
        boxes.iter().map(|b| b[1]).min().unwrap(),
    );
    let (w, h) = (
        (boxes.iter().map(|b| b[2]).max().unwrap() - ox) as usize,
        (boxes.iter().map(|b| b[3]).max().unwrap() - oy) as usize,
    );
    let mut cells = vec![0u8; w * h];
    for ((i, l), b) in hair.iter().zip(&boxes) {
        let images = &model.layers[*i];
        let mut imgs: Vec<&Pixels> = vec![&images.tex];
        imgs.extend(images.frames.iter());
        let (cols, rows) = ((b[2] - b[0]) as usize, (b[3] - b[1]) as usize);
        let occ = alpha_grid(&imgs, cols, rows, (l.x - b[0] as f64 * cell) / cell, (l.y - b[1] as f64 * cell) / cell, l.w / cell, l.h / cell);
        for r in 0..rows {
            for c in 0..cols {
                if occ[r * cols + c] != 0 {
                    cells[(b[1] - oy + r as i64) as usize * w + (b[0] - ox + c as i64) as usize] = 1;
                }
            }
        }
    }
    let face = face_width.clamp(0.0, def.canvas[0]);
    let seed = (def.anchors.neck_y / cell).floor() as i64 - oy;
    let bridge = (SWAY_BRIDGE * face / cell).round().clamp(1.0, 64.0) as i64;
    Some(Hang { ox, oy, w, h, r: hanging_cells(&cells, w, h, seed, bridge) })
}

/// Per vertex of a layer, how much of what it draws within one lattice cell lies over `under`
/// (`coverAt`): the under image's alpha weighted by the layer's own.
fn cover_at(layer: &Pixels, l: &LayerDef, under: &Pixels, u: &LayerDef, rest: &[f32], cell: f64) -> Vec<f32> {
    let (w, h) = (l.w, l.h);
    let mut out = vec![0.0f32; rest.len() / 2];
    for i in 0..out.len() {
        let (cx, cy) = ((rest[2 * i] as f64 - l.x) / w, (rest[2 * i + 1] as f64 - l.y) / h);
        let (mut sa, mut sab, mut sb, mut k) = (0.0f64, 0.0f64, 0.0f64, 0u32);
        let (x0, x1) = ((cx * w - cell).round().max(0.0), (cx * w + cell).round().min(w));
        let (y0, y1) = ((cy * h - cell).round().max(0.0), (cy * h + cell).round().min(h));
        let mut y = y0;
        while y < y1 {
            let mut x = x0;
            while x < x1 {
                let (wa, wb) = (
                    texel_alpha(layer, x, y, w, h),
                    texel_alpha(under, x - (u.x - l.x), y - (u.y - l.y), u.w, u.h),
                );
                sa += wa;
                sab += wa * wb;
                sb += wb;
                k += 1;
                x += 1.0;
            }
            y += 1.0;
        }
        out[i] = if sa > 1.0 {
            (sab / sa) as f32
        } else if k > 0 {
            (sb / k as f64) as f32
        } else {
            0.0
        };
    }
    out
}

/// The alpha of `pixels` at a point of a layer's box (model px from its top left), 0 outside.
fn texel_alpha(pixels: &Pixels, x: f64, y: f64, w: f64, h: f64) -> f64 {
    if x < 0.0 || y < 0.0 || x >= w || y >= h {
        return 0.0;
    }
    let (iw, ih) = (pixels.width as usize, pixels.height as usize);
    let (px, py) = (((x + 0.5) / w * iw as f64) as usize, ((y + 0.5) / h * ih as f64) as usize);
    pixels.rgba[4 * (py.min(ih - 1) * iw + px.min(iw - 1)) + 3] as f64 / 255.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_kujira_animates_without_nans() {
        let zip_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/p01.livliv");
        let bytes = std::fs::read(&zip_path).expect("assets/p01.livliv");
        let model = crate::load::load_zip(&bytes).expect("Kujira");
        let mut anim = crate::state::Anim::new(&model);
        anim.pose();
        for _ in 0..15 {
            anim.advance(1.0 / 60.0);
        }
        assert!(anim.built.meshes.iter().all(|m| m.out.iter().all(|v| v.is_finite())));
    }

    #[test]
    fn the_swing_fades_in_below_the_neck_and_out_over_the_body() {
        let top = 100.0;
        let len = 200.0;
        assert_eq!(sway_weight(50.0, top, len, 0.0, 0.0), 0.0);
        assert!(sway_weight(150.0, top, len, 0.0, 0.0) > 0.0);
        assert!(sway_weight(150.0, top, len, 1.0, 0.0) < 1e-9); // the bangs never swing
        assert!(sway_weight(150.0, top, len, 0.0, 1.0) < sway_weight(150.0, top, len, 0.0, 0.0));
    }

    #[test]
    fn a_brow_line_is_read_between_its_samples() {
        let xs = [0.0, 10.0];
        let ys = [0.0, 100.0];
        assert_eq!(interp(&xs, &ys, -5.0), 0.0);
        assert_eq!(interp(&xs, &ys, 5.0), 50.0);
        assert_eq!(interp(&xs, &ys, 50.0), 100.0);
    }
}