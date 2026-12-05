//! `runtime/filters.ts`: the One Euro filter (Casiez, Roussel, Vogel, CHI 2012).
//!
//! It smooths hard while the signal holds still (no jitter) and less and less as it moves faster (little lag):
//! `min_cutoff` (Hz) is the smoothing at rest, lower is steadier; `beta` is how fast the cutoff rises with speed.

/// `OneEuro`.
pub struct OneEuro {
    /// the cutoff at rest (Hz).
    pub min_cutoff: f64,
    /// how fast the cutoff rises with the signal's speed (per unit per second).
    pub beta: f64,
    x: Option<f64>,
    dx: f64,
}

impl Default for OneEuro {
    fn default() -> Self {
        OneEuro::new(1.0, 0.0)
    }
}

impl OneEuro {
    pub fn new(min_cutoff: f64, beta: f64) -> Self {
        OneEuro { min_cutoff, beta, x: None, dx: 0.0 }
    }

    /// Start from the signal again (a lost face, a mirror flip).
    pub fn reset(&mut self) {
        self.x = None;
        self.dx = 0.0;
    }

    /// The filtered value of `v`, `dt` seconds after the last.
    pub fn filter(&mut self, v: f64, dt: f64) -> f64 {
        let Some(x) = self.x else {
            self.x = Some(v);
            return v;
        };
        if !(dt > 0.0) {
            return x;
        }
        let alpha = |cutoff: f64| {
            let r = 2.0 * std::f64::consts::PI * cutoff * dt;
            r / (r + 1.0)
        };
        self.dx += ((v - x) / dt - self.dx) * alpha(1.0);
        self.x = Some(x + (v - x) * alpha(self.min_cutoff + self.beta * self.dx.abs()));
        self.x.unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It starts where the signal is, holds still when it does, and eases when it moves.
    #[test]
    fn it_eases_in_and_holds() {
        let mut f = OneEuro::new(0.5, 0.05);
        assert_eq!(f.filter(10.0, 0.0), 10.0);
        let mut v = 10.0;
        for _ in 0..30 {
            v = f.filter(10.0, 1.0 / 30.0);
        }
        assert!(v == 10.0, "still is still: {v}");
        for _ in 0..30 {
            v = f.filter(20.0, 1.0 / 30.0);
        }
        assert!(v > 10.0 && v < 20.0, "it eases: {v}");
        f.reset();
        assert_eq!(f.filter(5.0, 1.0 / 30.0), 5.0, "a reset starts from the signal");
    }
}