//! Tuning a take: its notes snapped to a scale and edited by hand, and the pitch shift that
//! renders them from the original take.
//!
//! A [`Tuning`] is a list of [`TuneNote`]s on the song timeline. Each note is moved toward its
//! target by its *center* amount, keeping the singer's vibrato and glides around the new pitch,
//! and its slow drift (sagging, scooping) is flattened by its *drift* amount. Between notes the
//! shift ramps instead of jumping. [`Tuning::curve`] gives the shift per hop of the original
//! contour, which `stretch::transpose` applies to the original audio.

use serde::{Deserialize, Serialize};

use super::contour::Contour;
use super::harmony::Scale;
use super::note::hz_to_midi;
use crate::feedback::{Note, note_pitch};

/// Bump when the `tune.json` layout changes.
pub const TUNING_FORMAT: u32 = 1;
/// The slow part of a note's pitch (what drift correction flattens) is its contour averaged twice
/// over this long: long enough to average vibrato (5–7 Hz) out, short enough to follow a sag.
pub const DRIFT_WINDOW_SECS: f32 = 0.25;
/// The shift moves from one note's correction to the next over at most this long...
pub const MAX_RAMP_SECS: f32 = 0.12;
/// ...and at least this long, reaching into the notes when they are closer than that.
pub const MIN_RAMP_SECS: f32 = 0.03;
/// A split leaves at least this much of the note on each side.
pub const MIN_SPLIT_SECS: f32 = 0.03;
/// A re-render after an edit is spliced in where the original is at least this far below the
/// take's level (mean square, dB)...
pub const SEAM_QUIET_DB: f32 = -40.0;
/// ...over the crossfade and this long either side of it: the stretcher smears a note's onset
/// and tail into the silence around it.
pub const SEAM_MARGIN_SECS: f32 = 0.02;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TuneNote {
    /// Song frames `[start, end)`.
    pub start: i64,
    pub end: i64,
    /// Sung pitch, fractional MIDI (the median of the note's central part in the original).
    pub sung: f32,
    /// Target pitch, fractional MIDI: a scale note, or any cent after a free move.
    pub target: f32,
    /// How far the note is moved from `sung` toward `target`, 0..=1.
    pub center: f32,
    /// How much of the note's slow drift is flattened, 0..=1.
    pub drift: f32,
    /// Target or amounts set by hand: kept when the scale changes.
    pub manual: bool,
}

impl TuneNote {
    pub fn contains(&self, frame: i64) -> bool {
        (self.start..self.end).contains(&frame)
    }
}

/// A tuned take's scale and notes (`take-NNN.tune.json`). Notes are sorted and do not overlap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    pub format: u32,
    pub scale: Scale,
    pub notes: Vec<TuneNote>,
}

impl Tuning {
    /// Every note pulled fully to its nearest note of `scale`, without drift correction.
    pub fn snap(notes: &[Note], scale: Scale) -> Self {
        Self {
            format: TUNING_FORMAT,
            scale,
            notes: notes
                .iter()
                .map(|n| TuneNote {
                    start: n.start,
                    end: n.end,
                    sung: n.midi,
                    target: scale.nearest(n.midi) as f32,
                    center: 1.0,
                    drift: 0.0,
                    manual: false,
                })
                .collect(),
        }
    }

    /// Index of the note at `frame`.
    pub fn note_at(&self, frame: i64) -> Option<usize> {
        let i = self.notes.partition_point(|n| n.end <= frame);
        (i < self.notes.len() && self.notes[i].contains(frame)).then_some(i)
    }

    /// Sets a note's target (fractional MIDI) by hand.
    pub fn set_target(&mut self, i: usize, target: f32) {
        if let Some(n) = self.notes.get_mut(i) {
            n.target = target;
            n.manual = true;
        }
    }

    /// Sets the center and/or drift amount of some notes by hand (clamped to 0..=1).
    pub fn set_amounts(&mut self, idx: &[usize], center: Option<f32>, drift: Option<f32>) {
        for &i in idx {
            if let Some(n) = self.notes.get_mut(i) {
                if let Some(c) = center {
                    n.center = c.clamp(0.0, 1.0);
                }
                if let Some(d) = drift {
                    n.drift = d.clamp(0.0, 1.0);
                }
                n.manual = true;
            }
        }
    }

    /// Splits note `i` at song frame `at` into two notes, each measured from its own frames of
    /// `orig` (the original take's contour). A note not set by hand has each half snapped to the
    /// scale; one set by hand keeps its target on both halves. False when `at` is too close to
    /// either end (less than [`MIN_SPLIT_SECS`]) or outside the note.
    pub fn split(&mut self, i: usize, at: i64, orig: &Contour, rate: u32) -> bool {
        let min = (MIN_SPLIT_SECS * rate as f32) as i64;
        let Some(n) = self.notes.get(i).cloned() else {
            return false;
        };
        if at - n.start < min || n.end - at < min {
            return false;
        }
        let half = |start: i64, end: i64| {
            let sung = note_pitch(orig, start, end).unwrap_or(n.sung);
            let target = if n.manual {
                n.target
            } else {
                self.scale.nearest(sung) as f32
            };
            TuneNote {
                start,
                end,
                sung,
                target,
                ..n.clone()
            }
        };
        let (a, b) = (half(n.start, at), half(at, n.end));
        self.notes.splice(i..=i, [a, b]);
        true
    }

    /// Joins note `i` with the next one into a note spanning both, measured again from `orig`.
    /// If either was set by hand the joined note keeps the longer one's target and amounts;
    /// otherwise it is snapped to the scale. False when there is no next note.
    pub fn join(&mut self, i: usize, orig: &Contour) -> bool {
        if i + 1 >= self.notes.len() {
            return false;
        }
        let (a, b) = (self.notes[i].clone(), self.notes[i + 1].clone());
        let sung = note_pitch(orig, a.start, b.end).unwrap_or(a.sung);
        let longer = if b.end - b.start > a.end - a.start {
            &b
        } else {
            &a
        };
        let manual = a.manual || b.manual;
        let keep = if manual && !longer.manual {
            if a.manual { &a } else { &b }
        } else {
            longer
        };
        let joined = TuneNote {
            start: a.start,
            end: b.end,
            sung,
            target: if manual {
                keep.target
            } else {
                self.scale.nearest(sung) as f32
            },
            center: keep.center,
            drift: keep.drift,
            manual,
        };
        self.notes.splice(i..=i + 1, [joined]);
        true
    }

    /// Changes the scale: notes not set by hand are snapped to it, the others keep their targets.
    pub fn rekey(&mut self, scale: Scale) {
        self.scale = scale;
        for n in self.notes.iter_mut().filter(|n| !n.manual) {
            n.target = scale.nearest(n.sung) as f32;
        }
    }

    /// The shift in semitones for each value of `orig` (the original take's contour): one per
    /// hop, from the take's first frame.
    pub fn curve(&self, orig: &Contour, rate: u32) -> Vec<f32> {
        let len = orig.len();
        let hop_secs = orig.hop.max(1) as f32 / rate as f32;
        let hops = |secs: f32| ((secs / hop_secs).round() as usize).max(1);
        let midi: Vec<Option<f32>> = (0..len).map(|i| orig.voiced(i).map(hz_to_midi)).collect();
        let window = hops(DRIFT_WINDOW_SECS) | 1;

        // Inside the notes: center and drift correction.
        let mut v: Vec<Option<f32>> = vec![None; len];
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for n in &self.notes {
            let r = orig.index_range(n.start, n.end);
            if r.is_empty() {
                continue;
            }
            // The note's slow pitch, from its own frames only (a neighbour must not pull it):
            // two passes of a moving mean, which leave only a few % of the vibrato.
            let slow = if n.drift > 0.0 {
                moving_mean(&moving_mean(&midi[r.clone()], window), window)
            } else {
                vec![None; r.len()]
            };
            for (i, s) in r.clone().zip(slow) {
                let drift = s.map_or(0.0, |s| n.sung - s);
                v[i] = Some(n.center * (n.target - n.sung) + n.drift * drift);
            }
            spans.push((r.start, r.end));
        }
        let Some(&(first, _)) = spans.first() else {
            return vec![0.0; len];
        };
        let mut out: Vec<f32> = v.iter().map(|x| x.unwrap_or(0.0)).collect();

        // Before the first and after the last note: hold their edge values.
        let head = out[first];
        out[..first].fill(head);
        let (_, last_end) = spans[spans.len() - 1];
        let tail = out[last_end - 1];
        out[last_end..].fill(tail);

        // Between notes: hold each side's edge value, with a raised-cosine ramp centred in the
        // gap (reaching into the notes when the gap is shorter than the minimum ramp).
        let (min_ramp, max_ramp) = (hops(MIN_RAMP_SECS), hops(MAX_RAMP_SECS));
        for w in spans.windows(2) {
            let ((_, a_end), (b_start, b_end)) = (w[0], w[1]);
            let (left, right) = (out[a_end - 1], out[b_start]);
            out[a_end..b_start].iter_mut().for_each(|x| *x = left);
            let gap = b_start - a_end;
            let ramp = gap.clamp(min_ramp, max_ramp);
            let mid2 = a_end + b_start; // twice the gap's midpoint
            let x0 = (mid2.saturating_sub(ramp) / 2).max(w[0].0);
            let x1 = ((mid2 + ramp) / 2).min(b_end);
            let (from, to) = (
                if x0 > 0 { out[x0 - 1] } else { left },
                if x1 < len {
                    v[x1].unwrap_or(right)
                } else {
                    right
                },
            );
            let n = (x1 - x0).max(1) as f32;
            for (k, x) in out[x0..x1].iter_mut().enumerate() {
                let t = (k as f32 + 0.5) / n;
                let w = 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
                *x = from + (to - from) * w;
            }
        }
        out
    }

    /// Song frames `[a, b)` outside which `old` and `new` curves (of the same contour) agree,
    /// widened to whole neighbouring notes so that a re-render's seams fall where nothing
    /// changed: from the start of the last note ending before the first difference to the end of
    /// the first note starting after the last one (or the take's edges). `None` if they agree.
    pub fn changed_span(&self, orig: &Contour, old: &[f32], new: &[f32]) -> Option<(i64, i64)> {
        let differs = |i: &usize| (old.get(*i).copied().unwrap_or(0.0) - new[*i]).abs() > 1e-5;
        let first = (0..new.len()).find(differs)?;
        let last = (0..new.len()).rev().find(differs)?;
        let (fa, fb) = (orig.frame_of(first), orig.frame_of(last + 1));
        let a = self
            .notes
            .iter()
            .rev()
            .find(|n| n.end <= fa)
            .map_or(orig.start_frame, |n| n.start);
        let b = self
            .notes
            .iter()
            .find(|n| n.start >= fb)
            .map_or(orig.end_frame(), |n| n.end);
        Some((a, b))
    }
}

/// The original take's level in short blocks, measured once, for finding quiet points to splice
/// a re-render at ([`render_span`]).
#[derive(Debug, Clone)]
pub struct Loudness {
    /// Frames per block.
    block: usize,
    /// Sum of squares of each block.
    energy: Vec<f32>,
    frames: usize,
    mean_square: f32,
}

impl Loudness {
    pub fn new(mono: &[f32], rate: u32) -> Self {
        let block = ((0.002 * rate as f32) as usize).max(1);
        let energy: Vec<f32> = mono
            .chunks(block)
            .map(|c| c.iter().map(|x| x * x).sum())
            .collect();
        let total: f64 = energy.iter().map(|&e| e as f64).sum();
        Self {
            block,
            energy,
            frames: mono.len(),
            mean_square: (total / mono.len().max(1) as f64) as f32,
        }
    }
}

/// The span to re-render after an edit that changed `span` (song frames, from
/// [`Tuning::changed_span`]): widened on each side to the nearest point where the original
/// (`loud`, from song frame `start_frame`) is quiet, at least [`SEAM_QUIET_DB`] below the take's
/// level over the crossfade and [`SEAM_MARGIN_SECS`] either side, or to the take's edge when
/// there is none. The re-rendered audio is a phase-rotated copy of what it replaces, so a seam in
/// sound would be heard as a dip; where the original is quiet, both are. The crossfade of `fade`
/// frames after the start and before the end stays outside `span`, where the curve did not change.
pub fn render_span(
    loud: &Loudness,
    start_frame: i64,
    (a, b): (i64, i64),
    fade: i64,
    rate: u32,
) -> (i64, i64) {
    let blk = loud.block as i64;
    let nb = loud.energy.len() as i64;
    let n = loud.frames as i64;
    let quiet = loud.mean_square * 10f32.powf(SEAM_QUIET_DB / 10.0);
    let pad = ((SEAM_MARGIN_SECS * rate as f32) as i64 + blk - 1) / blk;
    let fade_blocks = (fade + blk - 1) / blk;
    // Mean square over a crossfade starting at block `j`, with the margins.
    let level = |j: i64| {
        let (x0, x1) = ((j - pad).clamp(0, nb), (j + fade_blocks + pad).clamp(0, nb));
        let sum: f32 = loud.energy[x0 as usize..x1 as usize].iter().sum();
        sum / ((x1 - x0).max(1) * blk) as f32
    };
    let (a, b) = ((a - start_frame).clamp(0, n), (b - start_frame).clamp(0, n));
    // Start: a crossfade from block `j` that ends by `a`.
    let from = (1..=(a - fade).div_euclid(blk))
        .rev()
        .find(|&j| level(j) <= quiet)
        .map_or(0, |j| j * blk);
    // End: a crossfade from block `j` at or after `b`, ending the region.
    let to = ((b + blk - 1) / blk..nb)
        .take_while(|&j| j * blk + fade <= n)
        .find(|&j| level(j) <= quiet)
        .map_or(n, |j| j * blk + fade);
    (start_frame + from, start_frame + to)
}

/// A [`Tuning::curve`] placed on the song timeline, for rendering away from the contour.
#[derive(Debug, Clone)]
pub struct ShiftCurve {
    pub start_frame: i64,
    pub hop: u32,
    pub semitones: Vec<f32>,
}

impl ShiftCurve {
    pub fn new(orig: &Contour, semitones: Vec<f32>) -> Self {
        Self {
            start_frame: orig.start_frame,
            hop: orig.hop.max(1),
            semitones,
        }
    }

    /// The shift at a song frame: the value of the hop it falls in, held past either end.
    pub fn at(&self, frame: i64) -> f32 {
        let Some(last) = self.semitones.len().checked_sub(1) else {
            return 0.0;
        };
        let i = ((frame - self.start_frame).max(0) / self.hop as i64) as usize;
        self.semitones[i.min(last)]
    }
}

/// `orig` as it sounds once `curve` (from [`Tuning::curve`]) is applied: each voiced value
/// shifted by its semitones.
pub fn predicted_contour(orig: &Contour, curve: &[f32]) -> Contour {
    let mut c = orig.clone();
    for (hz, s) in c.hz.iter_mut().zip(curve) {
        if *hz > 0.0 {
            *hz *= 2f32.powf(s / 12.0);
        }
    }
    c
}

/// Mean of the voiced values within `window` (odd) centred on each index; `None` where none is.
fn moving_mean(v: &[Option<f32>], window: usize) -> Vec<Option<f32>> {
    let half = window / 2;
    let (mut sum, mut count) = (0.0f64, 0usize);
    let mut out = Vec::with_capacity(v.len());
    let add = |x: Option<f32>, sign: f64, sum: &mut f64, count: &mut usize| {
        if let Some(x) = x {
            *sum += sign * x as f64;
            if sign > 0.0 { *count += 1 } else { *count -= 1 }
        }
    };
    for &x in v.iter().take(half) {
        add(x, 1.0, &mut sum, &mut count);
    }
    for i in 0..v.len() {
        if let Some(&x) = v.get(i + half) {
            add(x, 1.0, &mut sum, &mut count);
        }
        if i > half {
            add(v[i - half - 1], -1.0, &mut sum, &mut count);
        }
        out.push((count > 0 && v[i].is_some()).then(|| (sum / count as f64) as f32));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::harmony::ScaleKind;
    use crate::pitch::note::midi_to_hz;

    const RATE: u32 = 48_000;
    const HOP: u32 = 256;

    fn c_major() -> Scale {
        Scale::new(0, ScaleKind::Major)
    }

    /// A contour from per-hop MIDI values (`None` = unvoiced), starting at song frame 0.
    fn contour(midi: &[Option<f32>]) -> Contour {
        let mut c = Contour::new(0, HOP);
        for m in midi {
            c.push(m.map(midi_to_hz), if m.is_some() { 0.9 } else { 0.0 });
        }
        c
    }

    fn secs(s: f32) -> usize {
        (s * RATE as f32 / HOP as f32).round() as usize
    }

    fn note(start: usize, end: usize, sung: f32) -> Note {
        Note {
            start: start as i64 * HOP as i64,
            end: end as i64 * HOP as i64,
            midi: sung,
        }
    }

    #[test]
    fn snap_targets_the_nearest_scale_note() {
        let t = Tuning::snap(&[note(0, 10, 63.7), note(10, 20, 65.4)], c_major());
        assert_eq!(t.notes[0].target, 64.0);
        assert_eq!(t.notes[1].target, 65.0);
        assert!(
            t.notes
                .iter()
                .all(|n| n.center == 1.0 && n.drift == 0.0 && !n.manual)
        );
    }

    #[test]
    fn half_center_moves_half_way() {
        // E4 sung 40 ¢ flat for half a second.
        let n = secs(0.5);
        let c = contour(&vec![Some(63.6); n]);
        let mut t = Tuning::snap(&[note(0, n, 63.6)], c_major());
        let full = t.curve(&c, RATE);
        assert!((full[n / 2] - 0.4).abs() < 1e-4, "{}", full[n / 2]);
        t.set_amounts(&[0], Some(0.5), None);
        let half = t.curve(&c, RATE);
        assert!((half[n / 2] - 0.2).abs() < 1e-4, "{}", half[n / 2]);
        assert!(t.notes[0].manual);
    }

    #[test]
    fn drift_flattens_a_sag_and_keeps_the_vibrato() {
        // A held E4 (64) with a ±0.3 st, 5.5 Hz vibrato, sagging 0.3 st over its second half.
        let n = secs(1.0);
        let hop_secs = HOP as f32 / RATE as f32;
        let sung: Vec<Option<f32>> = (0..n)
            .map(|i| {
                let t = i as f32 * hop_secs;
                let sag = if t > 0.5 { -0.3 * (t - 0.5) / 0.5 } else { 0.0 };
                Some(64.0 + sag + 0.3 * (std::f32::consts::TAU * 5.5 * t).sin())
            })
            .collect();
        let c = contour(&sung);
        let mut t = Tuning::snap(&[note(0, n, 64.0)], c_major());
        t.notes[0].drift = 1.0;
        let curve = t.curve(&c, RATE);
        let out: Vec<f32> = sung
            .iter()
            .zip(&curve)
            .map(|(m, s)| m.unwrap() + s)
            .collect();
        // Mean pitch over the last 200 ms: was ~63.75, now back near 64.
        let tail = &out[n - secs(0.2)..n - secs(0.02)];
        let mean = tail.iter().sum::<f32>() / tail.len() as f32;
        assert!((mean - 64.0).abs() < 0.05, "tail mean {mean}");
        // Vibrato depth in the middle is kept within 10 %.
        let mid = &out[secs(0.3)..secs(0.7)];
        let depth = (mid.iter().cloned().fold(f32::MIN, f32::max)
            - mid.iter().cloned().fold(f32::MAX, f32::min))
            / 2.0;
        assert!((depth - 0.3).abs() < 0.03, "vibrato depth {depth}");
    }

    #[test]
    fn ramp_between_notes_has_no_step() {
        // Two notes corrected −0.3 and +0.2 st with a 60 ms glide between them.
        let (a, g) = (secs(0.3), secs(0.06));
        let mut midi = vec![Some(64.3); a];
        midi.extend((0..g).map(|k| Some(64.3 + 0.9 * k as f32 / g as f32)));
        midi.extend(vec![Some(64.8); a]);
        let c = contour(&midi);
        let t = Tuning::snap(&[note(0, a, 64.3), note(a + g, 2 * a + g, 64.8)], c_major());
        let curve = t.curve(&c, RATE);
        assert!((curve[a / 2] + 0.3).abs() < 1e-4);
        assert!((curve[a + g + a / 2] - 0.2).abs() < 1e-4);
        let max_step = curve
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        // 0.5 st spread over at least MIN_RAMP: no jump bigger than a few hops' worth.
        assert!(max_step < 0.5 / 4.0, "step {max_step}");
        // Adjacent notes (no gap at all) also ramp.
        let c2 = contour(&[vec![Some(64.3); a], vec![Some(64.8); a]].concat());
        let t2 = Tuning::snap(&[note(0, a, 64.3), note(a, 2 * a, 64.8)], c_major());
        let curve2 = t2.curve(&c2, RATE);
        let step2 = curve2
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step2 < 0.5 / 2.0, "adjacent step {step2}");
    }

    #[test]
    fn split_measures_each_half() {
        let a = secs(0.3);
        let c = contour(&[vec![Some(57.1); a], vec![Some(58.9); a]].concat());
        let mut t = Tuning::snap(&[note(0, 2 * a, 58.0)], c_major());
        let at = a as i64 * HOP as i64;
        assert!(!t.split(0, HOP as i64, &c, RATE), "too close to the start");
        assert!(t.split(0, at, &c, RATE));
        assert_eq!(t.notes.len(), 2);
        assert!((t.notes[0].sung - 57.1).abs() < 1e-3);
        assert!((t.notes[1].sung - 58.9).abs() < 1e-3);
        assert_eq!((t.notes[0].target, t.notes[1].target), (57.0, 59.0));
        assert_eq!((t.notes[0].end, t.notes[1].start), (at, at));
        // Joining them again measures the whole span.
        assert!(t.join(0, &c));
        assert_eq!(t.notes.len(), 1);
        assert_eq!((t.notes[0].start, t.notes[0].end), (0, 2 * at));
        assert!(!t.join(0, &c), "no next note");
    }

    #[test]
    fn join_keeps_a_hand_set_target() {
        let a = secs(0.2);
        let c = contour(&vec![Some(60.0); 3 * a]);
        let mut t = Tuning::snap(&[note(0, a, 60.0), note(a, 3 * a, 60.0)], c_major());
        t.set_target(0, 61.5);
        assert!(t.join(0, &c));
        assert_eq!(t.notes[0].target, 61.5);
        assert!(t.notes[0].manual);
    }

    #[test]
    fn rekey_leaves_hand_edits_alone() {
        let mut t = Tuning::snap(
            &[note(0, 10, 65.8), note(10, 20, 66.2), note(20, 30, 71.0)],
            c_major(),
        );
        t.set_target(0, 66.0); // F#4 by hand
        t.rekey(Scale::new(7, ScaleKind::Major)); // G major has F#
        assert_eq!(t.notes[0].target, 66.0);
        assert_eq!(t.notes[1].target, 66.0, "66.2 now snaps to F#");
        assert_eq!(t.notes[2].target, 71.0);
        t.rekey(c_major());
        assert_eq!(t.notes[0].target, 66.0, "still kept");
        // 66.2 in C major: G (0.8 away) is nearer than F (1.2).
        assert_eq!(t.notes[1].target, 67.0);
    }

    #[test]
    fn changed_span_covers_the_note_and_its_neighbours() {
        let a = secs(0.3);
        let midi: Vec<Option<f32>> = (0..5)
            .flat_map(|k| {
                let mut v = vec![Some(60.0 + 2.0 * k as f32 + 0.2); a];
                v.extend(vec![None; secs(0.2)]);
                v
            })
            .collect();
        let c = contour(&midi);
        let stride = a + secs(0.2);
        let notes: Vec<Note> = (0..5)
            .map(|k| note(k * stride, k * stride + a, 60.0 + 2.0 * k as f32 + 0.2))
            .collect();
        let old_t = Tuning::snap(&notes, c_major());
        let old = old_t.curve(&c, RATE);
        let mut t = old_t.clone();
        t.set_target(2, 66.0);
        let new = t.curve(&c, RATE);
        let (from, to) = t.changed_span(&c, &old, &new).unwrap();
        assert_eq!(from, notes[1].start);
        assert_eq!(to, notes[3].end);
        // Outside it the curves agree.
        for i in 0..c.len() {
            let f = c.frame_of(i);
            if f < from || f >= to {
                assert_eq!(old[i], new[i], "hop {i}");
            }
        }
        assert_eq!(t.changed_span(&c, &new, &new), None);
    }

    #[test]
    fn render_span_reaches_the_nearest_quiet_point() {
        // Sound, then 30 ms of silence (too short for a 10 ms fade with its margins), sound,
        // 100 ms of silence, sound (the edit), a breath (sound, unvoiced or not), silence, sound.
        let ms = |m: usize| m * RATE as usize / 1000;
        let mut mono = Vec::new();
        let mut parts = Vec::new();
        for (len, loud) in [
            (300, true),
            (30, false),
            (300, true),
            (100, false),
            (400, true),
            (100, true),
            (120, false),
            (300, true),
        ] {
            parts.push(mono.len() as i64);
            mono.extend(std::iter::repeat_n(if loud { 0.3 } else { 0.0 }, ms(len)));
        }
        let loud = Loudness::new(&mono, RATE);
        let fade = ms(10) as i64;
        let start = 1000;
        let edit = (start + parts[4] + 100, start + parts[4] + 200);
        let (a, b) = render_span(&loud, start, edit, fade, RATE);
        // Starts in the 100 ms silence, ends in the 120 ms one (past the breath).
        assert!(
            a >= start + parts[3] && a + fade <= start + parts[4],
            "start {a}"
        );
        assert!(
            b - fade >= start + parts[6] && b <= start + parts[7],
            "end {b}"
        );
        // No quiet point before the first silence long enough: the take's start.
        let (a, _) = render_span(&loud, start, (start + 100, start + 200), fade, RATE);
        assert_eq!(a, start);
        let (_, b) = render_span(
            &loud,
            start,
            (start + parts[7] + 10, start + parts[7] + 20),
            fade,
            RATE,
        );
        assert_eq!(b, start + mono.len() as i64);
    }

    #[test]
    fn shift_curve_holds_past_its_ends() {
        let mut c = Contour::new(1000, HOP);
        c.push(Some(100.0), 0.9);
        c.push(Some(100.0), 0.9);
        let s = ShiftCurve::new(&c, vec![1.0, 2.0]);
        assert_eq!(s.at(0), 1.0);
        assert_eq!(s.at(1000 + HOP as i64 - 1), 1.0);
        assert_eq!(s.at(1000 + HOP as i64), 2.0);
        assert_eq!(s.at(1_000_000), 2.0);
    }

    #[test]
    fn predicted_contour_applies_the_curve() {
        let c = contour(&[Some(60.0), None, Some(62.0)]);
        let p = predicted_contour(&c, &[1.0, 1.0, -2.0]);
        assert!((hz_to_midi(p.hz[0]) - 61.0).abs() < 1e-3);
        assert_eq!(p.hz[1], 0.0);
        assert!((hz_to_midi(p.hz[2]) - 60.0).abs() < 1e-3);
    }
}
