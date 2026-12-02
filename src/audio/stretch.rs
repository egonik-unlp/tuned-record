//! Offline time stretching for practice speeds (Signalsmith Stretch): pitch kept, tempo slowed.
//!
//! Rendered once per source and speed off the audio thread; the callback only reads the result.

use signalsmith_stretch::Stretch;

use super::mixer::Audio;
use super::speed::Ratio;

/// Identifies the stretcher and its settings, for cache keys: bump when either changes.
pub const STRETCHER_VERSION: &str = "signalsmith-stretch 0.1.3 preset_default v1";
/// Input frames processed per step (one progress report each).
const CHUNK: usize = 4096;

/// Renders `input` to play at `speed` with its pitch unchanged: the result is `q/p` times as
/// long, and its frame `k` lines up with input frame `k·p/q`. `progress` gets the fraction done
/// and returns false to cancel (then `None` is returned).
pub fn render(
    input: &Audio,
    rate: u32,
    speed: Ratio,
    mut progress: impl FnMut(f32) -> bool,
) -> Option<Audio> {
    let ch = input.channels.max(1);
    let n = input.frames();
    let (p, q) = (speed.p as u64, speed.q as u64);
    let out_n = (n as u64 * q / p) as usize;
    let mut st = Stretch::preset_default(ch as u32, rate);
    let (in_lat, out_lat) = (st.input_latency(), st.output_latency());
    let src = &input.samples[..n * ch];

    // Start centred on input frame 0, as `exact()` does: the first `in_lat` frames pre-roll, then
    // the rest plus `in_lat` frames of silence are fed, and the first `out_lat` output frames
    // (the stretcher's own delay) are dropped at the end.
    st.seek(&src[..in_lat.min(n) * ch], p as f64 / q as f64);
    let mut out = Vec::with_capacity((out_n + out_lat) * ch);
    let mut buf = Vec::with_capacity(CHUNK * ch);
    let (mut fed, mut produced) = (0usize, 0u64);
    while fed < n {
        let len = CHUNK.min(n - fed);
        let (a, b) = ((in_lat + fed).min(n), (in_lat + fed + len).min(n));
        buf.clear();
        buf.extend_from_slice(&src[a * ch..b * ch]);
        buf.resize(len * ch, 0.0);
        fed += len;
        let want = fed as u64 * q / p;
        let start = out.len();
        out.resize(start + (want - produced) as usize * ch, 0.0);
        produced = want;
        st.process(&buf, &mut out[start..]);
        if !progress(fed as f32 / n.max(1) as f32) {
            return None;
        }
    }
    let start = out.len();
    out.resize(start + out_lat * ch, 0.0);
    st.flush(&mut out[start..]);
    out.drain(..(out_lat * ch).min(out.len()));
    out.resize(out_n * ch, 0.0);
    Some(Audio {
        channels: ch,
        samples: out,
    })
}

/// Frames between updates of a varying transposition: well under a short note.
const SHIFT_CHUNK: usize = 256;
/// Above this the transposed spectrum is kept less tonal, so breath and sibilants stay natural.
const TONALITY_LIMIT_HZ: f32 = 8000.0;

/// Pitch-shifts `input` without changing its length or timing: frame `k` of the result lines up
/// with input frame `k`, shifted by `semitones(k)` (read every few milliseconds). Formants are
/// kept, so a voice keeps its character instead of sounding smaller or bigger. `progress` as in
/// [`render`].
pub fn transpose(
    input: &Audio,
    rate: u32,
    semitones: impl Fn(usize) -> f32,
    mut progress: impl FnMut(f32) -> bool,
) -> Option<Audio> {
    let ch = input.channels.max(1);
    let n = input.frames();
    let mut st = Stretch::preset_default(ch as u32, rate);
    st.set_formant_factor(1.0, true);
    let tonality = Some(TONALITY_LIMIT_HZ / rate as f32);
    let (in_lat, out_lat) = (st.input_latency(), st.output_latency());
    let src = &input.samples[..n * ch];

    // Same alignment as `render` at speed 1: pre-roll the first `in_lat` frames, feed the rest
    // plus silence, drop the stretcher's own `out_lat` delay at the end.
    let mut current = semitones(0);
    st.set_transpose_factor_semitones(current, tonality);
    st.seek(&src[..in_lat.min(n) * ch], 1.0);
    let mut out = vec![0.0; (n + out_lat) * ch];
    let mut buf = Vec::with_capacity(SHIFT_CHUNK * ch);
    let mut fed = 0usize;
    while fed < n {
        let len = SHIFT_CHUNK.min(n - fed);
        let s = semitones(fed + len / 2);
        if s != current {
            st.set_transpose_factor_semitones(s, tonality);
            current = s;
        }
        let (a, b) = ((in_lat + fed).min(n), (in_lat + fed + len).min(n));
        buf.clear();
        buf.extend_from_slice(&src[a * ch..b * ch]);
        buf.resize(len * ch, 0.0);
        st.process(&buf, &mut out[fed * ch..(fed + len) * ch]);
        fed += len;
        if fed % (SHIFT_CHUNK * 64) < SHIFT_CHUNK && !progress(fed as f32 / n.max(1) as f32) {
            return None;
        }
    }
    st.flush(&mut out[n * ch..]);
    out.drain(..(out_lat * ch).min(out.len()));
    out.truncate(n * ch);
    progress(1.0);
    Some(Audio {
        channels: ch,
        samples: out,
    })
}

/// Original audio transposed on each side of a re-rendered region, so the stretcher has settled
/// by the time the region starts and has not yet wound down when it ends.
pub const REGION_CONTEXT_SECS: f32 = 0.1;
/// Crossfade between the previous render and the new region at each of its ends.
pub const SPLICE_FADE_SECS: f32 = 0.01;

/// `render` (a [`transpose`] of `orig`) with frames `[a, b)` transposed again from `orig` by
/// `semitones(k)` (`k` counts frames of `orig`). Frames outside `[a, b)` are copied from
/// `render` unchanged; inside, the new audio is crossfaded in over [`SPLICE_FADE_SECS`] at each
/// end that is not an end of the take. `progress` as in [`render`].
pub fn transpose_region(
    orig: &Audio,
    render: &Audio,
    rate: u32,
    (a, b): (usize, usize),
    semitones: impl Fn(usize) -> f32,
    progress: impl FnMut(f32) -> bool,
) -> Option<Audio> {
    let ch = orig.channels.max(1);
    let n = orig.frames().min(render.frames());
    let (a, b) = (a.min(n), b.min(n));
    let mut out = Audio {
        channels: render.channels,
        samples: render.samples.clone(),
    };
    if a >= b {
        return Some(out);
    }
    let context = (REGION_CONTEXT_SECS * rate as f32) as usize;
    let (lo, hi) = (a.saturating_sub(context), (b + context).min(n));
    let slice = Audio {
        channels: ch,
        samples: orig.samples[lo * ch..hi * ch].to_vec(),
    };
    let new = transpose(&slice, rate, |k| semitones(lo + k), progress)?;
    let fade = ((SPLICE_FADE_SECS * rate as f32) as usize).min((b - a) / 2);
    for f in a..b {
        // Weight of the new audio: raised-cosine ramps in from `a` and out to `b`. Equal gain,
        // not equal power: old and new are nearly the same signal near the seams.
        let ramp = |d: usize| {
            if fade == 0 || d >= fade {
                1.0
            } else {
                let t = (d as f32 + 0.5) / fade as f32;
                0.5 - 0.5 * (std::f32::consts::PI * t).cos()
            }
        };
        let w =
            (if a == 0 { 1.0 } else { ramp(f - a) }) * (if b == n { 1.0 } else { ramp(b - 1 - f) });
        for c in 0..ch {
            let o = &mut out.samples[f * ch + c];
            *o = *o * (1.0 - w) + new.samples[(f - lo) * ch + c] * w;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::live::{LiveDetector, LiveFrame};

    /// A sung-like line: half-second notes with vibrato and a few harmonics, each ending in an
    /// 80 ms pause.
    fn voice(secs: f32) -> Audio {
        let (half, pause) = (RATE as usize / 2, RATE as usize * 8 / 100);
        let mut phase = 0f32;
        Audio::mono(
            (0..(secs * RATE as f32) as usize)
                .map(|i| {
                    if i % half >= half - pause {
                        return 0.0;
                    }
                    let t = i as f32 / RATE as f32;
                    let midi = 57.0
                        + ((t * 2.0) as i32 % 5) as f32
                        + 0.2 * (std::f32::consts::TAU * 5.5 * t).sin();
                    phase += std::f32::consts::TAU * 440.0 * 2f32.powf((midi - 69.0) / 12.0)
                        / RATE as f32;
                    0.3 * (phase.sin() + 0.5 * (2.0 * phase).sin() + 0.25 * (3.0 * phase).sin())
                })
                .collect(),
        )
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt() as f32
    }

    #[test]
    fn region_splice_joins_inaudibly_in_pauses() {
        let orig = voice(4.0);
        let n = orig.frames();
        let (half, pause) = (RATE as usize / 2, RATE as usize * 8 / 100);
        let old_shift = |k: usize| ((k / half) % 3) as f32 * 0.2 - 0.2;
        let old = transpose(&orig, RATE, old_shift, |_| true).unwrap();
        // The note in [1.5 s, 2 s) is moved; the region runs between the middles of the pauses
        // before the previous note and after the next one.
        let new_shift = |k: usize| {
            if (3 * half..4 * half).contains(&k) {
                0.7
            } else {
                old_shift(k)
            }
        };
        let (a, b) = (2 * half - pause / 2, 5 * half - pause / 2);
        let spliced = transpose_region(&orig, &old, RATE, (a, b), new_shift, |_| true).unwrap();
        assert_eq!(spliced.frames(), n);
        // Outside the region: the previous render, sample for sample.
        assert!(spliced.samples[..a] == old.samples[..a]);
        assert!(spliced.samples[b..] == old.samples[b..]);
        // Across each seam the 5 ms level follows a full render of the new shift: no dip or
        // jump above -25 dB of the take's level. (The waveforms differ: the region is a
        // phase-rotated copy, see design.md.)
        let full = transpose(&orig, RATE, new_shift, |_| true).unwrap();
        let level = rms(&full.samples);
        let env = |v: &[f32], c: usize| rms(&v[c - 120..c + 120]);
        for seam in [a, b] {
            let worst = (seam - RATE as usize / 40..seam + RATE as usize / 40)
                .step_by(48)
                .map(|c| (env(&spliced.samples, c) - env(&full.samples, c)).abs() / level)
                .fold(0.0, f32::max);
            let db = 20.0 * worst.max(1e-9).log10();
            assert!(db < -25.0, "seam at {seam}: {db:.1} dB");
        }
        // The moved note itself has the new pitch: same level as the full render.
        let note = 3 * half + half / 4..4 * half - pause - half / 8;
        let ratio = rms(&spliced.samples[note.clone()]) / rms(&full.samples[note]);
        assert!((ratio - 1.0).abs() < 0.05, "level ratio {ratio}");
    }

    #[test]
    fn region_at_the_take_edges_needs_no_fade() {
        let orig = voice(1.0);
        let old = transpose(&orig, RATE, |_| 0.0, |_| true).unwrap();
        let n = orig.frames();
        let out = transpose_region(&orig, &old, RATE, (0, n), |_| 0.5, |_| true).unwrap();
        let full = transpose(&orig, RATE, |_| 0.5, |_| true).unwrap();
        assert!(
            out.samples == full.samples,
            "the whole take is a full render"
        );
        assert!(transpose_region(&orig, &old, RATE, (0, n), |_| 0.5, |_| false).is_none());
    }

    use crate::pitch::note::cents_between;

    #[test]
    fn transposes_in_place_by_a_varying_shift() {
        // 220 Hz for 2 s; +4 st in the first second, +3 st in the second.
        let tone: Vec<f32> = (0..RATE as usize * 2)
            .map(|i| 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / RATE as f32).sin())
            .collect();
        let half = RATE as usize;
        let out = transpose(
            &Audio::mono(tone.clone()),
            RATE,
            |k| if k < half { 4.0 } else { 3.0 },
            |_| true,
        )
        .unwrap();
        assert_eq!(out.frames(), tone.len());
        let frames = track(&out.samples);
        // Mean offset from 220 Hz over the 40 ms around `sec`.
        let at = |sec: f32| {
            let centre = (sec * RATE as f32) as i64;
            let near: Vec<f32> = frames
                .iter()
                .filter(|f| (f.frame - centre).abs() < RATE as i64 / 50)
                .filter_map(|f| f.hz)
                .map(|hz| cents_between(hz, 220.0))
                .collect();
            near.iter().sum::<f32>() / near.len().max(1) as f32
        };
        assert!((at(0.5) - 400.0).abs() < 10.0, "{}", at(0.5));
        assert!((at(1.5) - 300.0).abs() < 10.0, "{}", at(1.5));
    }

    #[test]
    fn transposed_onset_stays_in_place() {
        // Silence, then a tone from 1 s: the shifted tone must start there too (within 10 ms).
        let onset = RATE as usize;
        let mut sig = vec![0.0f32; RATE as usize * 2];
        for (i, s) in sig.iter_mut().enumerate().skip(onset) {
            *s = 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / RATE as f32).sin();
        }
        let out = transpose(&Audio::mono(sig), RATE, |_| 4.0, |_| true).unwrap();
        let first_loud = out.samples.iter().position(|s| s.abs() > 0.1).unwrap();
        assert!(
            (first_loud as i64 - onset as i64).abs() < RATE as i64 / 100,
            "onset at {first_loud}, expected {onset}"
        );
    }

    const RATE: u32 = 48_000;

    fn track(mono: &[f32]) -> Vec<LiveFrame> {
        let mut d = LiveDetector::new(RATE);
        let mut out = Vec::new();
        for (i, c) in mono.chunks(256).enumerate() {
            d.push(c, (i * 256) as i64, &mut out);
        }
        out
    }

    #[test]
    fn clicks_land_where_the_slowed_clock_expects_them() {
        let mut clicks = vec![0.0f32; RATE as usize * 4];
        for k in 1..7 {
            clicks[k * RATE as usize / 2] = 1.0;
        }
        let input = Audio::mono(clicks);
        for speed in [Ratio::new(1, 2), Ratio::new(3, 5), Ratio::new(3, 4)] {
            let out = render(&input, RATE, speed, |_| true).unwrap();
            assert_eq!(out.frames() as i64, speed.to_wall(input.frames() as i64));
            for k in 1..7 {
                let expect = speed.to_wall((k * RATE as usize / 2) as i64);
                let w = RATE as i64 / 20;
                let peak = (expect - w..expect + w)
                    .max_by(|&a, &b| {
                        out.samples[a as usize]
                            .abs()
                            .total_cmp(&out.samples[b as usize].abs())
                    })
                    .unwrap();
                // Within 1 ms.
                assert!(
                    (peak - expect).abs() <= 48,
                    "{speed:?} click {k}: {}",
                    peak - expect
                );
            }
        }
    }

    #[test]
    fn sustained_tone_keeps_its_pitch() {
        let tone: Vec<f32> = (0..RATE as usize * 2)
            .map(|i| 0.5 * (std::f32::consts::TAU * 220.0 * i as f32 / RATE as f32).sin())
            .collect();
        let out = render(&Audio::mono(tone), RATE, Ratio::new(1, 2), |_| true).unwrap();
        let frames = track(&out.samples);
        let mid = &frames[frames.len() / 4..frames.len() * 3 / 4];
        assert!(mid.iter().all(|f| f.hz.is_some()));
        for f in mid {
            assert!(
                cents_between(f.hz.unwrap(), 220.0).abs() < 5.0,
                "{:?}",
                f.hz
            );
        }
    }

    #[test]
    fn stereo_and_cancel() {
        let input = Audio {
            channels: 2,
            samples: vec![0.1; 2 * 20_000],
        };
        let out = render(&input, RATE, Ratio::new(3, 4), |_| true).unwrap();
        assert_eq!(out.channels, 2);
        assert_eq!(out.frames(), 20_000 * 4 / 3);
        assert!(render(&input, RATE, Ratio::new(3, 4), |_| false).is_none());
    }
}
