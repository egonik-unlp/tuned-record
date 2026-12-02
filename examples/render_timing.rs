//! Times `stretch::transpose` for a whole take and for a short region, to size the re-render
//! after a tuning edit (see the add-scale-tuning change).
//! Run with: cargo run --release --example render_timing -- [take.wav]
//! Without a file, a 3-minute synthetic voice-like tone at 48 kHz is used.
use std::path::PathBuf;
use std::time::Instant;

use tuned_record::audio::mixer::Audio;
use tuned_record::audio::stretch::transpose;
use tuned_record::project::audio_io::read_wav;

/// Edited region and the context rendered on each side of it.
const REGION_SECS: f32 = 3.0;
const CONTEXT_SECS: f32 = 0.1;

fn main() -> anyhow::Result<()> {
    let (audio, rate) = match std::env::args().nth(1) {
        Some(p) => {
            let (a, r) = read_wav(&PathBuf::from(p))?;
            (Audio::mono(a.to_mono()), r)
        }
        None => (synthetic(48_000, 180.0), 48_000),
    };
    let n = audio.frames();
    println!("{:.1} s at {rate} Hz", n as f32 / rate as f32);
    // A shift that changes every half second, as a tuned take's would.
    let shift = |k: usize| ((k / (rate as usize / 2)) % 5) as f32 * 0.1 - 0.2;

    let t = Instant::now();
    transpose(&audio, rate, shift, |_| true).unwrap();
    let full = t.elapsed();
    println!(
        "full:   {:>7.1} ms ({:.0}x real time)",
        full.as_secs_f64() * 1e3,
        n as f64 / rate as f64 / full.as_secs_f64()
    );

    let len = ((REGION_SECS + 2.0 * CONTEXT_SECS) * rate as f32) as usize;
    let a = (n / 2).saturating_sub(len / 2);
    let region = Audio::mono(audio.samples[a..(a + len).min(n)].to_vec());
    let mut times = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        transpose(&region, rate, |k| shift(a + k), |_| true).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "region: {:>7.1} ms median of 5 ({REGION_SECS} s + 2 × {CONTEXT_SECS} s context)",
        times[2]
    );
    Ok(())
}

/// A sung-like line: notes of half a second with vibrato and a few harmonics.
fn synthetic(rate: u32, secs: f32) -> Audio {
    let mut phase = 0f32;
    let samples = (0..(secs * rate as f32) as usize)
        .map(|i| {
            let t = i as f32 / rate as f32;
            let midi = 57.0
                + ((t * 2.0) as i32 % 7) as f32
                + 0.2 * (std::f32::consts::TAU * 5.5 * t).sin();
            phase += std::f32::consts::TAU * 440.0 * 2f32.powf((midi - 69.0) / 12.0) / rate as f32;
            0.3 * (phase.sin() + 0.5 * (2.0 * phase).sin() + 0.25 * (3.0 * phase).sin())
        })
        .collect();
    Audio::mono(samples)
}
