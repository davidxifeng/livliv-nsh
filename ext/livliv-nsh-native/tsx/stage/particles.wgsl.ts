/** Built-in GPU ambient / seasonal particle effects rendered above the avatar surface. */
export type StageEffectKind =
  | "none"
  | "sakura"
  | "confetti"
  | "snow"
  | "maple"
  | "hearts"
  | "sparkles";

export const STAGE_EFFECT_MODES: Record<StageEffectKind, number> = {
  none: 0,
  sakura: 1,
  snow: 2,
  maple: 3,
  confetti: 4,
  hearts: 5,
  sparkles: 6,
};

/**
 * 60fps WGSL procedural particle overlay shader for NSH `<Shader>`.
 * Supports:
 * - mode 1: sakura (樱吹雪) — 3D-tumbling notched cherry blossom petals
 * - mode 2: snow (落雪) — 6-fold crystalline snowflakes + soft bokeh orbs
 * - mode 3: maple (枫叶) — 5-lobed palmate autumn maple leaves
 * - mode 4: confetti (撒花) — colorful festive tumbling ribbons & confetti
 * - mode 5: hearts (心动) — buoyant glowing hearts framing the avatar
 * - mode 6: sparkles (星光) — twinkling 4-point diamond stars & fireflies
 */
export const STAGE_PARTICLE_SHADER_WGSL = /* wgsl */ `
struct Uniforms {
  mode: f32,
  intensity: f32,
  dark: f32,
  _pad: f32,
}

fn h11(p: f32) -> f32 {
  return fract(sin(p * 127.1 + 311.7) * 43758.5453123);
}

fn rot2(p: vec2f, a: f32) -> vec2f {
  let c = cos(a);
  let s = sin(a);
  return vec2f(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn sd_sakura_petal(q: vec2f, r: f32) -> f32 {
  var p = q / r;
  p.x = abs(p.x);
  // Gently tapered petal with a delicate V-notch at the top tip.
  let width = 0.56 * (1.0 - 0.34 * p.y) * smoothstep(-1.05, -0.25, p.y);
  let tip_notch = 0.24 * exp(-p.x * 5.2) * smoothstep(0.25, 0.95, p.y);
  let ellipse = length(vec2f(p.x / max(width, 0.14), (p.y - 0.04) / 0.96)) - 1.0;
  return (ellipse + tip_notch) * r;
}

fn sd_snowflake(q: vec2f, r: f32) -> f32 {
  let p = q / r;
  let d = length(p);
  let a = atan2(p.y, p.x);
  let arm = abs(cos(a * 3.0));
  let star_r = 0.34 + 0.66 * pow(arm, 4.0);
  let branch = 0.12 * pow(abs(cos(a * 6.0)), 6.0) * smoothstep(0.35, 0.72, d);
  return (d - (star_r + branch)) * r;
}

fn sd_maple_leaf(q: vec2f, r: f32) -> f32 {
  var p = q / r;
  p.x = abs(p.x);
  // Fuller 5-lobe palmate Japanese maple leaf silhouette with compact stem.
  let a = atan2(p.x, -p.y);
  let rad = length(p);
  let main_lobe = 0.98 * exp(-pow(a / 0.42, 2.0));
  let mid_lobe = 0.88 * exp(-pow((a - 0.94) / 0.36, 2.0));
  let base_lobe = 0.58 * exp(-pow((a - 1.72) / 0.34, 2.0));
  let palm = 0.34 * smoothstep(2.1, 0.8, a);
  let serrate = 0.045 * sin(a * 20.0) * smoothstep(0.15, 1.8, a);
  let bound = max(max(max(main_lobe, mid_lobe), base_lobe), palm) + serrate;
  let leaf_d = (rad - bound) * 0.78;
  // Compact slender stem at bottom.
  let stem_d = max(abs(p.x) - 0.048, max(p.y - 0.68, 0.14 - p.y));
  return min(leaf_d, stem_d) * r;
}

fn sd_heart(q: vec2f, r: f32) -> f32 {
  var p = vec2f(abs(q.x), -q.y + r * 0.36) / r;
  if (p.y + p.x > 1.0) {
    return (length(p - vec2f(0.25, 0.75)) - 0.35355) * r;
  }
  let a = length(p - vec2f(0.0, 1.0));
  let m = 0.5 * max(p.x + p.y, 0.0);
  let b = length(p - vec2f(m, m));
  let s = select(-1.0, 1.0, p.x - p.y > 0.0);
  return min(a, b) * s * r;
}

fn sd_sparkle(q: vec2f, r: f32) -> f32 {
  let p = abs(q) / r;
  let cross = min(
    length(vec2f(p.x * 4.2, p.y)),
    length(vec2f(p.x, p.y * 4.2))
  ) - 0.95;
  let core = length(p) - 0.32;
  return min(cross * 0.45, core) * r;
}

fn confetti_palette(idx: f32) -> vec3f {
  let k = i32(floor(idx * 5.0)) % 5;
  if (k == 0) { return vec3f(0.98, 0.38, 0.48); }
  if (k == 1) { return vec3f(0.99, 0.76, 0.20); }
  if (k == 2) { return vec3f(0.22, 0.80, 0.64); }
  if (k == 3) { return vec3f(0.32, 0.66, 0.98); }
  return vec3f(0.74, 0.48, 0.98);
}

fn maple_palette(idx: f32) -> vec3f {
  let k = i32(floor(idx * 4.0)) % 4;
  if (k == 0) { return vec3f(0.86, 0.20, 0.14); }
  if (k == 1) { return vec3f(0.94, 0.36, 0.12); }
  if (k == 2) { return vec3f(0.95, 0.56, 0.14); }
  return vec3f(0.76, 0.14, 0.18);
}

fn shade(uv: vec2f) -> vec4f {
  let mode = i32(round(uniforms.mode));
  let intensity = clamp(uniforms.intensity, 0.0, 1.5);
  if (mode <= 0 || intensity <= 0.001) {
    return vec4f(0.0);
  }

  let size = max(nsh.size, vec2f(1.0));
  let aspect = size.x / size.y;
  let p = vec2f(uv.x * aspect, uv.y);
  let t = nsh.time;
  let is_dark = uniforms.dark;
  let aa = 1.6 / max(size.y, 1.0);

  var premul = vec3f(0.0);
  var accum_a = 0.0;
  let count = clamp(i32(round(24.0 * intensity)), 3, 30);

  for (var i: i32 = 0; i < 30; i = i + 1) {
    if (i >= count) {
      break;
    }
    let fi = f32(i);
    let s1 = h11(fi * 1.37 + 0.11);
    let s2 = h11(fi * 2.91 + 7.13);
    let s3 = h11(fi * 5.23 + 19.7);
    let s4 = h11(fi * 8.17 + 41.3);
    let depth = mix(0.45, 1.0, s3);

    var col = vec3f(1.0);
    var alpha = 0.0;

    if (mode == 1) {
      // Sakura (樱吹雪): graceful diagonal breeze with fluttering notched petals.
      let speed = mix(0.075, 0.165, depth);
      let y = fract(s2 + t * speed) * 1.24 - 0.12;
      let drift_x = s1 * aspect + t * mix(0.045, 0.11, depth) + sin(t * (1.2 + s4 * 1.4) + fi) * 0.075;
      let x = fract(drift_x / (aspect + 0.24)) * (aspect + 0.24) - 0.12;
      let rad = mix(0.011, 0.023, depth);
      let diff = p - vec2f(x, y);
      let cull = rad * 1.6 + aa;
      if (dot(diff, diff) > cull * cull) {
        continue;
      }
      var q = rot2(diff, t * (0.9 + s4 * 1.4) * select(-1.0, 1.0, s1 > 0.5) + fi * 2.1);
      let tumble = max(0.32, abs(cos(t * (1.7 + s2 * 1.6) + fi * 1.9)));
      q.x = q.x / tumble;
      let d = sd_sakura_petal(q, rad);
      let cov = 1.0 - smoothstep(-aa, aa, d);
      let edge_fade = smoothstep(-0.10, 0.08, y) * (1.0 - smoothstep(0.92, 1.10, y));
      let grad = clamp((q.y / rad) * 0.5 + 0.5, 0.0, 1.0);
      col = mix(vec3f(0.99, 0.62, 0.76), vec3f(1.0, 0.93, 0.96), grad);
      alpha = cov * edge_fade * mix(0.55, 0.92, depth);
    } else if (mode == 2) {
      // Snow (落雪): crisp 6-fold crystal stars in foreground + luminous soft bokeh in back.
      let speed = mix(0.055, 0.135, depth);
      let y = fract(s2 + t * speed) * 1.2 - 0.1;
      let sway = sin(t * (0.7 + s4 * 0.9) + fi * 1.7) * mix(0.025, 0.055, depth);
      let x = fract((s1 * aspect + t * 0.018 + sway) / (aspect + 0.16)) * (aspect + 0.16) - 0.08;
      let rad = mix(0.007, 0.020, depth);
      let diff = p - vec2f(x, y);
      let cull = rad * 1.5 + aa * 2.0;
      if (dot(diff, diff) > cull * cull) {
        continue;
      }
      let q = rot2(diff, t * 0.45 * select(-1.0, 1.0, s1 > 0.5) + fi);
      var cov = 0.0;
      if (depth > 0.70) {
        let d = sd_snowflake(q, rad);
        cov = 1.0 - smoothstep(-aa, aa * 1.5, d);
      } else {
        let d = length(q) - rad * 0.78;
        cov = 1.0 - smoothstep(-rad * 0.45, rad * 0.55, d);
      }
      let edge_fade = smoothstep(-0.08, 0.08, y) * (1.0 - smoothstep(0.90, 1.08, y));
      // Frosty sky-white on light mode so snow stays legible; crisp glowing white on dark.
      let base_col = mix(vec3f(0.58, 0.74, 0.96), vec3f(0.94, 0.98, 1.0), is_dark);
      let core = 1.0 - smoothstep(0.0, rad * 0.5, length(q));
      col = mix(base_col, vec3f(1.0, 1.0, 1.0), core * 0.75);
      alpha = cov * edge_fade * mix(0.42, 0.90, depth);
    } else if (mode == 3) {
      // Maple (枫叶): tumbling 5-lobed autumn maple leaves in crimson, amber, and gold.
      let speed = mix(0.068, 0.145, depth);
      let y = fract(s2 + t * speed) * 1.28 - 0.14;
      let gust = sin(t * (0.95 + s4 * 1.1) + fi * 2.3) * 0.085;
      let x = fract((s1 * aspect + t * mix(0.03, 0.075, depth) + gust) / (aspect + 0.28)) * (aspect + 0.28) - 0.14;
      let rad = mix(0.017, 0.034, depth);
      let diff = p - vec2f(x, y);
      let cull = rad * 1.4 + aa;
      if (dot(diff, diff) > cull * cull) {
        continue;
      }
      var q = rot2(diff, t * (0.85 + s4 * 1.1) * select(-1.0, 1.0, s2 > 0.5) + fi * 1.4);
      let tumble = max(0.38, abs(cos(t * (1.35 + s1 * 1.1) + fi)));
      q.x = q.x / tumble;
      let d = sd_maple_leaf(q, rad);
      let cov = 1.0 - smoothstep(-aa, aa, d);
      let edge_fade = smoothstep(-0.12, 0.08, y) * (1.0 - smoothstep(0.90, 1.12, y));
      let base_c = maple_palette(s4);
      let vein = smoothstep(0.0, rad * 0.9, length(q));
      col = mix(base_c * 1.12, base_c * 0.86, vein);
      alpha = cov * edge_fade * mix(0.62, 0.94, depth);
    } else if (mode == 4) {
      // Confetti (撒花): joyful colorful ribbons flipping quickly across the stage.
      let speed = mix(0.11, 0.24, depth);
      let y = fract(s2 + t * speed) * 1.24 - 0.12;
      let sway = sin(t * (2.2 + s4 * 2.0) + fi * 1.9) * 0.06;
      let x = fract((s1 * aspect + sway + (s4 - 0.5) * 0.14 * t) / (aspect + 0.20)) * (aspect + 0.20) - 0.10;
      let w = mix(0.008, 0.015, depth);
      let h = mix(0.004, 0.008, depth);
      let diff = p - vec2f(x, y);
      let cull = w + h + aa;
      if (dot(diff, diff) > cull * cull) {
        continue;
      }
      let q = rot2(diff, t * (2.8 + s4 * 2.6) * select(-1.0, 1.0, s1 > 0.5) + fi);
      let flip = max(0.22, abs(cos(t * (4.5 + s2 * 3.0) + fi * 2.7)));
      let box_d = max(abs(q.x) - w, abs(q.y) / flip - h);
      let cov = 1.0 - smoothstep(-aa, aa, box_d);
      let edge_fade = smoothstep(-0.10, 0.05, y) * (1.0 - smoothstep(0.90, 1.10, y));
      let sheen = 0.85 + 0.22 * flip;
      col = min(confetti_palette(s4) * sheen, vec3f(1.0));
      alpha = cov * edge_fade * mix(0.68, 0.96, depth);
    } else if (mode == 5) {
      // Hearts (心动): glowing rose-pink hearts rising along the left & right flanks of the avatar.
      let life = fract(s2 + t * mix(0.09, 0.17, depth));
      let side = select(-1.0, 1.0, (i % 2) == 0);
      let lane = 0.5 * aspect + side * mix(0.16, 0.44, s1) * aspect;
      let x = lane + sin(life * 6.28318 + fi) * 0.032;
      let y = mix(0.90, 0.12, life);
      let pulse = 1.0 + 0.10 * sin(t * 4.5 + fi);
      let rad = mix(0.013, 0.026, depth) * pulse * smoothstep(0.0, 0.18, life);
      let diff = p - vec2f(x, y);
      // Include generous glow radius (~0.11 where exp(-d * 55) * 0.28 < 0.001).
      let cull = rad * 1.6 + 0.11 + aa;
      if (dot(diff, diff) > cull * cull) {
        continue;
      }
      let q = rot2(diff, sin(t * 1.8 + fi) * 0.24);
      let d = sd_heart(q, max(rad, 0.001));
      let cov = 1.0 - smoothstep(-aa, aa, d);
      let glow = exp(-max(d, 0.0) * 55.0) * 0.28;
      let fade = smoothstep(0.0, 0.15, life) * (1.0 - smoothstep(0.70, 1.0, life));
      col = mix(vec3f(0.98, 0.36, 0.58), vec3f(1.0, 0.68, 0.78), s4);
      alpha = clamp(cov + glow, 0.0, 1.0) * fade * mix(0.60, 0.94, depth);
    } else if (mode == 6) {
      // Sparkles (星光): twinkling 4-point stars + gentle firefly shimmer.
      let life = fract(s2 + t * mix(0.045, 0.095, depth));
      let x = (0.08 + 0.84 * s1) * aspect + sin(t * 0.7 + fi) * 0.025;
      let y = mix(0.86, 0.10, life);
      let twinkle = pow(0.5 + 0.5 * sin(t * (2.6 + s4 * 3.2) + fi * 3.1), 2.2);
      let rad = mix(0.009, 0.022, depth) * (0.55 + 0.55 * twinkle);
      let diff = p - vec2f(x, y);
      // Include halo radius (~7 * rad where exp(-dist / (rad * 1.15)) * 0.35 < 0.001).
      let cull = rad * 7.0 + aa * 2.0;
      if (dot(diff, diff) > cull * cull) {
        continue;
      }
      let q = rot2(diff, t * 0.35 + fi);
      let d = sd_sparkle(q, rad);
      let cov = 1.0 - smoothstep(-aa, aa * 1.4, d);
      let halo = exp(-length(q) / max(rad * 1.15, 0.002)) * 0.35 * twinkle;
      let fade = smoothstep(0.0, 0.20, life) * (1.0 - smoothstep(0.75, 1.0, life));
      let star_gold = mix(vec3f(0.96, 0.72, 0.20), vec3f(1.0, 0.90, 0.52), is_dark);
      let star_lav = mix(vec3f(0.54, 0.46, 0.96), vec3f(0.78, 0.74, 1.0), is_dark);
      col = mix(star_gold, star_lav, step(0.55, s4));
      alpha = clamp(cov + halo, 0.0, 1.0) * fade * (0.35 + 0.65 * twinkle);
    }

    let a = clamp(alpha * min(intensity, 1.2), 0.0, 1.0);
    if (a > 0.001) {
      // Standard over compositing in premultiplied space.
      let one_minus = 1.0 - accum_a;
      premul = premul + col * (a * one_minus);
      accum_a = accum_a + a * one_minus;
      if (accum_a > 0.98) {
        break;
      }
    }
  }

  if (accum_a <= 0.001) {
    return vec4f(0.0);
  }
  return vec4f(premul / accum_a, clamp(accum_a, 0.0, 1.0));
}
`;
