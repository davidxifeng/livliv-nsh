//! What a VRM's surfaces are made of, read as GLTFLoader and three-vrm read
//! it: a glTF material as MToon (`VRMC_materials_mtoon`, or VRM 0.x's
//! `materialProperties`), as the standard one, or unlit.

use serde_json::{Value, json};

use crate::{glb::Glb, vrm::array};

/// How a surface is lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    MToon,
    Standard,
    Unlit,
}

impl Kind {
    /// Fragment shader entry point in `vrm_wgsl`.
    pub fn entry_point(self) -> &'static str {
        match self {
            Self::MToon => "fs_mtoon",
            Self::Standard => "fs_standard",
            Self::Unlit => "fs_unlit",
        }
    }

    /// Numeric material kind code read by `vrm_wgsl` (`mat.pbr.z`).
    pub fn shader_code(self) -> f32 {
        match self {
            Self::MToon => 0.0,
            Self::Standard => 1.0,
            Self::Unlit => 2.0,
        }
    }
}

/// What becomes of a surface's see-through parts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Alpha {
    Opaque,
    Mask(f32),
    Blend,
}

/// Where an outline's width is counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineWidth {
    None,
    World,
    Screen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Nearest,
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrap {
    Repeat,
    Clamp,
    Mirror,
}

/// How a texture is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Filtering {
    pub mag: Filter,
    pub min: Filter,
    /// None: no mipmaps.
    pub mip: Option<Filter>,
    pub wrap_s: Wrap,
    pub wrap_t: Wrap,
}

impl Filtering {
    /// The glTF defaults: linear all through, with mipmaps, repeating.
    pub const LINEAR: Filtering = Filtering { mag: Filter::Linear, min: Filter::Linear, mip: Some(Filter::Linear), wrap_s: Wrap::Repeat, wrap_t: Wrap::Repeat };
}

/// A texture as a material uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tex {
    /// The image it shows (`images`).
    pub image: usize,
    /// The texture coordinate set it reads (`texCoord`).
    pub set: u32,
    /// Its transform (`KHR_texture_transform`), column-major as three keeps it.
    pub transform: Option<[f64; 9]>,
    pub srgb: bool,
    pub filtering: Filtering,
    /// Normal map bump scale (1.0 for non-normal textures).
    pub normal_scale: f32,
}

/// A material.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub kind: Kind,
    /// The base color, linear, with its opacity.
    pub color: [f32; 4],
    pub map: Option<Tex>,
    pub emissive: [f32; 3],
    pub emissive_strength: f32,
    pub emissive_map: Option<Tex>,
    pub normal: Option<Tex>,
    pub alpha: Alpha,
    pub double_sided: bool,
    /// Whether depth is written (a transparent surface's is not, unless it says so).
    pub depth_write: bool,
    /// Where it comes in the drawing order (`renderOrder`).
    pub render_order: i32,
    // MToon
    pub shade: [f32; 3],
    pub shade_map: Option<Tex>,
    pub shading_shift: f32,
    pub shading_toony: f32,
    pub matcap: Option<Tex>,
    pub matcap_color: [f32; 3],
    pub rim_color: [f32; 3],
    pub rim_map: Option<Tex>,
    pub rim_lighting_mix: f32,
    pub rim_fresnel_power: f32,
    pub rim_lift: f32,
    pub outline: Option<Outline>,
    // The standard one
    pub metalness: f32,
    pub roughness: f32,
    pub mr_map: Option<Tex>,
}

/// An MToon outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub width: f32,
    pub mode: OutlineWidth,
    pub width_map: Option<Tex>,
    pub color: [f32; 3],
    pub lighting_mix: f32,
}

impl Material {
    /// Every material of the file, as three.js and three-vrm make them. A VRM 0.x says what its materials are
    /// in `materialProperties`, and those are read first.
    pub fn read(glb: &Glb) -> Vec<Material> {
        let v0: &[Value] = glb.at("/extensions/VRM/materialProperties").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        glb.list("materials").iter().enumerate().map(|(i, def)| match v0.get(i) { Some(props) => from_v0(glb, v0, props, def), None => from_gltf(glb, def) }).collect()
    }

    /// Whether it has an outline to draw before it.
    pub fn outlined(&self) -> bool {
        self.outline.as_ref().is_some_and(|o| o.mode != OutlineWidth::None && o.width > 0.0)
    }

    /// Every texture it draws with.
    pub(crate) fn textures(&self) -> impl Iterator<Item = &Tex> {
        [&self.map, &self.normal, &self.emissive_map, &self.shade_map, &self.matcap, &self.rim_map, &self.mr_map]
            .into_iter()
            .flatten()
            .chain(self.outline.as_ref().and_then(|o| o.width_map.as_ref()))
    }

    /// The glTF of it: what GLTFLoader makes of the material whatever three-vrm does with it.
    pub(crate) fn gltf(glb: &Glb, def: &Value) -> Material {
        let pbr = |path: &str| def.pointer(&format!("/pbrMetallicRoughness/{path}"));
        let number = |v: Option<&Value>| v.and_then(Value::as_f64);
        let color = array(pbr("baseColorFactor"), 4).unwrap_or_else(|| vec![1.0, 1.0, 1.0, 1.0]);
        let alpha = match def.get("alphaMode").and_then(Value::as_str) {
            Some("BLEND") => Alpha::Blend,
            Some("MASK") => Alpha::Mask(number(def.get("alphaCutoff")).unwrap_or(0.5) as f32),
            _ => Alpha::Opaque,
        };
        let strength = number(def.pointer("/extensions/KHR_materials_emissive_strength/emissiveStrength"))
            .or_else(|| number(def.pointer("/extensions/VRMC_materials_hdr_emissiveMultiplier/emissiveMultiplier")))
            .unwrap_or(1.0);
        Material {
            name: def.get("name").and_then(Value::as_str).unwrap_or("").to_owned(),
            kind: Kind::Standard,
            color: [color[0] as f32, color[1] as f32, color[2] as f32, color[3] as f32],
            map: pbr("baseColorTexture").and_then(|t| tex(glb, t, true, 1.0)),
            normal: def.get("normalTexture").and_then(|t| tex(glb, t, false, number(t.get("scale")).unwrap_or(1.0))),
            emissive: array(def.get("emissiveFactor"), 3).map_or([0.0; 3], |e| [e[0] as f32, e[1] as f32, e[2] as f32]),
            emissive_strength: strength as f32,
            emissive_map: def.get("emissiveTexture").and_then(|t| tex(glb, t, true, 1.0)),
            alpha,
            double_sided: def.get("doubleSided").and_then(Value::as_bool).unwrap_or(false),
            depth_write: !matches!(alpha, Alpha::Blend),
            render_order: 0,
            shade: [0.0; 3],
            shade_map: None,
            shading_shift: 0.0,
            shading_toony: 0.9,
            matcap: None,
            matcap_color: [1.0; 3],
            rim_color: [0.0; 3],
            rim_map: None,
            rim_lighting_mix: 1.0,
            rim_fresnel_power: 5.0,
            rim_lift: 0.0,
            outline: None,
            metalness: number(pbr("metallicFactor")).unwrap_or(1.0) as f32,
            roughness: number(pbr("roughnessFactor")).unwrap_or(1.0) as f32,
            mr_map: pbr("metallicRoughnessTexture").and_then(|t| tex(glb, t, false, 1.0)),
        }
    }
}

/// A material of a VRM 1.0 or a plain glTF: MToon where its extension is (of a spec three-vrm knows), else
/// unlit where that extension is, else the standard one.
fn from_gltf(glb: &Glb, def: &Value) -> Material {
    let mut material = Material::gltf(glb, def);
    let known = matches!(def.pointer("/extensions/VRMC_materials_mtoon/specVersion").and_then(Value::as_str), Some("1.0") | Some("1.0-beta"));
    let mtoon = def.pointer("/extensions/VRMC_materials_mtoon").filter(|_| known);
    if mtoon.is_none()
        && def.pointer("/extensions/KHR_materials_unlit").is_some()
    {
        material.kind = Kind::Unlit;
        // an unlit surface has no normal map and no emission
        material.normal = None;
        material.emissive = [0.0; 3];
        material.emissive_map = None;
        return material;
    }
    let Some(ext) = mtoon else { return material };
    material.kind = Kind::MToon;
    let factor = |key: &str| array(ext.get(key), 3).map(|v| [v[0] as f32, v[1] as f32, v[2] as f32]);
    let scalar = |key: &str, default: f64| ext.get(key).and_then(Value::as_f64).unwrap_or(default);
    // with depth written, a transparent surface keeps its place in the order; else it comes after the rest
    let z_write = ext.get("transparentWithZWrite").and_then(Value::as_bool).unwrap_or(false);
    material.depth_write |= z_write;
    material.render_order = if z_write { 0 } else { 19 } + scalar("renderQueueOffsetNumber", 0.0) as i32;
    material.shade = factor("shadeColorFactor").unwrap_or([0.0; 3]);
    material.shade_map = ext.get("shadeMultiplyTexture").and_then(|t| tex(glb, t, true, 1.0));
    material.shading_shift = scalar("shadingShiftFactor", 0.0) as f32;
    material.shading_toony = scalar("shadingToonyFactor", 0.9) as f32;
    material.matcap = ext.get("matcapTexture").and_then(|t| tex(glb, t, true, 1.0));
    material.matcap_color = factor("matcapFactor").unwrap_or([1.0; 3]);
    material.rim_color = factor("parametricRimColorFactor").unwrap_or([0.0; 3]);
    material.rim_map = ext.get("rimMultiplyTexture").and_then(|t| tex(glb, t, true, 1.0));
    material.rim_lighting_mix = scalar("rimLightingMixFactor", 1.0) as f32;
    material.rim_fresnel_power = scalar("parametricRimFresnelPowerFactor", 5.0) as f32;
    material.rim_lift = scalar("parametricRimLiftFactor", 0.0) as f32;
    material.outline = Some(Outline {
        width: scalar("outlineWidthFactor", 0.0) as f32,
        mode: match ext.get("outlineWidthMode").and_then(Value::as_str) {
            Some("worldCoordinates") => OutlineWidth::World,
            Some("screenCoordinates") => OutlineWidth::Screen,
            _ => OutlineWidth::None,
        },
        width_map: ext.get("outlineWidthMultiplyTexture").and_then(|t| tex(glb, t, false, 1.0)),
        color: factor("outlineColorFactor").unwrap_or([0.0; 3]),
        lighting_mix: scalar("outlineLightingMixFactor", 1.0) as f32,
    });
    material
}

/// A VRM 0.x material from its `materialProperties`, as three-vrm converts it (`VRMMaterialsV0CompatPlugin`):
/// Unity's floats and textures, in gamma, into the 1.0 shape.
fn from_v0(glb: &Glb, all: &[Value], props: &Value, def: &Value) -> Material {
    let shader = props.get("shader").and_then(Value::as_str).unwrap_or("");
    // VRM_USE_GLTFSHADER, or a shader nobody knows: the glTF material as it is
    if !shader.starts_with("VRM/Unlit") && shader != "VRM/MToon" {
        return from_gltf(glb, def);
    }
    let unlit = shader.starts_with("VRM/Unlit");
    let number = |key: &str, default: f64| props.pointer(&format!("/floatProperties/{key}")).and_then(Value::as_f64).unwrap_or(default);
    // Unity's colors are in gamma
    let gamma = |v: [f64; 4]| [v[0].powf(2.2) as f32, v[1].powf(2.2) as f32, v[2].powf(2.2) as f32, v[3] as f32];
    let vector = |key: &str, default: [f64; 4]| gamma(array(props.pointer(&format!("/vectorProperties/{key}")), 4).map_or(default, |v| [v[0], v[1], v[2], v[3]]));
    let on = |key: &str| props.pointer(&format!("/keywordMap/{key}")).is_some_and(|v| v.as_f64().is_none_or(|n| n != 0.0) && v.as_bool() != Some(false) && !v.is_null());
    // how Unity lays the main texture out, as a glTF transform (`_portTextureTransform`)
    let layout = props.pointer("/vectorProperties/_MainTex").and_then(Value::as_array).map(|t| {
        let at = |i: usize, default: f64| t.get(i).and_then(Value::as_f64).unwrap_or(default);
        let scale = [at(2, 1.0), at(3, 1.0)];
        transform([at(0, 0.0), 1.0 - scale[1] - at(1, 0.0)], 0.0, scale)
    });
    let texture = |key: &str, srgb: bool, scale: f64| -> Option<Tex> {
        let index = props.pointer(&format!("/textureProperties/{key}"))?;
        let mut t = tex(glb, &json!({ "index": index }), srgb, scale)?;
        t.transform = layout.or(t.transform);
        Some(t)
    };
    let z_write_shader = shader == "VRM/UnlitTransparentZWrite";
    let (transparent, cutoff, z_write) = if unlit {
        (shader == "VRM/UnlitTransparent" || z_write_shader, shader == "VRM/UnlitCutout", z_write_shader)
    } else {
        (on("_ALPHABLEND_ON"), on("_ALPHATEST_ON"), number("_ZWrite", 0.0) == 1.0)
    };
    let alpha = if transparent { Alpha::Blend } else if cutoff { Alpha::Mask(number("_Cutoff", 0.5) as f32) } else { Alpha::Opaque };
    let z_write = z_write && matches!(alpha, Alpha::Blend);
    let mut material = Material::gltf(glb, def);
    // the conversion replaces the glTF of it: its extensions, its metalness and its roughness
    material.emissive_strength = 1.0;
    material.metalness = 0.0;
    material.roughness = 0.0;
    material.mr_map = None;
    material.kind = Kind::MToon;
    material.color = vector("_Color", [1.0, 1.0, 1.0, 1.0]);
    material.map = texture("_MainTex", true, 1.0);
    material.alpha = alpha;
    material.depth_write = !matches!(alpha, Alpha::Blend) || z_write;
    material.double_sided = number("_CullMode", 2.0) == 0.0;
    material.render_order = if z_write { 0 } else { 19 } + render_order_offset(all, props);
    material.shade = vector("_ShadeColor", [0.97, 0.81, 0.86, 1.0])[..3].try_into().expect("three");
    material.shade_map = texture("_ShadeTexture", true, 1.0);
    material.emissive = vector("_EmissionColor", [0.0, 0.0, 0.0, 1.0])[..3].try_into().expect("three");
    material.emissive_map = texture("_EmissionMap", true, 1.0);
    material.normal = texture("_BumpMap", false, number("_BumpScale", 1.0));
    if unlit {
        // an unlit 0.x surface is a lit one whose shade is its own color
        material.shade = material.color[..3].try_into().expect("three");
        material.shade_map = material.map.clone();
        material.emissive = [0.0; 3];
        material.emissive_map = None;
        material.normal = None;
        return material;
    }
    let (shift, mut toony) = (number("_ShadeShift", 0.0), number("_ShadeToony", 0.9));
    toony += (1.0 - toony) * (0.5 + 0.5 * shift);
    material.shading_toony = toony as f32;
    material.shading_shift = (-shift - (1.0 - toony)) as f32;
    material.matcap = texture("_SphereAdd", true, 1.0);
    material.rim_color = vector("_RimColor", [0.0, 0.0, 0.0, 1.0])[..3].try_into().expect("three");
    material.rim_map = texture("_RimTexture", true, 1.0);
    material.rim_lighting_mix = number("_RimLightingMix", 0.0) as f32;
    material.rim_fresnel_power = number("_RimFresnelPower", 1.0) as f32;
    material.rim_lift = number("_RimLift", 0.0) as f32;
    material.outline = Some(Outline {
        width: (0.01 * number("_OutlineWidth", 0.0)) as f32,
        mode: match number("_OutlineWidthMode", 0.0) as u32 {
            1 => OutlineWidth::World,
            2 => OutlineWidth::Screen,
            _ => OutlineWidth::None,
        },
        width_map: texture("_OutlineWidthTexture", false, 1.0),
        color: vector("_OutlineColor", [0.0, 0.0, 0.0, 1.0])[..3].try_into().expect("three"),
        lighting_mix: if number("_OutlineColorMode", 0.0) == 1.0 { number("_OutlineLightingMix", 1.0) as f32 } else { 0.0 },
    });
    material
}

/// How far a transparent 0.x surface is moved in the drawing order, by where Unity drew it
/// (`_populateRenderQueueMap`, `_v0ParseRenderQueue`).
fn render_order_offset(all: &[Value], props: &Value) -> i32 {
    fn shader(p: &Value) -> &str {
        p.get("shader").and_then(Value::as_str).unwrap_or("")
    }
    let transparent = |p: &Value| p.pointer("/keywordMap/_ALPHABLEND_ON").is_some() || shader(p).starts_with("VRM/UnlitTransparent");
    let z_write = |p: &Value| p.pointer("/floatProperties/_ZWrite").and_then(Value::as_f64) == Some(1.0) || shader(p) == "VRM/UnlitTransparentZWrite";
    let queue = |p: &Value| p.get("renderQueue").and_then(Value::as_f64);
    // the queues its transparent surfaces are drawn at, the smallest first
    let queues = |with_write: bool| -> Vec<f64> {
        let mut queues: Vec<f64> = all.iter().filter(|p| transparent(p) && z_write(p) == with_write).filter_map(queue).collect();
        queues.sort_by(|a, b| a.partial_cmp(b).expect("numbers"));
        queues.dedup();
        queues
    };
    if !transparent(props) {
        return 0;
    }
    let place = queue(props).and_then(|q| {
        if z_write(props) {
            queues(true).iter().position(|x| *x == q).map(|i| (i as i32).min(9))
        } else {
            let queues = queues(false);
            queues.iter().position(|x| *x == q).map(|i| (i as i32 - queues.len() as i32 + 1).clamp(-9, 0))
        }
    });
    place.unwrap_or(0)
}

/// A texture out of a glTF texture info (`assignTexture`, `extendTexture`).
fn tex(glb: &Glb, info: &Value, srgb: bool, scale: f64) -> Option<Tex> {
    let texture = glb.list("textures").get(info.get("index").and_then(Value::as_u64)? as usize)?;
    let sampler = texture.get("sampler").and_then(Value::as_u64).and_then(|s| glb.list("samplers").get(s as usize));
    // undefined filters are linear all through, with mipmaps; undefined wraps repeat
    let filtering = sampler.map_or(Filtering::LINEAR, |s| {
        let at = |key: &str| s.get(key).and_then(Value::as_u64);
        let wrap = |key: &str| match at(key) {
            Some(33071) => Wrap::Clamp,
            Some(33648) => Wrap::Mirror,
            _ => Wrap::Repeat,
        };
        let (min, mip) = match at("minFilter") {
            Some(9728) => (Filter::Nearest, None),
            Some(9729) => (Filter::Linear, None),
            Some(9984) => (Filter::Nearest, Some(Filter::Nearest)),
            Some(9985) => (Filter::Linear, Some(Filter::Nearest)),
            Some(9986) => (Filter::Nearest, Some(Filter::Linear)),
            _ => (Filter::Linear, Some(Filter::Linear)),
        };
        Filtering { mag: if at("magFilter") == Some(9728) { Filter::Nearest } else { Filter::Linear }, min, mip, wrap_s: wrap("wrapS"), wrap_t: wrap("wrapT") }
    });
    let t = info.pointer("/extensions/KHR_texture_transform");
    Some(Tex {
        image: texture.get("source").and_then(Value::as_u64)? as usize,
        set: info.get("texCoord").and_then(Value::as_u64).unwrap_or(0) as u32,
        transform: t.map(|t| {
            transform(
                array(t.get("offset"), 2).map_or([0.0, 0.0], |v| [v[0], v[1]]),
                t.get("rotation").and_then(Value::as_f64).unwrap_or(0.0),
                array(t.get("scale"), 2).map_or([1.0, 1.0], |v| [v[0], v[1]]),
            )
        }),
        srgb,
        filtering,
        normal_scale: scale as f32,
    })
}

/// `setUvTransform`: an offset, a turn and a scale, column-major as three keeps it.
fn transform(offset: [f64; 2], rotation: f64, scale: [f64; 2]) -> [f64; 9] {
    let (sin, cos) = (rotation.sin(), rotation.cos());
    [scale[0] * cos, -scale[1] * sin, 0.0, scale[0] * sin, scale[1] * cos, 0.0, offset[0], offset[1], 1.0]
}
