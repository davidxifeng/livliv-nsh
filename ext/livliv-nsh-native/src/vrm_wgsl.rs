//! The shaders a VRM is drawn with: three.js's vertex chain (its skinning, its
//! normals) and its materials' fragment sums as r186 writes them, in WGSL: MToon
//! (and its outline), the standard material, and unlit. The same sums in the
//! same order, so a pixel comes out where the web player's does.

/// What every draw knows: the camera, and the light (`DirectionalLight` at `(1, 1, 1)`, white at π; ambient 0.6).
pub const FRAME: &str = r#"
struct Frame {
    projection: mat4x4f,
    light: vec4f,
    light_color: vec4f,
    ambient: vec4f,
    proj: vec4f,
};
@group(0) @binding(0) var<uniform> frame: Frame;
"#;

/// What one surface knows: where its node stands, and its skin.
pub const DRAW: &str = r#"
struct Draw {
    model_view: mat4x4f,
    normal_matrix: mat4x4f,
    bind_inverse: mat4x4f,
    flags: vec4u,
    morph: vec4u,
};
@group(1) @binding(0) var<uniform> draw: Draw;
@group(1) @binding(1) var<storage, read> bones: array<mat4x4f>;
@group(1) @binding(2) var<storage, read> morph_weights: array<f32>;
@group(1) @binding(3) var<storage, read> deltas: array<f32>;
"#;

/// What a material is: every field the three kinds share or own, and its textures.
pub const MATERIAL: &str = r#"
struct Mat {
    color: vec4f,
    shade: vec4f,
    factors: vec4f,
    rim: vec4f,
    rim2: vec4f,
    emissive: vec4f,
    outline: vec4f,
    pbr: vec4f,
    has: vec4u,
    uv_map: mat3x3f,
    uv_normal: mat3x3f,
    uv_emissive: mat3x3f,
    uv_shade: mat3x3f,
    uv_rim: mat3x3f,
    uv_outline: mat3x3f,
    uv_mr: mat3x3f,
    matcap: vec4f,
};
@group(2) @binding(0) var<uniform> mat: Mat;
@group(2) @binding(1) var map_sampler: sampler;
@group(2) @binding(2) var map_tex: texture_2d<f32>;
@group(2) @binding(3) var normal_sampler: sampler;
@group(2) @binding(4) var normal_tex: texture_2d<f32>;
@group(2) @binding(5) var emissive_sampler: sampler;
@group(2) @binding(6) var emissive_tex: texture_2d<f32>;
@group(2) @binding(7) var shade_sampler: sampler;
@group(2) @binding(8) var shade_tex: texture_2d<f32>;
@group(2) @binding(9) var matcap_sampler: sampler;
@group(2) @binding(10) var matcap_tex: texture_2d<f32>;
@group(2) @binding(11) var rim_sampler: sampler;
@group(2) @binding(12) var rim_tex: texture_2d<f32>;
@group(2) @binding(13) var mr_sampler: sampler;
@group(2) @binding(14) var mr_tex: texture_2d<f32>;
@group(2) @binding(15) var outline_sampler: sampler;
@group(2) @binding(16) var outline_tex: texture_2d<f32>;
@group(2) @binding(17) var dfg_sampler: sampler;
@group(2) @binding(18) var dfg_tex: texture_2d<f32>;
"#;

/// The vertex shader: `begin_vertex`, `skinning_vertex`, `skinnormal_vertex`, `defaultnormal_vertex`,
/// `project_vertex`, and MToon's outline.
pub const VERTEX: &str = r#"
struct Out {
    @builtin(position) pos: vec4f,
    @location(0) view: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv0: vec2f,
    @location(3) uv1: vec2f,
    @location(4) outline_uv: vec2f,
};

fn transformed(m: mat3x3f, uv: vec2f) -> vec2f {
    return (m * vec3f(uv, 1.0)).xy;
}

@vertex
fn vs(@location(0) position: vec3f, @location(1) attribute_normal: vec3f, @location(2) uv0: vec2f, @location(3) uv1: vec2f, @location(4) joints: vec4u, @location(5) weights: vec4f, @builtin(vertex_index) vertex_index: u32) -> Out {
    var out: Out;
    var position_now = position;
    // the morph targets, before the skin (three's `begin_vertex` and `morphtarget_vertex`)
    let morph_count = min(draw.morph.x, arrayLength(&morph_weights));
    if (morph_count > 0u) {
        for (var i = 0u; i < morph_count; i++) {
            let w = morph_weights[i];
            if (w != 0.0) {
                let at = (i * draw.morph.y + vertex_index) * 3u;
                position_now += w * vec3f(deltas[at], deltas[at + 1u], deltas[at + 2u]);
            }
        }
    }
    var object_normal = attribute_normal;
    if (draw.flags.x == 1u) {
        let last = arrayLength(&bones) - 1u;
        let bone_x = bones[min(joints.x, last)];
        let bone_y = bones[min(joints.y, last)];
        let bone_z = bones[min(joints.z, last)];
        let bone_w = bones[min(joints.w, last)];
        let corner = vec4f(position_now, 1.0);
        let skinned = bone_x * corner * weights.x + bone_y * corner * weights.y + bone_z * corner * weights.z + bone_w * corner * weights.w;
        position_now = (draw.bind_inverse * skinned).xyz;
        let skin_matrix = draw.bind_inverse * (bone_x * weights.x + bone_y * weights.y + bone_z * weights.z + bone_w * weights.w);
        object_normal = (skin_matrix * vec4f(attribute_normal, 0.0)).xyz;
    }
    // an MToon surface normalizes its normal before the view (its outline needs it so)
    if (u32(mat.pbr.z) == 0u) {
        object_normal = normalize(object_normal);
    }
    let transformed_normal = (draw.normal_matrix * vec4f(object_normal, 0.0)).xyz;
    out.normal = normalize(transformed_normal);
    let mv_position = draw.model_view * vec4f(position_now, 1.0);
    out.view = -mv_position.xyz;
    out.uv0 = uv0;
    out.uv1 = uv1;
    let outline_uv = transformed(mat.uv_outline, uv0);
    out.outline_uv = outline_uv;
    var clip = frame.projection * mv_position;
    if (draw.flags.y == 1u) {
        let world_normal_length = length(transformed_normal);
        var offset = mat.rim2.w * world_normal_length * object_normal;
        if ((mat.has.x & 128u) != 0u) {
            offset = offset * textureSampleLevel(outline_tex, outline_sampler, outline_uv, 0.0).g;
        }
        if (draw.flags.z == 1u) {
            offset = offset * (out.view.z / frame.proj.x);
        }
        clip = frame.projection * (draw.model_view * vec4f(offset + position_now, 1.0));
        // GL's depth is half of WebGPU's: three's 1E-6 there is 5E-7 here
        clip.z = clip.z + 5.0E-7 * clip.w;
    }
    out.pos = clip;
    return out;
}
"#;

/// What the fragments share: three's `common`, its normal maps, and the sRGB output.
pub const COMMON: &str = r#"
const PI: f32 = 3.141592653589793;
const RECIPROCAL_PI: f32 = 0.3183098861837907;
const EPSILON: f32 = 1e-6;

fn saturate(a: f32) -> f32 {
    return clamp(a, 0.0, 1.0);
}

fn pow2(x: f32) -> f32 {
    return x * x;
}

// getTangentFrame: per-pixel tangent space normal mapping
fn get_tangent_frame(eye_pos: vec3f, surf_norm: vec3f, uv: vec2f) -> mat3x3f {
    let q0 = dpdx(eye_pos);
    let q1 = dpdy(eye_pos);
    let st0 = dpdx(uv);
    let st1 = dpdy(uv);
    let n = surf_norm;
    let q1perp = cross(q1, n);
    let q0perp = cross(n, q0);
    let t = q1perp * st0.x + q0perp * st1.x;
    let b = q1perp * st0.y + q0perp * st1.y;
    let det = max(dot(t, t), dot(b, b));
    let scale = select(1.0 / sqrt(det), 0.0, det == 0.0);
    return mat3x3f(t * scale, b * scale, n);
}

// linearToOutputTexel, sRGB
fn to_srgb(c: vec4f) -> vec4f {
    let low = c.rgb * 12.92;
    let high = pow(c.rgb, vec3f(0.41666)) * 1.055 - vec3f(0.055);
    return vec4f(select(low, high, c.rgb > vec3f(0.0031308)), c.a);
}
"#;

/// MToon's fragment: toon shade, rim light, emission, and the outline's color.
pub const MTOON: &str = r#"
@fragment
fn fs_mtoon(in: Out, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let uv = in.uv0;
    let with_map = (mat.has.x & 1u) != 0u;
    let sampled = textureSample(map_tex, map_sampler, transformed(mat.uv_map, uv));
    let diffuse = select(mat.color, mat.color * sampled, with_map);
    if (mat.factors.z > 0.0 && diffuse.a < mat.factors.z) {
        discard;
    }
    let face = select(-1.0, 1.0, front);
    var normal: vec3f;
    if (draw.flags.w == 1u) {
        // the framebuffer's y runs down here, where GL's runs up: the cross product turns the other way
        normal = normalize(cross(dpdy(in.view), dpdx(in.view)));
    } else {
        normal = normalize(in.normal);
        if (mat.pbr.w == 1.0) {
            normal = normal * face;
        }
    }
    var emissive = mat.emissive.rgb * mat.factors.y;
    if ((mat.has.x & 4u) != 0u) {
        emissive = emissive * textureSample(emissive_tex, emissive_sampler, transformed(mat.uv_emissive, uv)).rgb;
    }
    if ((mat.has.x & 2u) != 0u) {
        let map_uv = transformed(mat.uv_normal, uv);
        var tbn = get_tangent_frame(-in.view, normal, map_uv);
        if (mat.pbr.w == 1.0 && draw.flags.w == 0u) {
            tbn[0] = tbn[0] * face;
            tbn[1] = tbn[1] * face;
        }
        let scale = mat.emissive.w;
        var map_n = textureSample(normal_tex, normal_sampler, map_uv).xyz * 2.0 - 1.0;
        map_n = vec3f(map_n.x * scale, map_n.y * (-scale), map_n.z);
        normal = normalize(tbn * map_n);
    }
    // the outline is lit from the other side
    if (draw.flags.y == 1u) {
        normal = -normal;
    }
    var shade = mat.shade.rgb;
    if ((mat.has.x & 8u) != 0u) {
        shade = shade * textureSample(shade_tex, shade_sampler, transformed(mat.uv_shade, uv)).rgb;
    }
    // -- lighting: one directional light, and the ambient
    let dot_nl = clamp(dot(normal, frame.light.xyz), -1.0, 1.0);
    var shading = dot_nl + mat.factors.x;
    let low = -1.0 + mat.shade.w;
    shading = clamp((shading - low) / ((1.0 - mat.shade.w) - low), 0.0, 1.0);
    let direct_specular = frame.light_color.rgb + frame.ambient.rgb;
    let direct_diffuse = frame.light_color.rgb * (RECIPROCAL_PI * mix(shade, diffuse.rgb, shading));
    let indirect_diffuse = frame.ambient.rgb * (RECIPROCAL_PI * diffuse.rgb);
    var col = direct_diffuse + indirect_diffuse;
    // -- rim lighting
    let view_dir = normalize(in.view);
    let rim_mix = mix(vec3f(1.0), direct_specular, mat.rim.w);
    let rim = mat.rim.rgb * pow(saturate(1.0 - dot(view_dir, normal) + mat.rim2.y), mat.rim2.x);
    var lit_rim = rim;
    if ((mat.has.x & 16u) != 0u) {
        let x = normalize(vec3f(view_dir.z, 0.0, -view_dir.x));
        let y = cross(view_dir, x);
        let sphere_uv = 0.5 + 0.5 * vec2f(dot(x, normal), -dot(y, normal));
        lit_rim = lit_rim + mat.matcap.rgb * textureSample(matcap_tex, matcap_sampler, sphere_uv).rgb;
    }
    if ((mat.has.x & 32u) != 0u) {
        lit_rim = lit_rim * textureSample(rim_tex, rim_sampler, transformed(mat.uv_rim, uv)).rgb;
    }
    col = col + rim_mix * lit_rim;
    // -- emission
    col = col + emissive;
    if (draw.flags.y == 1u) {
        col = mat.outline.rgb * mix(vec3f(1.0), col, mat.rim2.z);
    }
    let alpha = select(1.0, diffuse.a, mat.factors.w == 1.0);
    return to_srgb(vec4f(col, alpha));
}
"#;

/// The standard material's fragment: three's GGX, with the DFG LUT for what a rough surface scatters.
pub const STANDARD: &str = r#"
fn f_schlick(f0: vec3f, f90: f32, dot_vh: f32) -> vec3f {
    let fresnel = exp2((-5.55473 * dot_vh - 6.98316) * dot_vh);
    return f0 * (1.0 - fresnel) + (f90 * fresnel);
}

fn v_ggx_smith_correlated(alpha: f32, dot_nl: f32, dot_nv: f32) -> f32 {
    let a2 = pow2(alpha);
    let gv = dot_nl * sqrt(a2 + (1.0 - a2) * pow2(dot_nv));
    let gl = dot_nv * sqrt(a2 + (1.0 - a2) * pow2(dot_nl));
    return 0.5 / max(gv + gl, EPSILON);
}

fn d_ggx(alpha: f32, dot_nh: f32) -> f32 {
    let a2 = pow2(alpha);
    let denom = pow2(dot_nh) * (a2 - 1.0) + 1.0;
    return RECIPROCAL_PI * a2 / pow2(denom);
}

fn brdf_ggx(light_dir: vec3f, view_dir: vec3f, normal: vec3f, f0: vec3f, f90: f32, roughness: f32) -> vec3f {
    let alpha = pow2(roughness);
    let half_dir = normalize(light_dir + view_dir);
    let dot_nl = saturate(dot(normal, light_dir));
    let dot_nv = saturate(dot(normal, view_dir));
    let dot_nh = saturate(dot(normal, half_dir));
    let dot_vh = saturate(dot(view_dir, half_dir));
    let f = f_schlick(f0, f90, dot_vh);
    let v = v_ggx_smith_correlated(alpha, dot_nl, dot_nv);
    let d = d_ggx(alpha, dot_nh);
    return f * (v * d);
}

@fragment
fn fs_standard(in: Out, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let with_map = (mat.has.x & 1u) != 0u;
    let sampled = textureSample(map_tex, map_sampler, transformed(mat.uv_map, select(in.uv0, in.uv1, (mat.has.y & 1u) != 0u)));
    let diffuse = select(mat.color, mat.color * sampled, with_map);
    if (mat.factors.z > 0.0 && diffuse.a < mat.factors.z) {
        discard;
    }
    let face = select(-1.0, 1.0, front);
    var normal: vec3f;
    if (draw.flags.w == 1u) {
        normal = normalize(cross(dpdy(in.view), dpdx(in.view)));
    } else {
        normal = normalize(in.normal);
        if (mat.pbr.w == 1.0) {
            normal = normal * face;
        }
    }
    let view_dir = normalize(in.view);
    var emissive = mat.emissive.rgb * mat.factors.y;
    if ((mat.has.x & 4u) != 0u) {
        emissive = emissive * textureSample(emissive_tex, emissive_sampler, transformed(mat.uv_emissive, select(in.uv0, in.uv1, (mat.has.y & 4u) != 0u))).rgb;
    }
    let roughness_texel = textureSample(mr_tex, mr_sampler, transformed(mat.uv_mr, select(in.uv0, in.uv1, (mat.has.y & 64u) != 0u)));
    let with_mr = (mat.has.x & 64u) != 0u;
    let roughness_factor = mat.pbr.y * select(1.0, roughness_texel.g, with_mr);
    let metalness_factor = mat.pbr.x * select(1.0, roughness_texel.b, with_mr);
    let non_perturbed = normal;
    if ((mat.has.x & 2u) != 0u) {
        let map_uv = transformed(mat.uv_normal, select(in.uv0, in.uv1, (mat.has.y & 2u) != 0u));
        var tbn = get_tangent_frame(-in.view, normal, map_uv);
        if (mat.pbr.w == 1.0) {
            tbn[0] = tbn[0] * face;
            tbn[1] = tbn[1] * face;
        }
        let scale = mat.emissive.w;
        var map_n = textureSample(normal_tex, normal_sampler, map_uv).xyz * 2.0 - 1.0;
        map_n = vec3f(map_n.x * scale, map_n.y * (-scale), map_n.z);
        normal = normalize(tbn * map_n);
    }
    // -- the material (lights_physical_fragment)
    let diffuse_contribution = diffuse.rgb * (1.0 - metalness_factor);
    let dxy = max(abs(dpdx(non_perturbed)), abs(dpdy(non_perturbed)));
    let geometry_roughness = max(max(dxy.x, dxy.y), dxy.z);
    var roughness = max(roughness_factor, 0.0525);
    roughness = roughness + geometry_roughness;
    roughness = min(roughness, 1.0);
    let specular_color = vec3f(0.04);
    let specular_blended = mix(specular_color, diffuse.rgb, metalness_factor);
    let specular_f90 = 1.0;
    let dfg = textureSample(dfg_tex, dfg_sampler, vec2f(roughness, saturate(dot(normal, view_dir)))).rg;
    let ess = dfg.x + dfg.y;
    let compensation = vec3f(1.0) + specular_blended * (1.0 / ess - 1.0);
    // -- the directional light (RE_Direct_Physical)
    let light_dir = frame.light.xyz;
    let dot_nl = saturate(dot(normal, light_dir));
    let irradiance = dot_nl * frame.light_color.rgb;
    let specular = brdf_ggx(light_dir, view_dir, normal, specular_blended, specular_f90, roughness);
    let direct_specular = irradiance * specular * compensation;
    let half_dir = normalize(light_dir + view_dir);
    let dot_vh = saturate(dot(view_dir, half_dir));
    let f = f_schlick(specular_color, specular_f90, dot_vh);
    let direct_diffuse = irradiance * (RECIPROCAL_PI * diffuse_contribution) * (1.0 - f);
    // -- the ambient (RE_IndirectDiffuse_Physical), and what a rough surface scatters of it
    let fss_ess = specular_color * dfg.x + specular_f90 * dfg.y;
    let ems = 1.0 - ess;
    let favg = specular_color + (1.0 - specular_color) * 0.047619;
    let fms = fss_ess * favg / (1.0 - ems * favg);
    let single = fss_ess;
    let multi = fms * ems;
    let indirect = frame.ambient.rgb * (RECIPROCAL_PI * diffuse_contribution) * (1.0 - single - multi);
    let outgoing = direct_diffuse + indirect + direct_specular + emissive;
    let alpha = select(1.0, diffuse.a, mat.factors.w == 1.0);
    return to_srgb(vec4f(outgoing, alpha));
}
"#;

/// Unlit: the color as it is (`MeshBasicMaterial`).
pub const UNLIT: &str = r#"
@fragment
fn fs_unlit(in: Out) -> @location(0) vec4f {
    let with_map = (mat.has.x & 1u) != 0u;
    let sampled = textureSample(map_tex, map_sampler, transformed(mat.uv_map, select(in.uv0, in.uv1, (mat.has.y & 1u) != 0u)));
    let diffuse = select(mat.color, mat.color * sampled, with_map);
    if (mat.factors.z > 0.0 && diffuse.a < mat.factors.z) {
        discard;
    }
    let alpha = select(1.0, diffuse.a, mat.factors.w == 1.0);
    return to_srgb(vec4f(diffuse.rgb, alpha));
}
"#;

/// A mipmap level out of the one before it: the 2x2 average, as a GPU's `generateMipmap` takes it.
pub const MIPMAP: &str = r#"
struct Out {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
};

@vertex
fn vs(@builtin(vertex_index) index: u32) -> Out {
    var positions = array<vec2f, 3>(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    var out: Out;
    out.pos = vec4f(positions[index], 0.0, 1.0);
    out.uv = positions[index] * vec2f(0.5, 0.5) + vec2f(0.5, 0.5);
    return out;
}

@group(0) @binding(0) var samp: sampler;
@group(0) @binding(1) var tex: texture_2d<f32>;

@fragment
fn fs(in: Out) -> @location(0) vec4f {
    return textureSample(tex, samp, in.uv);
}
"#;
