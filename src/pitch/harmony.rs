//! Scale-aware harmony: the key of a sung line, and how far to shift each of its notes so the
//! shifted line moves a number of scale degrees away while staying in the key.
//!
//! A 3rd above in C major is +4 semitones on C, F and G but +3 on D, E, A and B. Each note is
//! snapped to its nearest scale note, moved by the scale degrees, and shifted by the whole
//! number of semitones between the two, so the singer's own intonation, vibrato and glides are
//! kept around the new note.

use serde::{Deserialize, Serialize};

use super::contour::Contour;
use super::note::hz_to_midi;
use crate::feedback::Note;

const NAMES: [&str; 12] = [
    "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];
const MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
/// Natural minor.
const MINOR: [i32; 7] = [0, 2, 3, 5, 7, 8, 10];
/// Krumhansl–Kessler key profiles (major, minor), from the tonic up.
const KK_MAJOR: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const KK_MINOR: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicalKey {
    /// Pitch class of the tonic, 0 = C.
    pub tonic: u8,
    pub minor: bool,
}

impl MusicalKey {
    /// All 24 keys: C major, C minor, C# major, …
    pub fn all() -> impl Iterator<Item = MusicalKey> {
        (0..12u8).flat_map(|tonic| [false, true].map(|minor| MusicalKey { tonic, minor }))
    }

    pub fn name(&self) -> String {
        format!(
            "{} {}",
            NAMES[self.tonic as usize],
            if self.minor { "minor" } else { "major" }
        )
    }

    fn scale(&self) -> &'static [i32; 7] {
        if self.minor { &MINOR } else { &MAJOR }
    }

    /// Absolute scale degree (7 per octave, 0 = the tonic in MIDI octave −1) of a MIDI note in
    /// the scale.
    fn degree_of(&self, midi: i32) -> Option<i32> {
        let rel = midi - self.tonic as i32;
        let idx = self.scale().iter().position(|&p| p == rel.rem_euclid(12))?;
        Some(rel.div_euclid(12) * 7 + idx as i32)
    }

    fn midi_of(&self, degree: i32) -> i32 {
        self.tonic as i32 + degree.div_euclid(7) * 12 + self.scale()[degree.rem_euclid(7) as usize]
    }

    /// The scale note nearest to a (fractional) MIDI pitch; ties go down.
    fn nearest_scale_note(&self, midi: f32) -> i32 {
        let r = midi.round() as i32;
        (r - 2..=r + 2)
            .filter(|&n| self.degree_of(n).is_some())
            .min_by(|&a, &b| (a as f32 - midi).abs().total_cmp(&(b as f32 - midi).abs()))
            .expect("every 5 semitones hold a scale note")
    }

    /// Semitones that move a note sung at `midi` by `steps` scale degrees (2 = a 3rd above,
    /// −4 = a 5th below, 7 = an octave above).
    pub fn shift(&self, midi: f32, steps: i32) -> i32 {
        let from = self.nearest_scale_note(midi);
        let degree = self.degree_of(from).expect("scale note");
        self.midi_of(degree + steps) - from
    }
}

/// The key that best explains a sung line: the pitch classes it dwells on, weighted by time and
/// voicing confidence, correlated with the Krumhansl–Kessler profiles. `None` with no voiced
/// frames.
pub fn detect_key(contour: &Contour) -> Option<MusicalKey> {
    let mut hist = [0f32; 12];
    for (&hz, &p) in contour.hz.iter().zip(&contour.prob) {
        if hz > 0.0 {
            hist[(hz_to_midi(hz).round() as i32).rem_euclid(12) as usize] += p.max(0.05);
        }
    }
    if hist.iter().all(|&h| h == 0.0) {
        return None;
    }
    MusicalKey::all().max_by(|a, b| key_score(&hist, *a).total_cmp(&key_score(&hist, *b)))
}

/// Pearson correlation of a pitch-class histogram with a key's profile.
fn key_score(hist: &[f32; 12], key: MusicalKey) -> f32 {
    let profile = if key.minor { &KK_MINOR } else { &KK_MAJOR };
    let p = |pc: usize| profile[(pc + 12 - key.tonic as usize) % 12];
    let (mh, mp) = (
        hist.iter().sum::<f32>() / 12.0,
        profile.iter().sum::<f32>() / 12.0,
    );
    let (mut num, mut dh, mut dp) = (0.0, 0.0, 0.0);
    for (pc, &h) in hist.iter().enumerate() {
        let (a, b) = (h - mh, p(pc) - mp);
        num += a * b;
        dh += a * a;
        dp += b * b;
    }
    num / (dh * dp).sqrt().max(f32::EPSILON)
}

/// Shift in semitones to apply at each song frame of a sung line, as change points
/// `(song_frame, semitones)` sorted by frame: each note's shift holds from halfway after the
/// previous note to halfway before the next, so glides and gaps take the shift of the nearer
/// note. Empty when `notes` is.
pub fn shift_curve(notes: &[Note], key: MusicalKey, steps: i32) -> Vec<(i64, i32)> {
    let mut out: Vec<(i64, i32)> = Vec::new();
    for (k, n) in notes.iter().enumerate() {
        let shift = key.shift(n.midi, steps);
        let from = match k {
            0 => i64::MIN,
            _ => (notes[k - 1].end + n.start) / 2,
        };
        if out.last().is_none_or(|&(_, s)| s != shift) {
            out.push((from, shift));
        }
    }
    out
}

/// The shift a curve from [`shift_curve`] gives at a song frame (0 for an empty curve).
pub fn shift_at(curve: &[(i64, i32)], frame: i64) -> i32 {
    let i = curve.partition_point(|&(f, _)| f <= frame);
    if i == 0 {
        curve.first().map_or(0, |c| c.1)
    } else {
        curve[i - 1].1
    }
}

/// "3rd above", "5th below", "octave above", for a number of scale degrees.
pub fn steps_name(steps: i32) -> String {
    let n = steps.unsigned_abs();
    let interval = match n {
        0 => return "unison".into(),
        7 => "octave".to_string(),
        1 => "2nd".into(),
        2 => "3rd".into(),
        _ => format!("{}th", n + 1),
    };
    format!("{interval} {}", if steps > 0 { "above" } else { "below" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pitch::note::midi_to_hz;

    const C_MAJOR: MusicalKey = MusicalKey {
        tonic: 0,
        minor: false,
    };

    #[test]
    fn thirds_above_stay_in_c_major() {
        // C D E F G A B → E F G A B C D
        let shifts: Vec<i32> = [60, 62, 64, 65, 67, 69, 71]
            .iter()
            .map(|&m| C_MAJOR.shift(m as f32, 2))
            .collect();
        assert_eq!(shifts, [4, 3, 3, 4, 4, 3, 3]);
    }

    #[test]
    fn fifths_below_and_octaves() {
        // A 5th below in C major: C → F (−7), but F → B (−6, a diminished 5th).
        assert_eq!(C_MAJOR.shift(60.0, -4), -7);
        assert_eq!(C_MAJOR.shift(65.0, -4), -6);
        for m in [60.0, 62.0, 71.0] {
            assert_eq!(C_MAJOR.shift(m, 7), 12);
            assert_eq!(C_MAJOR.shift(m, -7), -12);
        }
    }

    #[test]
    fn off_pitch_and_chromatic_notes_snap_to_the_scale() {
        // A flat E (−30 ¢) is still E: a 3rd above is G, +3.
        assert_eq!(C_MAJOR.shift(63.7, 2), 3);
        // A minor: A → C (+3), C → E (+4).
        let a_minor = MusicalKey {
            tonic: 9,
            minor: true,
        };
        assert_eq!(a_minor.shift(57.0, 2), 3);
        assert_eq!(a_minor.shift(60.0, 2), 4);
        // F# in C major snaps down to F: a 3rd above moves it +4 (to A#).
        assert_eq!(C_MAJOR.shift(66.0, 2), 4);
    }

    fn line(midis: &[f32]) -> Contour {
        let mut c = Contour::new(0, 256);
        for &m in midis {
            for _ in 0..40 {
                c.push(Some(midi_to_hz(m)), 0.9);
            }
        }
        c
    }

    #[test]
    fn detects_major_and_minor_keys() {
        // G major scale, tonic and fifth held longest.
        let g = line(&[
            67., 69., 71., 72., 74., 76., 78., 79., 67., 74., 67., 71., 74., 79.,
        ]);
        assert_eq!(detect_key(&g).map(|k| k.name()).as_deref(), Some("G major"));
        // D minor arpeggios and scale.
        let d = line(&[
            62., 65., 69., 62., 64., 65., 67., 69., 70., 72., 62., 65., 69., 62.,
        ]);
        assert_eq!(detect_key(&d).map(|k| k.name()).as_deref(), Some("D minor"));
        assert_eq!(detect_key(&Contour::new(0, 256)), None);
    }

    #[test]
    fn curve_switches_halfway_between_notes() {
        let note = |start, end, midi| Note { start, end, midi };
        let notes = [
            note(0, 100, 60.0),
            note(200, 300, 62.0),
            note(300, 400, 62.2),
        ];
        let curve = shift_curve(&notes, C_MAJOR, 2);
        assert_eq!(curve, vec![(i64::MIN, 4), (150, 3)]);
        assert_eq!(shift_at(&curve, -50), 4);
        assert_eq!(shift_at(&curve, 149), 4);
        assert_eq!(shift_at(&curve, 150), 3);
        assert_eq!(shift_at(&curve, 10_000), 3);
        assert_eq!(shift_at(&[], 0), 0);
    }

    #[test]
    fn step_names() {
        assert_eq!(steps_name(2), "3rd above");
        assert_eq!(steps_name(-4), "5th below");
        assert_eq!(steps_name(7), "octave above");
        assert_eq!(steps_name(5), "6th above");
    }
}
