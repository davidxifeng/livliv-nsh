//! Soft parts (`rig.parts`) — cheeks that dent and drag under touch, ears that lag the head and
//! twitch, and soft masses that react to body motion, breath, and speech.
//!
//! Each part defines a field over rest coordinates so every layer at the same point moves together.

mod field;
mod reaction;
mod read;
mod spring;

pub use field::{part_at, vertex_data, within_budget};
pub use reaction::{ReactionState, TouchReaction};
pub use read::read_parts;
pub use spring::{Soft, Touch, move_vertices};

/// Maximum strength multiplier for any soft-part kind (`PARTS_GAIN_MAX`).
const PARTS_GAIN_MAX: f64 = 2.0;

/// Shared field-thinning primitives: cuts, pins, and weight masks (`SharedDef`).
#[derive(Clone, Debug, Default)]
pub struct Shared {
    pub cuts: Vec<Cut>,
    pub pins: Vec<Pin>,
    pub mask: Option<Mask>,
}

/// Straight cut across a part: full from `from` to `to` along its axis.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub axis_x: bool,
    pub from: f64,
    pub to: f64,
}

/// Polyline pin: field is 0 within `near` and full beyond `far`.
#[derive(Clone, Debug)]
pub struct Pin {
    pub line: Vec<(f64, f64)>,
    pub near: f64,
    pub far: f64,
}

/// Bilinear weight mask grid over a part.
#[derive(Clone, Debug)]
pub struct Mask {
    pub x0: f64,
    pub y0: f64,
    pub step: f64,
    pub w: usize,
    pub h: usize,
    pub data: Vec<f64>,
}

/// A cheek (`CheekDef`): an ellipse that dents under a press and follows a drag.
#[derive(Clone, Debug)]
pub struct Cheek {
    pub id: String,
    pub center: (f64, f64),
    pub radius: (f64, f64),
    pub core: f64,
    pub reach: f64,
    pub hz: f64,
    pub damp: f64,
    pub inward: f64,
    pub squish: f64,
    pub press: f64,
    pub shared: Shared,
}

/// An upright ear (`EarDef`): a spine the field rises along, driven by a rotational spring.
#[derive(Clone, Debug)]
pub struct Ear {
    pub id: String,
    /// Root first, then toward the tip.
    pub spine: Vec<(f64, f64)>,
    /// Half the band's width across the spine, at the root and at the tip.
    pub width: (f64, f64),
    pub feather: f64,
    pub bend: f64,
    pub hz: f64,
    pub damp: f64,
    pub drive: f64,
    pub max_angle: f64,
    pub hang: f64,
    pub twitch: f64,
    /// Seconds between twitches, drawn evenly from this range.
    pub twitch_every: (f64, f64),
    pub shared: Shared,
}

/// A soft mass (`MassDef`): one or two lobes that shift with body motion, breath, and speech.
#[derive(Clone, Debug)]
pub struct Mass {
    pub id: String,
    /// Left first: the second follows the pair's spring.
    pub lobes: Vec<(f64, f64, f64, f64)>,
    /// The band past a lobe, up, to the sides, and down, in its radii.
    pub band: (f64, f64, f64),
    pub hz: f64,
    pub damp: f64,
    pub pair_hz: f64,
    pub pair_gain: f64,
    pub swing: f64,
    pub squash: f64,
    pub drive: f64,
    pub side: f64,
    pub lag: f64,
    /// The head's turn, nod, and roll contribution at the mass (model px per degree).
    pub head: (f64, f64, f64),
    pub breath: f64,
    pub talk: f64,
    /// Soft travel limit (model px).
    pub max: f64,
    pub shared: Shared,
}

impl Mass {
    /// Mean of the lobes' centres, where body motion is sampled.
    pub fn anchor(&self) -> (f64, f64) {
        let n = self.lobes.len() as f64;
        (
            self.lobes.iter().map(|l| l.0).sum::<f64>() / n,
            self.lobes.iter().map(|l| l.1).sum::<f64>() / n,
        )
    }
}

/// A soft part declared in `rig.parts`.
#[derive(Clone, Debug)]
pub enum Part {
    Ear(Ear),
    Cheek(Cheek),
    Mass(Mass),
    Other { id: String, kind: String },
}

impl Part {
    pub fn id(&self) -> &str {
        match self {
            Part::Ear(p) => &p.id,
            Part::Cheek(p) => &p.id,
            Part::Mass(p) => &p.id,
            Part::Other { id, .. } => id,
        }
    }

    pub fn kind(&self) -> &str {
        match self {
            Part::Ear(_) => "ear",
            Part::Cheek(_) => "cheek",
            Part::Mass(_) => "mass",
            Part::Other { kind, .. } => kind,
        }
    }
}

/// Zero-allocation gain clamp for a typed `Option<f64>`.
fn parts_gain_f64(v: Option<f64>) -> f64 {
    match v {
        Some(n) if n.is_finite() => n.clamp(0.0, PARTS_GAIN_MAX),
        _ => 1.0,
    }
}

/// Effective `(ear, cheek, mass)` gains: global `parts` multiplied by each kind's gain.
pub fn parts_gains_of(
    parts: Option<f64>,
    ear: Option<f64>,
    cheek: Option<f64>,
    mass: Option<f64>,
) -> (f64, f64, f64) {
    let all = parts_gain_f64(parts);
    let of = |v: Option<f64>| (all * parts_gain_f64(v)).min(PARTS_GAIN_MAX);
    (of(ear), of(cheek), of(mass))
}

/// Whether any soft-part kind has a positive gain.
pub fn parts_on(g: (f64, f64, f64)) -> bool {
    g.0 > 0.0 || g.1 > 0.0 || g.2 > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gains_read_the_tuning() {
        let g = parts_gains_of(Some(1.0), None, Some(0.5), None);
        assert_eq!(g, (1.0, 0.5, 1.0));
        assert!(parts_on(g));
        assert!(!parts_on((0.0, 0.0, 0.0)));
    }
}
