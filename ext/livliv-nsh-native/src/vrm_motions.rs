//! Built-in procedural full-body motions (`idle`, `walk`, `wave`, `dance`, `jump`, `spin`)
//! authored in VRM 1.0 normalized coordinates with zero per-frame heap allocations.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use crate::{
    math3::{Quat, V3},
    vrm::{BONE_COUNT, bone},
    vrm_anim::MotionSample,
};

/// Procedural full-body motions available on every VRM avatar without external files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltInMotion {
    Idle,
    Walk,
    Wave,
    Dance,
    Jump,
    Spin,
}

impl BuiltInMotion {
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "idle" => Some(Self::Idle),
            "walk" => Some(Self::Walk),
            "wave" => Some(Self::Wave),
            "dance" => Some(Self::Dance),
            "jump" => Some(Self::Jump),
            "spin" => Some(Self::Spin),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Wave => "wave",
            Self::Dance => "dance",
            Self::Jump => "jump",
            Self::Spin => "spin",
        }
    }

    pub fn default_cycle(self) -> f64 {
        match self {
            Self::Idle | Self::Walk | Self::Wave => 3.0,
            Self::Dance => 4.0,
            Self::Jump => 2.2,
            Self::Spin => 3.2,
        }
    }

    /// Evaluates the procedural motion at `time` seconds in **VRM 1.0 normalized coordinates**
    /// (facing `+Z`, `+Y` up, `+X` avatar's left).
    pub fn sample(self, time: f64, target_hips_y: f64) -> MotionSample {
        let mut bones = [None; BONE_COUNT];
        let mut set = |idx: usize, x: f64, y: f64, z: f64| {
            bones[idx] = Some(Quat::from_euler(x, y, z));
        };
        let scale = if target_hips_y > 1e-4 { target_hips_y } else { 0.9 };
        let hips_offset;

        let curl_fingers = |bones: &mut [Option<Quat>; BONE_COUNT], left: f64, right: f64| {
            let ql = Quat::from_euler(0.0, 0.0, -left);
            for slot in &mut bones[bone::LEFT_FINGERS] {
                *slot = Some(ql);
            }
            let qr = Quat::from_euler(0.0, 0.0, right);
            for slot in &mut bones[bone::RIGHT_FINGERS] {
                *slot = Some(qr);
            }
        };

        match self {
            Self::Idle => {
                let b = (time * 1.6).sin();
                let sway = (time * 0.7).sin();
                hips_offset = V3::new(sway * 0.012 * scale, b * 0.005 * scale, 0.0);
                set(bone::HIPS, 0.0, sway * 0.04, -sway * 0.025);
                set(bone::SPINE, -0.02 + b * 0.015, -sway * 0.02, sway * 0.015);
                set(bone::CHEST, b * 0.02, 0.0, 0.0);
                set(bone::LEFT_SHOULDER, 0.0, 0.0, 0.04 + b * 0.02);
                set(bone::RIGHT_SHOULDER, 0.0, 0.0, -0.04 - b * 0.02);
                set(bone::LEFT_UPPER_ARM, 0.04, 0.0, -1.24 + b * 0.02);
                set(bone::RIGHT_UPPER_ARM, 0.04, 0.0, 1.24 - b * 0.02);
                set(bone::LEFT_LOWER_ARM, 0.0, -0.26, 0.0);
                set(bone::RIGHT_LOWER_ARM, 0.0, 0.26, 0.0);
                set(bone::LEFT_UPPER_LEG, -0.03, 0.04, -0.02 + sway * 0.02);
                set(bone::RIGHT_UPPER_LEG, -0.03, -0.04, 0.02 + sway * 0.02);
                set(bone::LEFT_LOWER_LEG, 0.06, 0.0, 0.0);
                set(bone::RIGHT_LOWER_LEG, 0.06, 0.0, 0.0);
                curl_fingers(&mut bones, 0.22, 0.22);
            }
            Self::Walk => {
                // Smooth natural 1.35 steps/sec (~81 spm) walk cycle in place.
                let w = time * PI * 1.35;
                let s = w.sin();
                let c = w.cos();
                let bob = (2.0 * w).cos() * 0.022 * scale - 0.028 * scale;
                hips_offset = V3::new(s * 0.022 * scale, bob, 0.0);
                set(bone::HIPS, 0.03, -s * 0.10, -s * 0.055);
                set(bone::SPINE, 0.04, s * 0.08, s * 0.03);
                set(bone::CHEST, 0.02, s * 0.07, 0.02);
                set(bone::NECK, -0.03, -s * 0.05, 0.0);
                set(bone::HEAD, -0.03, -s * 0.04, 0.0);

                // Negative X swings thigh forward (+Z), positive X bends knee backward (-Z).
                let l_thigh = -s * 0.44 - 0.06;
                let r_thigh = s * 0.44 - 0.06;
                let l_knee = ((-c).max(0.0) * 0.62 + 0.08).max(0.05);
                let r_knee = (c.max(0.0) * 0.62 + 0.08).max(0.05);
                let l_foot = (-l_thigh - l_knee) * 0.45 + c * 0.14;
                let r_foot = (-r_thigh - r_knee) * 0.45 - c * 0.14;

                set(bone::LEFT_UPPER_LEG, l_thigh, 0.02, -0.02);
                set(bone::LEFT_LOWER_LEG, l_knee, 0.0, 0.0);
                set(bone::LEFT_FOOT, l_foot, 0.0, 0.0);
                set(bone::RIGHT_UPPER_LEG, r_thigh, -0.02, 0.02);
                set(bone::RIGHT_LOWER_LEG, r_knee, 0.0, 0.0);
                set(bone::RIGHT_FOOT, r_foot, 0.0, 0.0);

                // Arms swing opposite to legs.
                set(bone::LEFT_SHOULDER, 0.0, -s * 0.05, 0.04);
                set(bone::RIGHT_SHOULDER, 0.0, s * 0.05, -0.04);
                set(bone::LEFT_UPPER_ARM, s * 0.40 + 0.04, 0.0, -1.24);
                set(bone::RIGHT_UPPER_ARM, -s * 0.40 + 0.04, 0.0, 1.24);
                set(bone::LEFT_LOWER_ARM, 0.0, -0.28 - (-s).max(0.0) * 0.34, 0.0);
                set(bone::RIGHT_LOWER_ARM, 0.0, 0.28 + s.max(0.0) * 0.34, 0.0);
                curl_fingers(&mut bones, 0.28, 0.28);
            }
            Self::Wave => {
                // Friendly right-hand wave with cheerful torso lean and gentle hip sway.
                let wave = (time * 4.0).sin();
                let sway = (time * 1.2).sin();
                hips_offset = V3::new(sway * 0.018 * scale, (time * 2.4).sin() * 0.008 * scale, 0.0);
                set(bone::HIPS, 0.0, 0.08 + sway * 0.05, -0.04 - sway * 0.03);
                set(bone::SPINE, -0.03, 0.05, 0.06 + sway * 0.03);
                set(bone::CHEST, -0.03, 0.04, 0.04);
                set(bone::HEAD, -0.04, -0.06, -0.08 + wave * 0.04);

                // Right arm lifted up and waving; left arm relaxed at side.
                set(bone::RIGHT_SHOULDER, 0.0, 0.0, 0.24);
                set(bone::RIGHT_UPPER_ARM, -0.35, -0.15, -0.35 + wave * 0.14);
                set(bone::RIGHT_LOWER_ARM, -0.15, 1.35 + wave * 0.35, 0.25 + wave * 0.22);
                set(bone::RIGHT_HAND, 0.0, 0.0, wave * 0.22);

                set(bone::LEFT_SHOULDER, 0.0, 0.0, 0.04);
                set(bone::LEFT_UPPER_ARM, 0.08, 0.0, -1.22);
                set(bone::LEFT_LOWER_ARM, 0.0, -0.38, 0.0);

                set(bone::LEFT_UPPER_LEG, -0.04, 0.05, -0.04);
                set(bone::RIGHT_UPPER_LEG, -0.04, -0.05, 0.04);
                set(bone::LEFT_LOWER_LEG, 0.08, 0.0, 0.0);
                set(bone::RIGHT_LOWER_LEG, 0.08, 0.0, 0.0);
                curl_fingers(&mut bones, 0.24, 0.05);
            }
            Self::Dance => {
                // Relaxed ~90 BPM pop groove: 1.5 smooth knee bounces/sec, 0.75 full L-R-L sway cycles/sec.
                let beat = time * PI * 1.5;
                let s = beat.sin();
                let c = beat.cos();
                let pulse = 0.5 - 0.5 * (2.0 * beat).cos();
                let bounce = pulse * 0.042 * scale;
                hips_offset = V3::new(s * 0.060 * scale, -bounce, 0.0);

                set(bone::HIPS, 0.04, s * 0.16, -s * 0.10);
                set(bone::SPINE, 0.03 - bounce * 0.3, -s * 0.12, s * 0.08);
                set(bone::CHEST, 0.02, -s * 0.10, s * 0.06);
                set(bone::HEAD, (2.0 * beat).sin() * 0.05, s * 0.10, -s * 0.12);

                set(bone::LEFT_SHOULDER, 0.0, 0.0, 0.12 + s.max(0.0) * 0.12);
                set(bone::RIGHT_SHOULDER, 0.0, 0.0, -0.12 - (-s).max(0.0) * 0.12);
                set(bone::LEFT_UPPER_ARM, -0.55 - s * 0.30, 0.15, -0.65 + s * 0.45);
                set(bone::RIGHT_UPPER_ARM, -0.55 + s * 0.30, -0.15, 0.65 + s * 0.45);
                set(bone::LEFT_LOWER_ARM, 0.0, -1.15 - c * 0.35, -0.2);
                set(bone::RIGHT_LOWER_ARM, 0.0, 1.15 - c * 0.35, 0.2);

                let dip = pulse * 0.30;
                set(bone::LEFT_UPPER_LEG, -dip * 0.7 - s.max(0.0) * 0.12, 0.06, -0.05 + s * 0.06);
                set(bone::RIGHT_UPPER_LEG, -dip * 0.7 - (-s).max(0.0) * 0.12, -0.06, 0.05 + s * 0.06);
                set(bone::LEFT_LOWER_LEG, dip * 1.3 + 0.08, 0.0, 0.0);
                set(bone::RIGHT_LOWER_LEG, dip * 1.3 + 0.08, 0.0, 0.0);
                set(bone::LEFT_FOOT, -dip * 0.55, 0.0, 0.0);
                set(bone::RIGHT_FOOT, -dip * 0.55, 0.0, 0.0);
                curl_fingers(&mut bones, 0.14, 0.14);
            }
            Self::Jump => {
                let period = 2.2;
                let u = (time % period) / period;
                let (lift, crouch, air) = if u < 0.18 {
                    let k = (u / 0.18 * PI).sin();
                    (-0.11 * k, k, 0.0)
                } else if u < 0.54 {
                    let p = (u - 0.18) / 0.36;
                    let arc = (p * PI).sin();
                    (0.28 * arc, 0.0, arc)
                } else if u < 0.70 {
                    let k = ((u - 0.54) / 0.16 * PI).sin();
                    (-0.09 * k, k * 0.85, 0.0)
                } else {
                    (0.0, 0.0, 0.0)
                };
                hips_offset = V3::new(0.0, lift * scale, 0.0);
                set(bone::HIPS, crouch * 0.16 - air * 0.08, 0.0, 0.0);
                set(bone::SPINE, crouch * 0.14 - air * 0.12, 0.0, 0.0);
                set(bone::CHEST, crouch * 0.08 - air * 0.10, 0.0, 0.0);
                set(bone::HEAD, -crouch * 0.12 + air * 0.06, 0.0, 0.0);

                let arm_z_l = -1.22 + air * 1.95 - crouch * 0.15;
                let arm_z_r = 1.22 - air * 1.95 + crouch * 0.15;
                set(bone::LEFT_UPPER_ARM, crouch * 0.55 - air * 0.25, 0.0, arm_z_l);
                set(bone::RIGHT_UPPER_ARM, crouch * 0.55 - air * 0.25, 0.0, arm_z_r);
                set(bone::LEFT_LOWER_ARM, 0.0, -0.35 - crouch * 0.45 + air * 0.15, 0.0);
                set(bone::RIGHT_LOWER_ARM, 0.0, 0.35 + crouch * 0.45 - air * 0.15, 0.0);

                let thigh = -crouch * 0.58 - air * 0.42;
                let knee = crouch * 1.10 + air * 0.95 + 0.05;
                set(bone::LEFT_UPPER_LEG, thigh, 0.04, -0.04 - air * 0.08);
                set(bone::RIGHT_UPPER_LEG, thigh, -0.04, 0.04 + air * 0.08);
                set(bone::LEFT_LOWER_LEG, knee, 0.0, 0.0);
                set(bone::RIGHT_LOWER_LEG, knee, 0.0, 0.0);
                set(bone::LEFT_FOOT, -crouch * 0.45 + air * 0.40, 0.0, 0.0);
                set(bone::RIGHT_FOOT, -crouch * 0.45 + air * 0.40, 0.0, 0.0);
                curl_fingers(&mut bones, 0.22 - air * 0.18, 0.22 - air * 0.18);
            }
            Self::Spin => {
                let period = 3.2;
                let u = (time % period) / period;
                let yaw = 2.0 * PI * (u - (2.0 * PI * u).sin() / (4.0 * PI));
                let lift = (u * PI).sin() * 0.035 * scale;
                hips_offset = V3::new(0.0, lift, 0.0);
                set(bone::HIPS, 0.0, yaw, 0.0);
                set(bone::SPINE, -0.04, 0.0, 0.03 * (2.0 * PI * u).sin());
                set(bone::CHEST, -0.04, 0.0, 0.0);
                set(bone::LEFT_UPPER_ARM, -0.25, 0.15, -0.45);
                set(bone::RIGHT_UPPER_ARM, -0.25, -0.15, 0.45);
                set(bone::LEFT_LOWER_ARM, 0.0, -0.75, 0.0);
                set(bone::RIGHT_LOWER_ARM, 0.0, 0.75, 0.0);
                set(bone::LEFT_UPPER_LEG, -0.08, 0.05, -0.05);
                set(bone::RIGHT_UPPER_LEG, 0.08, -0.05, 0.05);
                set(bone::LEFT_LOWER_LEG, 0.16, 0.0, 0.0);
                set(bone::RIGHT_LOWER_LEG, 0.24, 0.0, 0.0);
                curl_fingers(&mut bones, 0.12, 0.12);
            }
        }

        MotionSample {
            bones,
            hips_offset,
            expressions: BTreeMap::new(),
            look_at: None,
            follow_root: false,
        }
    }
}
