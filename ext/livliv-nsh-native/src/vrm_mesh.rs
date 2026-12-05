//! A VRM's geometry as the GPU takes it: every primitive's corners and
//! triangles, the skins that move them, and the morph targets its expressions
//! bend.

use serde_json::Value;

use crate::{
    glb::Glb,
    math3::Mat4,
    vrm::{Drawable, NodeRest, primitives},
};

/// A primitive of a mesh, ready to draw.
#[derive(Debug, Clone)]
pub struct Surface {
    /// The node that carries it.
    pub node: usize,
    /// The mesh it is a primitive of.
    pub mesh: usize,
    /// Validated index into `VrmAsset::materials`.
    pub material: usize,
    /// Its corners, interleaved: a position (3), a normal (3), two texture coordinates (2 each), four joints and
    /// four weights, in f32: 18 a corner.
    pub vertices: Vec<f32>,
    /// The corners of its triangles, three at a time.
    pub indices: Vec<u32>,
    /// The skin that bends it (`skins`), guaranteed `< skins.len()`.
    pub skin: Option<usize>,
    /// It has no normals of its own: each face is lit flat.
    pub flat: bool,
    /// The morph targets' position deltas, target after target, a corner's three at a time in the order of
    /// `vertices`; empty where the file has none.
    pub morphs: Vec<f32>,
    /// The weights the file gives its targets, the node's own where it has them.
    pub morph_weights: Vec<f32>,
}

/// A skin: the joints that bend a mesh, and for each the matrix that undoes its rest pose.
#[derive(Debug, Clone)]
pub struct Skin {
    pub joints: Vec<usize>,
    /// Column-major inverse bind matrices preconverted to `Mat4`.
    pub inverse: Vec<Mat4>,
}

/// Every primitive of the scene, as GLTFLoader builds its geometries.
/// Returns `(surfaces, skins, needs_default_material)` where any primitive lacking a valid material
/// is assigned `material_count` (the slot of the appended default material).
pub fn build(glb: &Glb, nodes: &[NodeRest], drawables: &[Drawable], material_count: usize) -> Result<(Vec<Surface>, Vec<Skin>, bool), String> {
    let skin_count = glb.list("skins").len();
    let mut surfaces = Vec::new();
    let mut needs_default = false;
    for drawable in drawables {
        let def = &primitives(glb, drawable.mesh)[drawable.primitive];
        let attribute = |name: &str| def.pointer(&format!("/attributes/{name}")).and_then(Value::as_u64).and_then(|i| glb.accessor(i as usize).ok());
        let read = |name: &str, whole: bool| attribute(name).map_or_else(Vec::new, |a| if whole { a.ints().into_iter().map(|i| i as f32).collect() } else { a.floats() });
        let positions = attribute("POSITION").ok_or("a mesh without positions")?.floats();
        let count = positions.len() / 3;
        let normals = read("NORMAL", false);
        let (uv0, uv1) = (read("TEXCOORD_0", false), read("TEXCOORD_1", false));
        let (joints, weights) = (read("JOINTS_0", true), read("WEIGHTS_0", false));
        // a mesh is skinned when its node has a valid skin and its corners say which joints bend them
        let skin = nodes[drawable.node]
            .skin
            .filter(|&s| s < skin_count && !joints.is_empty() && !weights.is_empty());
        fn pick(values: &[f32], i: usize, n: usize) -> impl Iterator<Item = f32> + '_ {
            (0..n).map(move |k| values.get(i * n + k).copied().unwrap_or(0.0))
        }
        let mut vertices = Vec::with_capacity(count * 18);
        for i in 0..count {
            vertices.extend(pick(&positions, i, 3));
            vertices.extend(pick(&normals, i, 3));
            vertices.extend(pick(&uv0, i, 2));
            vertices.extend(pick(&uv1, i, 2));
            vertices.extend(pick(&joints, i, 4));
            // every corner's weights sum to one (`normalizeSkinWeights`), or the first joint takes it whole
            let weight: Vec<f32> = pick(&weights, i, 4).collect();
            let sum: f64 = weight.iter().map(|w| f64::from(*w)).sum();
            let taken = [1.0, 0.0, 0.0, 0.0];
            vertices.extend(weight.iter().zip(taken).map(|(w, one)| if sum == 0.0 { one } else { (f64::from(*w) / sum) as f32 }));
        }
        // the corners of the triangles: as the file gives them, or one after another
        let table = def.pointer("/indices").and_then(Value::as_u64).and_then(|i| glb.accessor(i as usize).ok());
        let corners: Vec<u32> = table.map_or_else(|| (0..count as u32).collect(), |a| a.ints());
        let triangles: Vec<[u32; 3]> = match def.get("mode").and_then(Value::as_u64).unwrap_or(4) {
            6 => (1..corners.len().saturating_sub(1)).map(|i| [corners[0], corners[i], corners[i + 1]]).collect(),
            5 => (0..corners.len().saturating_sub(2)).map(|i| if i % 2 == 0 { [corners[i], corners[i + 1], corners[i + 2]] } else { [corners[i + 2], corners[i + 1], corners[i]] }).collect(),
            _ => corners.as_chunks::<3>().0.to_vec(),
        };
        let indices: Vec<u32> = triangles.into_iter().filter(|t| t.iter().all(|i| (*i as usize) < count)).flatten().collect();
        // the morph targets: each a corner's position delta, in the order of the corners
        let mesh = glb.at(&format!("/meshes/{}", drawable.mesh));
        let numbers = |value: Option<&Value>| value.and_then(Value::as_array).map_or_else(Vec::new, |w| w.iter().filter_map(Value::as_f64).map(|w| w as f32).collect());
        let given = numbers(mesh.and_then(|mesh| mesh.get("weights")));
        let own = numbers(glb.at(&format!("/nodes/{}", drawable.node)).and_then(|node| node.get("weights")));
        let targets = def.get("targets").and_then(Value::as_array);
        let target_count = targets.map_or(0, Vec::len);
        let mut morph_weights = if own.is_empty() { given } else { own };
        // glTF allows omitting `mesh.weights`; default every declared morph target weight to 0.
        morph_weights.resize(target_count, 0.0);
        let mut morphs = Vec::new();
        for target in targets.into_iter().flatten() {
            let deltas = target.get("POSITION").and_then(Value::as_u64).and_then(|i| glb.accessor(i as usize).ok()).map_or_else(Vec::new, |a| a.floats());
            for i in 0..count {
                morphs.extend(pick(&deltas, i, 3));
            }
        }
        let material = match def
            .get("material")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            .filter(|&i| i < material_count)
        {
            Some(i) => i,
            None => {
                needs_default = true;
                material_count
            }
        };
        surfaces.push(Surface {
            node: drawable.node,
            mesh: drawable.mesh,
            material,
            vertices,
            indices,
            skin,
            flat: normals.is_empty(),
            morphs,
            morph_weights,
        });
    }
    let mut skins = Vec::new();
    for skin in glb.list("skins") {
        let joints: Vec<usize> = skin
            .get("joints")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|j| j.as_u64().and_then(|j| usize::try_from(j).ok()))
            .collect();
        // without matrices of its own, each joint's rest pose is its bind pose
        let inverse: Vec<Mat4> = skin
            .get("inverseBindMatrices")
            .and_then(Value::as_u64)
            .and_then(|i| glb.accessor(i as usize).ok())
            .map_or_else(Vec::new, |a| a.mat4s().into_iter().map(|m| Mat4(m.map(f64::from))).collect());
        skins.push(Skin { joints, inverse });
    }
    Ok((surfaces, skins, needs_default))
}