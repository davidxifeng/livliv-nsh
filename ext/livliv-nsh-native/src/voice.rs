//! The character's voice: a WAV clip decoded in memory, optionally played back
//! through `cpal`, with its mouth envelope and vowel cue tracked sample-exact
//! against the playback position (or wall clock in lip-sync-only mode).

use std::borrow::Cow;
use std::sync::Arc;
#[cfg(feature = "audio")]
use std::sync::{
    LazyLock, Mutex,
    atomic::AtomicUsize,
    mpsc,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[cfg(feature = "audio")]
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
#[cfg(feature = "audio")]
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

use crate::dsp::{FPS, LEAD, VowelCue, envelope, vowel_track};

/// The voices' internal DSP analysis sample rate (24 kHz).
const RATE: usize = 24_000;

/// Extra wall-clock grace period beyond the clip duration before assuming a
/// stalled audio stream (e.g., disconnected output device) has ended.
#[cfg(any(feature = "audio", test))]
const DEADLINE_SLACK_S: f64 = 1.5;

/// Background thread that drops CoreAudio/cpal streams off the render and JS threads.
#[cfg(feature = "audio")]
static STREAM_REAPER: LazyLock<mpsc::Sender<cpal::Stream>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<cpal::Stream>();
    let _ = std::thread::Builder::new()
        .name("livliv-audio-reaper".into())
        .spawn(move || {
            for stream in rx {
                drop(stream);
            }
        });
    tx
});

#[cfg(feature = "audio")]
fn retire_stream(stream: cpal::Stream) {
    if let Err(mpsc::SendError(stream)) = STREAM_REAPER.send(stream) {
        drop(stream);
    }
}

/// Sample-exact playback progress with error-callback and wall-clock deadline backstops.
#[cfg(any(feature = "audio", test))]
struct AudioProgress {
    /// Frames handed to the audio output device so far (at `output_rate`).
    cursor: Arc<AtomicUsize>,
    total_frames: usize,
    output_rate: usize,
    /// Set by the stream error callback when the output device disconnects or errors.
    ended: Arc<AtomicBool>,
    started: Instant,
    deadline_s: f64,
}

#[cfg(any(feature = "audio", test))]
impl AudioProgress {
    fn elapsed_if_playing(&self, now: Instant) -> Option<f64> {
        if self.ended.load(Ordering::Relaxed) {
            return None;
        }
        let at = self.cursor.load(Ordering::Relaxed);
        if at >= self.total_frames {
            return None;
        }
        if now.saturating_duration_since(self.started).as_secs_f64() >= self.deadline_s {
            return None;
        }
        Some(at as f64 / self.output_rate.max(1) as f64)
    }
}

enum Playback {
    #[cfg(feature = "audio")]
    Audio {
        stream: Mutex<Option<cpal::Stream>>,
        progress: AudioProgress,
    },
    /// Silent clock-driven lip-sync when the host app owns audio playback.
    Clock {
        started: Instant,
        duration_s: f64,
    },
}

/// A clip being spoken, and where its mouth is.
pub struct Voice {
    playback: Playback,
    stopped: AtomicBool,
    /// Mouth openness per 1/FPS s (`envelope`).
    env: Vec<f32>,
    /// The vowel per 1/FPS s (`vowelTrack`).
    vowel: Vec<f32>,
}

/// What the mouth is doing this frame (`speech.envelope` at the sound's place).
#[derive(Debug, Clone, Copy, Default)]
pub struct Mouth {
    pub open: f32,
    pub vowel: f32,
    pub playing: bool,
}

#[cfg(feature = "audio")]
fn build_output_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    samples: Arc<Vec<f32>>,
    cursor: Arc<AtomicUsize>,
    ended: Arc<AtomicBool>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let err_ended = ended.clone();
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut idx = cursor.load(Ordering::Relaxed);
                for frame in data.chunks_mut(channels) {
                    let sample = if idx < samples.len() {
                        let v = T::from_sample(samples[idx].clamp(-1.0, 1.0));
                        idx += 1;
                        v
                    } else {
                        <T as Sample>::EQUILIBRIUM
                    };
                    frame.fill(sample);
                }
                cursor.store(idx, Ordering::Relaxed);
            },
            move |_err| {
                err_ended.store(true, Ordering::Relaxed);
            },
            None,
        )
        .map_err(|e| format!("the sound device: {e}"))
}

fn analyze_mouth(mono: &[f32], rate: usize) -> (Vec<f32>, Vec<f32>) {
    let dsp_samples: Cow<'_, [f32]> = if rate == RATE {
        Cow::Borrowed(mono)
    } else {
        Cow::Owned(resample_linear(mono, rate, RATE))
    };
    let env = envelope(&dsp_samples, RATE);
    let vowel = vowel_track(&dsp_samples, RATE, &env, FPS, LEAD, &mut VowelCue::default());
    (env, vowel)
}

impl Voice {
    /// Decodes a 16-bit PCM WAV from memory and plays it through the default audio output device.
    #[cfg(feature = "audio")]
    pub fn play(bytes: &[u8]) -> Result<Arc<Voice>, String> {
        let (mono, src_rate) = decode_wav_mono(bytes)?;
        if mono.is_empty() {
            return Err("the voice's clip is empty".into());
        }
        let duration_s = mono.len() as f64 / src_rate as f64;
        let (env, vowel) = analyze_mouth(&mono, src_rate);

        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("no sound device")?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("the sound device: {e}"))?;
        let sample_format = supported.sample_format();
        let wanted: cpal::StreamConfig = supported.into();
        let output_rate = wanted.sample_rate as usize;
        let channels = (wanted.channels as usize).max(1);

        // Resample directly from original WAV rate to the output device rate (avoids a lossy 24 kHz round-trip).
        let playback_samples = Arc::new(if src_rate == output_rate {
            mono
        } else {
            resample_linear(&mono, src_rate, output_rate)
        });
        let total_frames = playback_samples.len();
        let cursor = Arc::new(AtomicUsize::new(0));
        let ended = Arc::new(AtomicBool::new(false));

        let stream = match sample_format {
            SampleFormat::F32 => build_output_stream::<f32>(
                &device,
                wanted,
                channels,
                playback_samples,
                cursor.clone(),
                ended.clone(),
            )?,
            SampleFormat::I16 => build_output_stream::<i16>(
                &device,
                wanted,
                channels,
                playback_samples,
                cursor.clone(),
                ended.clone(),
            )?,
            SampleFormat::U16 => build_output_stream::<u16>(
                &device,
                wanted,
                channels,
                playback_samples,
                cursor.clone(),
                ended.clone(),
            )?,
            other => return Err(format!("the sound device: {other:?} is not supported")),
        };

        stream.play().map_err(|e| format!("the sound device: {e}"))?;
        Ok(Arc::new(Voice {
            playback: Playback::Audio {
                stream: Mutex::new(Some(stream)),
                progress: AudioProgress {
                    cursor,
                    total_frames,
                    output_rate,
                    ended,
                    started: Instant::now(),
                    deadline_s: duration_s + DEADLINE_SLACK_S,
                },
            },
            stopped: AtomicBool::new(false),
            env,
            vowel,
        }))
    }

    #[cfg(not(feature = "audio"))]
    pub fn play(bytes: &[u8]) -> Result<Arc<Voice>, String> {
        Self::lipsync_only(bytes)
    }

    /// Decodes a 16-bit PCM WAV from memory and drives mouth envelope/vowel on a wall clock
    /// without opening an audio output device (for hosts that play TTS audio themselves).
    pub fn lipsync_only(bytes: &[u8]) -> Result<Arc<Voice>, String> {
        Self::lipsync_only_at(bytes, Instant::now())
    }

    fn lipsync_only_at(bytes: &[u8], started: Instant) -> Result<Arc<Voice>, String> {
        let (mono, src_rate) = decode_wav_mono(bytes)?;
        if mono.is_empty() {
            return Err("the voice's clip is empty".into());
        }
        let duration_s = mono.len() as f64 / src_rate as f64;
        let (env, vowel) = analyze_mouth(&mono, src_rate);
        Ok(Arc::new(Voice {
            playback: Playback::Clock {
                started,
                duration_s,
            },
            stopped: AtomicBool::new(false),
            env,
            vowel,
        }))
    }

    /// The mouth this frame: the envelope and the vowel where the sound is.
    pub fn mouth(&self) -> Mouth {
        self.mouth_at(Instant::now())
    }

    /// Evaluates the mouth state at a specific monotonic instant (deterministic in tests).
    fn mouth_at(&self, now: Instant) -> Mouth {
        if self.stopped.load(Ordering::Relaxed) || self.env.is_empty() {
            return Mouth::default();
        }
        let elapsed_s = match &self.playback {
            #[cfg(feature = "audio")]
            Playback::Audio { progress, .. } => match progress.elapsed_if_playing(now) {
                Some(t) => t,
                None => return Mouth::default(),
            },
            Playback::Clock { started, duration_s } => {
                let t = now.saturating_duration_since(*started).as_secs_f64();
                if t >= *duration_s {
                    return Mouth::default();
                }
                t
            }
        };
        let i = (elapsed_s * FPS as f64).floor() as i64;
        let get = |v: &[f32]| {
            if v.is_empty() {
                0.0
            } else {
                v[i.clamp(0, v.len() as i64 - 1) as usize]
            }
        };
        Mouth {
            open: get(&self.env),
            vowel: get(&self.vowel),
            playing: true,
        }
    }

    /// Stops the clip and retires any active audio stream off-thread.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        #[cfg(feature = "audio")]
        if let Playback::Audio { stream, .. } = &self.playback
            && let Some(s) = stream.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            let _ = s.pause();
            retire_stream(s);
        }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Linearly resamples mono `f32` audio from `from_rate` to `to_rate`.
fn resample_linear(mono: &[f32], from_rate: usize, to_rate: usize) -> Vec<f32> {
    if mono.is_empty() || from_rate == 0 || to_rate == 0 {
        return Vec::new();
    }
    if from_rate == to_rate {
        return mono.to_vec();
    }
    let out_len = ((mono.len() as f64) * (to_rate as f64) / (from_rate as f64)).round() as usize;
    if out_len == 0 {
        return Vec::new();
    }
    let step = from_rate as f64 / to_rate as f64;
    let last = mono.len() - 1;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * step;
            let idx = (pos.floor() as usize).min(last);
            let frac = (pos - idx as f64) as f32;
            let a = mono[idx];
            let b = mono[(idx + 1).min(last)];
            a + (b - a) * frac
        })
        .collect()
}

/// Decodes a 16-bit PCM WAV slice in memory into mono `f32` samples at the WAV's original sample rate.
pub(crate) fn decode_wav_mono(bytes: &[u8]) -> Result<(Vec<f32>, usize), String> {
    let (rate, channels, data_offset, data_len) =
        wav_fmt(bytes).ok_or("the voice's clip is not a 16-bit PCM WAV")?;
    let step = channels * 2;
    let payload = &bytes[data_offset..data_offset + data_len];
    let frames = payload.len() / step;
    let inv_ch = 1.0 / channels as f32;
    let mono: Vec<f32> = (0..frames)
        .map(|i| {
            let base = i * step;
            let mut sum = 0.0f32;
            for ch in 0..channels {
                let at = base + ch * 2;
                sum += i16::from_le_bytes([payload[at], payload[at + 1]]) as f32 / 32768.0;
            }
            sum * inv_ch
        })
        .collect();
    Ok((mono, rate))
}

/// Parses a RIFF/WAVE header: returns `(sample_rate, channels, data_offset, data_len)`.
fn wav_fmt(b: &[u8]) -> Option<(usize, usize, usize, usize)> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12usize;
    let mut fmt: Option<(usize, usize)> = None;
    let mut data: Option<(usize, usize)> = None;
    while at + 8 <= b.len() {
        let id = &b[at..at + 4];
        let chunk_len = u32::from_le_bytes([b[at + 4], b[at + 5], b[at + 6], b[at + 7]]) as usize;
        let body_start = at + 8;
        let avail = b.len().saturating_sub(body_start);
        if id == b"fmt " && chunk_len >= 16 && avail >= 16 {
            let audio_format = u16::from_le_bytes([b[body_start], b[body_start + 1]]);
            let channels = u16::from_le_bytes([b[body_start + 2], b[body_start + 3]]) as usize;
            let rate = u32::from_le_bytes([
                b[body_start + 4],
                b[body_start + 5],
                b[body_start + 6],
                b[body_start + 7],
            ]) as usize;
            let bits = u16::from_le_bytes([b[body_start + 14], b[body_start + 15]]) as usize;
            if audio_format != 1 || bits != 16 || channels == 0 || rate == 0 {
                return None;
            }
            fmt = Some((rate, channels));
        } else if id == b"data" {
            data = Some((body_start, chunk_len.min(avail)));
        }
        if let (Some((rate, channels)), Some((offset, len))) = (fmt, data) {
            return Some((rate, channels, offset, len));
        }
        // RIFF chunks are padded to even byte boundaries.
        let advance = 8usize.checked_add(chunk_len)?.checked_add(chunk_len & 1)?;
        at = at.checked_add(advance)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A 16-bit PCM WAV of `secs` of a note.
    fn wav(secs: f64, rate: usize, hz: f64) -> Vec<u8> {
        let frames = (secs * rate as f64) as usize;
        let mut data = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v =
                ((i as f64 * 2.0 * std::f64::consts::PI * hz / rate as f64).sin() * 12000.0) as i16;
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((36 + data.len()) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(rate as u32).to_le_bytes());
        out.extend_from_slice(&(rate as u32 * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn wav_decode_starts_at_data_chunk_and_preserves_original_rate() {
        // 4 samples of exact known values with a JUNK chunk before data at 48 kHz.
        let mut bytes = Vec::new();
        let samples: [i16; 4] = [0, 16384, -16384, 32767];
        let payload: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let rate_48k = 48_000usize;
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&((36 + 12 + payload.len()) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&(rate_48k as u32).to_le_bytes());
        bytes.extend_from_slice(&(rate_48k as u32 * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"JUNK");
        bytes.extend_from_slice(&4u32.to_le_bytes());
        bytes.extend_from_slice(&[0x7f, 0x7f, 0x7f, 0x7f]);
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&payload);

        let (decoded, rate) = decode_wav_mono(&bytes).expect("valid wav");
        assert_eq!(rate, rate_48k);
        assert_eq!(decoded.len(), 4);
        assert!((decoded[0] - 0.0).abs() < 1e-6);
        assert!((decoded[1] - 0.5).abs() < 1e-4);
        assert!((decoded[2] + 0.5).abs() < 1e-4);
        assert!((decoded[3] - 32767.0 / 32768.0).abs() < 1e-4);
    }

    #[test]
    fn lipsync_only_tracks_mouth_deterministically_without_audio_device() {
        let bytes = wav(0.5, RATE, 220.0);
        let t0 = Instant::now();
        let voice = Voice::lipsync_only_at(&bytes, t0).expect("lipsync");
        let mut opened = false;
        for step in 0..10 {
            let m = voice.mouth_at(t0 + Duration::from_millis(step * 20));
            opened |= m.playing && m.open > 0.2;
        }
        assert!(opened, "lipsync_only opens the mouth on a sine tone");
        // Ends cleanly once the clip duration elapses.
        assert!(!voice.mouth_at(t0 + Duration::from_millis(550)).playing);
        // Stop also ends immediately even before duration elapses.
        voice.stop();
        assert!(!voice.mouth_at(t0 + Duration::from_millis(40)).playing);
    }

    #[test]
    fn audio_progress_ends_on_stream_error_or_wall_clock_deadline() {
        let t0 = Instant::now();
        let cursor = Arc::new(AtomicUsize::new(100));
        let ended = Arc::new(AtomicBool::new(false));
        let progress = AudioProgress {
            cursor: cursor.clone(),
            total_frames: 48_000,
            output_rate: 48_000,
            ended: ended.clone(),
            started: t0,
            deadline_s: 1.0 + DEADLINE_SLACK_S,
        };

        // Playing normally before deadline and before total_frames.
        let elapsed = progress.elapsed_if_playing(t0 + Duration::from_millis(500));
        assert!(elapsed.is_some());
        assert!((elapsed.unwrap() - 100.0 / 48_000.0).abs() < 1e-9);

        // Stalled cursor past wall-clock deadline must report ended (playing = false).
        assert!(
            progress
                .elapsed_if_playing(t0 + Duration::from_millis(2600))
                .is_none(),
            "wall-clock deadline must end stalled audio"
        );

        // Stream error callback flag must end playback immediately even before deadline.
        ended.store(true, Ordering::Relaxed);
        assert!(
            progress
                .elapsed_if_playing(t0 + Duration::from_millis(100))
                .is_none(),
            "stream error flag must end playback immediately"
        );
    }

    #[test]
    fn resample_linear_preserves_duration_and_bounds() {
        let src: Vec<f32> = (0..240)
            .map(|i| (i as f32 / 240.0 * std::f32::consts::TAU).sin())
            .collect();
        let up = resample_linear(&src, 24_000, 48_000);
        assert_eq!(up.len(), 480);
        assert!(up.iter().all(|v| v.is_finite() && v.abs() <= 1.001));
        let same = resample_linear(&src, 24_000, 24_000);
        assert_eq!(same, src);
    }
}
