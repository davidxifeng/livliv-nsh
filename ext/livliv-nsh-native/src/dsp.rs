//! The voice's mouth: a loudness envelope and a vowel cue, computed from audio
//! samples for lip-sync animation.

/// Envelope frames a second (`FPS`).
pub const FPS: usize = 100;
/// Frames the mouth leads the sound (`LEAD`), as lips do.
pub const LEAD: usize = 3;

/// Mouth openness per 1/FPS s for the samples `x` (`envelope`).
pub fn envelope(x: &[f32], sr: usize) -> Vec<f32> {
    let hop = (sr as f64 / FPS as f64).round().max(1.0) as usize;
    let n = x.len().div_ceil(hop);
    // The speech band: a one-pole low-pass at 1500 Hz minus its own low-pass at 150 Hz.
    let lp = 1.0 - (-2.0 * std::f64::consts::PI * 1500.0 / sr as f64).exp();
    let hp = 1.0 - (-2.0 * std::f64::consts::PI * 150.0 / sr as f64).exp();
    let mut sum = vec![0.0f32; n];
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        a += (v as f64 - a) * lp;
        b += (a - b) * hp;
        let v = a - b;
        sum[i / hop] += (v * v) as f32;
    }
    let mut e = vec![0.0f32; n];
    let mut max = 0.0f32;
    for i in 0..n {
        let next = sum.get(i + 1).copied().unwrap_or(0.0);
        e[i] = ((sum[i] + next) / (2 * hop) as f32).sqrt();
        max = max.max(e[i]);
    }
    if max == 0.0 {
        return vec![0.0; n];
    }
    // Normalized per clip: a loud or a quiet voice opens the mouth the same amount.
    let mut voiced: Vec<f32> = e.iter().copied().filter(|v| *v > max * 0.05).collect();
    voiced.sort_by(f32::total_cmp);
    let ref_ = voiced.get((voiced.len() as f64 * 0.9) as usize).copied().unwrap_or(max);
    let gate = ref_ * 0.1;
    let lv: Vec<f32> = e
        .iter()
        .map(|v| (((v - gate) / (ref_ - gate).max(1e-6)).clamp(0.0, 1.0)).powf(0.75))
        .collect();
    // Local contrast: the level against its own 210 ms average.
    let k = 10usize;
    let mut out = vec![0.0f32; n];
    let mut s = 0.0f32;
    for i in 0..n {
        let mut avg = 0.0;
        for &v in &lv[i.saturating_sub(k)..=(i + k).min(n - 1)] {
            avg += v;
        }
        avg /= (2 * k + 1) as f32;
        let o = (lv[i] * 0.6 + (lv[i] - avg) * 1.2).clamp(0.0, 1.0);
        s += (o - s) * if o > s { 0.6 } else { 0.45 }; // opens fast, closes a little slower
        out[i] = s;
    }
    (0..n).map(|i| out.get(i + LEAD).copied().unwrap_or(0.0)).collect()
}

/// The vowel's balance, carried from frame to frame and from sentence to sentence (`VowelCue`).
#[derive(Debug, Clone)]
pub struct VowelCue {
    /// The voice's own balance (`center`), in dB.
    pub center: f64,
    /// The smoothed cue, -1 round .. +1 wide.
    pub value: f64,
    seen: f64,
}

impl Default for VowelCue {
    fn default() -> Self {
        VowelCue { center: 15.0, value: 0.0, seen: 0.0 }
    }
}

impl VowelCue {
    /// One frame: the linear power spectrum (bin k at k * hz), its loudness 0..1, the seconds since the last.
    pub fn push(&mut self, power: &[f64], hz: f64, level: f64, dt: f64) -> f64 {
        const BACK: [f64; 4] = [300.0, 900.0, 1800.0, 3500.0];
        const CLOSE: [f64; 4] = [250.0, 650.0, 650.0, 1300.0];
        const ROUND_AT: f64 = 10.0;
        const WIDE_AT: f64 = 3.0;
        const CLOSE_AT: f64 = 8.0;
        let sum = |a: f64, b: f64| -> f64 {
            let mut s = 1e-12;
            let mut k = (a / hz).ceil();
            while k * hz < b && (k as usize) < power.len() {
                s += power[k as usize];
                k += 1.0;
            }
            s
        };
        let back = 10.0 * (sum(BACK[0], BACK[1]) / sum(BACK[2], BACK[3])).log10();
        let close = 10.0 * (sum(CLOSE[0], CLOSE[1]) / sum(CLOSE[2], CLOSE[3])).log10();
        let mut target = 0.0;
        if level > 0.15 {
            if level > 0.3 {
                // The voice's balance: settles within a couple of seconds of speech, then drifts slowly.
                self.seen += dt;
                let k = (dt / (3.0f64).min(0.3 + self.seen)).min(1.0);
                self.center += (back.clamp(8.0, 24.0) - self.center) * k;
            }
            let round = (back - self.center) / ROUND_AT;
            let wide = ((self.center - back) / WIDE_AT) * ((close - CLOSE_AT + 4.0) / 4.0).clamp(0.0, 1.0);
            target = if wide > 0.0 { wide.min(1.0) } else { -round.max(0.0) }.clamp(-1.0, 1.0);
        }
        // ~35 ms smoothing: a vowel is held for 80-250 ms, its edges (glides, consonants) are not.
        self.value += (target - self.value) * (dt / 0.035).min(1.0);
        self.value
    }
}

/// The cue for a clip at `fps` frames a second, given its mouth envelope (`vowelTrack`).
pub fn vowel_track(
    x: &[f32],
    sr: usize,
    env: &[f32],
    fps: usize,
    lead: usize,
    cue: &mut VowelCue,
) -> Vec<f32> {
    let hop = sr as f64 / fps as f64;
    let size = 1usize << ((0.0213 * sr as f64).log2().round() as usize);
    // A Blackman window, like the microphone's analyser.
    let win: Vec<f64> = (0..size)
        .map(|i| {
            0.42 - 0.5 * ((2.0 * std::f64::consts::PI * i as f64) / (size - 1) as f64).cos()
                + 0.08 * ((4.0 * std::f64::consts::PI * i as f64) / (size - 1) as f64).cos()
        })
        .collect();
    let mut out = vec![0.0f32; env.len()];
    let (mut re, mut im) = (vec![0.0f64; size], vec![0.0f64; size]);
    let mut power = vec![0.0f64; size / 2];
    for f in 0..env.len() {
        let c = ((f + lead) as f64 * hop).round() as i64;
        for i in 0..size {
            let j = c - size as i64 / 2 + i as i64;
            re[i] = if j >= 0 && (j as usize) < x.len() { x[j as usize] as f64 } else { 0.0 } * win[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        for (k, slot) in power.iter_mut().enumerate() {
            *slot = re[k] * re[k] + im[k] * im[k];
        }
        out[f] = cue.push(&power, sr as f64 / size as f64, env[f] as f64, 1.0 / fps as f64) as f32;
    }
    out
}

/// In-place radix-2 FFT (`fft`).
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let a = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (a.cos(), a.sin());
        let mut i = 0;
        while i < n {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (p, q) = (i + k, i + k + len / 2);
                let (tr, ti) = (re[q] * cr - im[q] * ci, re[q] * ci + im[q] * cr);
                re[q] = re[p] - tr;
                im[q] = im[p] - ti;
                re[p] += tr;
                im[p] += ti;
                let (nr, ni) = (cr * wr - ci * wi, cr * wi + ci * wr);
                cr = nr;
                ci = ni;
            }
            i += len;
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_envelope_opens_on_a_loud_note_and_shuts_on_silence() {
        let sr = 24000;
        let mut x = vec![0.0f32; sr];
        for (i, v) in x.iter_mut().enumerate().take(sr / 2).skip(sr / 4) {
            *v = (i as f64 * 0.1).sin() as f32 * 0.5;
        }
        let e = envelope(&x, sr);
        assert_eq!(e.len(), sr / (sr / FPS));
        let peak = e.iter().copied().fold(0.0f32, f32::max);
        assert!(peak > 0.5, "the note opens the mouth: {peak}");
        assert!(e[0] < 0.01, "silence keeps it shut");
    }

    #[test]
    fn the_vowel_prefers_the_round_frame_for_a_low_tone() {
        let sr = 24000;
        let env = vec![1.0f32; 20];
        let x: Vec<f32> = (0..sr)
            .map(|i| (2.0 * std::f64::consts::PI * 200.0 * i as f64 / sr as f64).sin() as f32 * 0.5)
            .collect();
        let mut cue = VowelCue::default();
        let v = vowel_track(&x, sr, &env, FPS, 0, &mut cue);
        assert!(v[10] < 0.0, "a low tone is round: {}", v[10]);
    }
}