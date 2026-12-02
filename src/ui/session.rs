//! The open project as the UI sees it: loaded audio, reference, takes, and the mix built from them.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use crate::audio::mixer::{Audio, Playback, Solo, Track, db_to_gain, source_audible, take_audible};
use crate::audio::speed::Ratio;
use crate::feedback::{self, IN_TUNE_CENTS, Note, Phrase, PhraseScore};
use crate::pitch::contour::Contour;
use crate::pitch::live::{BRIDGE_GAP_SECS, HOP as LIVE_HOP};
use crate::pitch::note::{cents_between, midi_to_hz};
use crate::pitch::tune::{Loudness, Tuning, predicted_contour};
use crate::project::export::ExportInput;
use crate::project::{Project, SourceKind, TakeEntry, TakeSource, takes};

const SAVE_DEBOUNCE: Duration = Duration::from_millis(300);
/// Pass scores are computed this long after the playhead leaves a phrase (live detector delay).
const SCORE_MARGIN_SECS: f32 = 0.1;
/// A note counts as reached after the voice stays in tune with it this long...
pub const REACHED_SECS: f32 = 0.1;
/// ...or, for a note shorter than that, this share of the note.
const REACHED_SHORT_SHARE: f32 = 0.5;

pub struct TakeState {
    pub entry: TakeEntry,
    pub audio: Option<Arc<Audio>>,
    /// Best contour available: pYIN once analysed, the live contour while/after recording.
    pub contour: Contour,
    pub analysed: bool,
    pub scores: Vec<PhraseScore>,
    /// Set on a tuned take whose notes could be loaded: it can be edited in tune mode.
    pub tune: Option<TuneState>,
}

/// A tuned take's notes and what re-rendering them needs. Its `TakeState::contour` is the
/// predicted contour (the original's, shifted by the tuning curve), so the plot follows each edit
/// at once while the audio is re-rendered.
pub struct TuneState {
    pub tuning: Tuning,
    /// The contour of the original take the tuning renders from.
    pub orig_contour: Contour,
    /// `tuning.curve(orig_contour)`, kept to find what the next edit changes.
    pub curve: Vec<f32>,
    /// The original audio: loaded on entering tune mode (or kept from the snap).
    pub orig: Option<Arc<Audio>>,
    /// The original's level, measured when first needed: where a re-render may be spliced in.
    pub loudness: Option<Arc<Loudness>>,
    pub loading_orig: bool,
    /// Bumped on every edit; a render for an older one is dropped (and stops early).
    pub generation: u64,
    pub current: Arc<AtomicU64>,
    /// A region render is running on the tune renderer.
    pub in_flight: bool,
    /// Song frames changed since the audio was last rendered: what the next render covers.
    pub dirty: Option<(i64, i64)>,
    /// The last render failed: retried with the next edit.
    pub error: Option<String>,
}

impl TuneState {
    pub fn new(tuning: Tuning, orig_contour: Contour, orig: Option<Arc<Audio>>, rate: u32) -> Self {
        Self {
            curve: tuning.curve(&orig_contour, rate),
            tuning,
            orig_contour,
            orig,
            loudness: None,
            loading_orig: false,
            generation: 0,
            current: Arc::new(AtomicU64::new(0)),
            in_flight: false,
            dirty: None,
            error: None,
        }
    }

    /// The contour the tuned take sounds like with the current curve.
    pub fn predicted(&self) -> Contour {
        predicted_contour(&self.orig_contour, &self.curve)
    }

    /// Whether its audio lags behind the notes (a render is running or due).
    pub fn rendering(&self) -> bool {
        self.dirty.is_some()
    }
}

impl TakeState {
    /// A take as recorded or generated, before analysis.
    pub fn new(entry: TakeEntry, audio: Option<Arc<Audio>>, contour: Contour) -> Self {
        Self {
            entry,
            audio,
            contour,
            analysed: false,
            scores: Vec::new(),
            tune: None,
        }
    }

    pub fn frames(&self) -> i64 {
        self.audio.as_ref().map_or_else(
            || self.contour.end_frame() - self.entry.start_frame,
            |a| a.frames() as i64,
        )
    }
}

/// A row of the takes list. As what ▶ plays (bypassing mute and solo): a take with the backing,
/// or a source alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Take(u32),
    Source(SourceKind),
}

/// The sources rendered for one practice speed (see `audio::stretch`).
pub struct Stretched {
    pub speed: Ratio,
    pub backing: Option<Arc<Audio>>,
    pub vocals: Option<Arc<Audio>>,
}

pub struct Session {
    pub project: Project,
    /// False when the project's sample rate differs from the audio server's.
    pub rate_ok: bool,
    pub backing: Option<Arc<Audio>>,
    pub vocals: Option<(Arc<Audio>, [u8; 32])>,
    pub reference: Option<Contour>,
    /// The backing's contour, for its pitch tools (analysed when they are first turned on).
    pub backing_contour: Option<Contour>,
    /// A backing analysis is on its way.
    pub analysing_backing: bool,
    pub phrases: Vec<Phrase>,
    pub takes: Vec<TakeState>,
    /// Sources rendered for the selected practice speed (none at 100 %).
    pub stretched: Option<Stretched>,
    pub lyrics: Option<crate::lyrics::Lyrics>,
    /// The target segmented into steady notes (untransposed), see [`Session::refresh_notes`].
    pub notes: Vec<Note>,
    /// What `notes` were computed from: target take, contour start, hop and length.
    notes_key: Option<(Option<u32>, i64, u32, usize)>,
    dirty_since: Option<Instant>,
}

impl Session {
    pub fn new(project: Project, rate_ok: bool) -> Self {
        Self {
            lyrics: project.load_lyrics(),
            project,
            rate_ok,
            backing: None,
            vocals: None,
            reference: None,
            backing_contour: None,
            analysing_backing: false,
            phrases: Vec::new(),
            takes: Vec::new(),
            stretched: None,
            notes: Vec::new(),
            notes_key: None,
            dirty_since: None,
        }
    }

    pub fn rate(&self) -> u32 {
        self.project.manifest.sample_rate
    }

    pub fn set_reference(&mut self, c: Contour) {
        self.phrases = feedback::phrases(&c, self.rate());
        self.reference = Some(c);
        for i in 0..self.takes.len() {
            self.rescore_take(i);
        }
    }

    /// Recomputes and stores a take's phrase scores (pYIN contour only).
    pub fn rescore_take(&mut self, i: usize) {
        let Some(r) = &self.reference else { return };
        let t = &mut self.takes[i];
        if !t.analysed {
            return;
        }
        t.scores = feedback::score_all(r, &t.contour, &self.phrases);
        let _ = takes::save_scores(
            &self.project.take_file(t.entry.id, "scores.json"),
            &t.scores,
        );
    }

    pub fn take_index(&self, id: u32) -> Option<usize> {
        self.takes.iter().position(|t| t.entry.id == id)
    }

    /// Copies a take's UI state into the manifest and schedules a save.
    pub fn sync_take(&mut self, i: usize) {
        let e = self.takes[i].entry.clone();
        if let Some(m) = self.project.take_mut(e.id) {
            *m = e;
        }
        self.mark_dirty();
    }

    pub fn mark_dirty(&mut self) {
        self.dirty_since.get_or_insert_with(Instant::now);
    }

    /// Saves the manifest once changes have settled; returns an error message on failure.
    pub fn save_if_due(&mut self) -> Option<String> {
        if self
            .dirty_since
            .is_some_and(|t| t.elapsed() >= SAVE_DEBOUNCE)
        {
            self.dirty_since = None;
            if let Err(e) = self.project.save() {
                return Some(format!("Could not save the project: {e:#}"));
            }
        }
        None
    }

    pub fn save_now(&mut self) -> Option<String> {
        self.dirty_since = None;
        self.project
            .save()
            .err()
            .map(|e| format!("Could not save the project: {e:#}"))
    }

    pub fn has_source(&self, kind: SourceKind) -> bool {
        match kind {
            SourceKind::Backing => self.backing.is_some(),
            SourceKind::Vocals => self.vocals.is_some(),
        }
    }

    /// What is soloed: any take, any source (that is in the project).
    pub fn solo(&self) -> Solo {
        let m = &self.project.manifest;
        Solo {
            takes: self.takes.iter().any(|t| t.entry.soloed),
            sources: SourceKind::ALL
                .into_iter()
                .any(|k| self.has_source(k) && m.source_mix(k).soloed),
        }
    }

    /// Solos `row` alone: one row is soloed at a time, so every other row's solo goes off.
    pub fn solo_only(&mut self, row: Row) {
        for i in 0..self.takes.len() {
            let on = row == Row::Take(self.takes[i].entry.id);
            if self.takes[i].entry.soloed != on {
                self.takes[i].entry.soloed = on;
                self.sync_take(i);
            }
        }
        for kind in SourceKind::ALL {
            let mut m = self.project.manifest.source_mix(kind);
            let on = row == Row::Source(kind);
            if m.soloed != on {
                m.soloed = on;
                self.project.manifest.set_source_mix(kind, m);
                self.mark_dirty();
            }
        }
    }

    pub fn take_audible(&self, t: &TakeState) -> bool {
        take_audible(t.entry.muted, t.entry.soloed, self.solo())
    }

    pub fn source_audible(&self, kind: SourceKind) -> bool {
        let m = self.project.manifest.source_mix(kind);
        source_audible(m.muted, m.soloed, self.solo())
    }

    /// Whether a row is heard by Play (`listen` = None) or by ▶ on a row.
    fn source_heard(&self, kind: SourceKind, listen: Option<Row>) -> bool {
        match listen {
            None => self.source_audible(kind),
            Some(Row::Take(_)) => kind == SourceKind::Backing,
            Some(Row::Source(k)) => k == kind,
        }
    }

    fn take_heard(&self, t: &TakeState, listen: Option<Row>) -> bool {
        match listen {
            None => self.take_audible(t),
            Some(Row::Take(id)) => id == t.entry.id,
            Some(Row::Source(_)) => false,
        }
    }

    /// The contour of what a harmony or tuned take would be made from, once it is analysed.
    pub fn source_contour(&self, src: TakeSource) -> Option<&Contour> {
        match src {
            TakeSource::Take(id) => self
                .takes
                .iter()
                .find(|t| t.entry.id == id && t.analysed && t.audio.is_some())
                .map(|t| &t.contour),
            TakeSource::Track(SourceKind::Vocals) => self.reference.as_ref(),
            TakeSource::Track(SourceKind::Backing) => self.backing_contour.as_ref(),
        }
    }

    /// Audio (as it is: the jobs downmix a source to mono), contour and start frame of what a
    /// harmony or tuned take is made from; a source starts at song t=0.
    pub fn source_material(&self, src: TakeSource) -> Option<(Arc<Audio>, Contour, i64)> {
        let contour = self.source_contour(src)?.clone();
        match src {
            TakeSource::Take(id) => {
                let t = &self.takes[self.take_index(id)?];
                Some((t.audio.clone()?, contour, t.entry.start_frame))
            }
            TakeSource::Track(SourceKind::Vocals) => {
                Some((self.vocals.as_ref()?.0.clone(), contour, 0))
            }
            TakeSource::Track(SourceKind::Backing) => Some((self.backing.clone()?, contour, 0)),
        }
    }

    /// Takes a source out of the project (see [`Project::remove_source`]). Without the vocal stem
    /// there is no reference, no phrases and no phrase scores (they were scored against it).
    pub fn remove_source(&mut self, kind: SourceKind) -> anyhow::Result<()> {
        self.project.remove_source(kind)?;
        match kind {
            SourceKind::Backing => {
                self.backing = None;
                self.backing_contour = None;
                self.analysing_backing = false;
            }
            SourceKind::Vocals => {
                self.vocals = None;
                self.reference = None;
                self.phrases.clear();
                for t in &mut self.takes {
                    t.scores.clear();
                    let p = self.project.take_file(t.entry.id, "scores.json");
                    if p.exists() {
                        std::fs::remove_file(p)?;
                    }
                }
            }
        }
        if let Some(st) = &mut self.stretched {
            match kind {
                SourceKind::Backing => st.backing = None,
                SourceKind::Vocals => st.vocals = None,
            }
        }
        Ok(())
    }

    /// The backing and guide stem as rendered for `speed`: the originals at 100 %, the stretched
    /// copies below (none if they are not rendered for that speed).
    fn sources_at(&self, speed: Ratio) -> (Option<&Arc<Audio>>, Option<&Arc<Audio>>) {
        if speed.is_one() {
            (self.backing.as_ref(), self.vocals.as_ref().map(|(a, _)| a))
        } else {
            match &self.stretched {
                Some(st) if st.speed == speed => (st.backing.as_ref(), st.vocals.as_ref()),
                _ => (None, None),
            }
        }
    }

    /// Whether every source has been rendered for `speed`, so it can play.
    pub fn ready_at(&self, speed: Ratio) -> bool {
        let (b, v) = self.sources_at(speed);
        b.is_some() == self.backing.is_some() && v.is_some() == self.vocals.is_some()
    }

    /// What the engine should play at `speed`: the sources and takes audible under mute/solo,
    /// each at its volume; or, with `listen`, what ▶ on that row plays. Below 100 % (practice)
    /// the stretched sources only: takes are recorded at 100 % and stay silent.
    pub fn playback(&self, listen: Option<Row>, speed: Ratio) -> Playback {
        let mut tracks = Vec::new();
        let (backing, vocals) = self.sources_at(speed);
        for (kind, audio) in [(SourceKind::Backing, backing), (SourceKind::Vocals, vocals)] {
            if let (Some(a), true) = (audio, self.source_heard(kind, listen)) {
                tracks.push(Track {
                    audio: a.clone(),
                    start: 0,
                    gain: db_to_gain(self.project.manifest.source_mix(kind).volume_db),
                    speed,
                });
            }
        }
        for t in self.takes.iter().filter(|_| speed.is_one()) {
            if let (Some(a), true) = (&t.audio, self.take_heard(t, listen)) {
                tracks.push(Track {
                    audio: a.clone(),
                    start: t.entry.start_frame,
                    gain: db_to_gain(t.entry.volume_db),
                    speed,
                });
            }
        }
        Playback { tracks }
    }

    pub fn song_frames(&self) -> i64 {
        let b = self.backing.as_ref().map_or(0, |a| a.frames() as i64);
        let v = self.vocals.as_ref().map_or(0, |(a, _)| a.frames() as i64);
        let t = self
            .takes
            .iter()
            .map(|t| t.entry.start_frame + t.frames())
            .max()
            .unwrap_or(0);
        b.max(v).max(t)
    }

    pub fn export_input(&self) -> ExportInput {
        ExportInput {
            name: self.project.name(),
            rate: self.rate(),
            backing: self.backing.clone(),
            backing_mix: self.project.manifest.backing_mix,
            stem_frames: self.vocals.as_ref().map_or(0, |(a, _)| a.frames()),
            guide_soloed: self.vocals.is_some() && self.project.manifest.guide.soloed,
            takes: self
                .takes
                .iter()
                .filter_map(|t| Some((t.entry.clone(), t.audio.clone()?)))
                .collect(),
        }
    }

    /// What Play (or ▶ on a row, `listen`) outputs at `speed`, in words (for the transport bar).
    pub fn plays_summary(&self, listen: Option<Row>, speed: Ratio) -> String {
        let mut parts: Vec<String> = SourceKind::ALL
            .into_iter()
            .filter(|&k| self.has_source(k) && self.source_heard(k, listen))
            .map(|k| k.name().to_string())
            .collect();
        let takes: Vec<String> = self
            .takes
            .iter()
            .filter(|t| t.audio.is_some() && speed.is_one())
            .filter(|t| self.take_heard(t, listen))
            .map(|t| t.entry.name())
            .collect();
        if !takes.is_empty() {
            parts.push(takes.join(", "));
        }
        let what = if !parts.is_empty() {
            parts.join(" + ")
        } else if self.backing.is_none() && self.vocals.is_none() && self.takes.is_empty() {
            "nothing yet — import a backing track or a vocal stem, or record a take".into()
        } else {
            "nothing — every track is muted or left out by a solo".into()
        };
        if speed.is_one() {
            what
        } else {
            format!("{what} at {} % (practice — takes muted)", speed.percent())
        }
    }

    /// Guide offset in cents.
    pub fn offset(&self) -> f32 {
        self.project.manifest.guide.offset_cents as f32
    }

    /// The contour the singer aims at: the target take when one is chosen, else the reference.
    /// The offset applies to it.
    pub fn target(&self) -> Option<&Contour> {
        match self.project.manifest.guide.target_take {
            Some(id) => self
                .takes
                .iter()
                .find(|t| t.entry.id == id)
                .map(|t| &t.contour),
            None => self.reference.as_ref(),
        }
    }

    /// Re-segments the target into notes when it changed (another target, or its contour was
    /// re-analysed or grew). Cheap when nothing changed; call once per frame.
    pub fn refresh_notes(&mut self) {
        let key = self.target().map(|c| {
            (
                self.project.manifest.guide.target_take,
                c.start_frame,
                c.hop,
                c.len(),
            )
        });
        if key != self.notes_key {
            self.notes = self
                .target()
                .map(|c| feedback::notes(c, self.rate()))
                .unwrap_or_default();
            self.notes_key = key;
        }
    }

    /// The target note sounding at a song frame, if any (none in gaps and glides).
    pub fn target_note_at(&self, frame: i64) -> Option<Note> {
        let i = self.notes.partition_point(|n| n.end <= frame);
        self.notes.get(i).copied().filter(|n| n.contains(frame))
    }

    /// Pitch to sing at a song frame: the target note there, transposed by the offset.
    pub fn target_hz_at(&self, frame: i64) -> Option<f32> {
        let n = self.target_note_at(frame)?;
        Some(midi_to_hz(n.midi + self.offset() / 100.0))
    }

    /// Phrase containing `frame`, or else the next one after it.
    pub fn phrase_at_or_after(&self, frame: i64) -> Option<Phrase> {
        self.phrases.iter().copied().find(|p| p.end > frame)
    }
}

/// The current playback pass: what was sung since the transport last started or jumped, the
/// phrase scores computed from it as the playhead leaves each phrase, and the notes reached.
#[derive(Default)]
pub struct Pass {
    pub contour: Contour,
    pub scores: Vec<PhraseScore>,
    /// Start frames of the target notes reached in this pass.
    pub reached: HashSet<i64>,
    run: Option<InTuneRun>,
}

/// The voice staying in tune with one note: first and latest in-band song frames.
#[derive(Clone, Copy)]
struct InTuneRun {
    note: i64,
    first: i64,
    last: i64,
}

impl Pass {
    pub fn reset(&mut self) {
        self.contour = Contour::new(0, LIVE_HOP as u32);
        self.scores.clear();
        self.reached.clear();
        self.run = None;
    }

    /// Follows a live frame against the target note at its song frame (`note`, transposed pitch
    /// `note_hz`) and marks the note reached once the voice has stayed within the in-tune band
    /// long enough. Unvoiced gaps shorter than the live-line bridge do not break the run; an
    /// out-of-tune frame or another note does.
    pub fn track_reached(
        &mut self,
        song_frame: i64,
        hz: Option<f32>,
        note: Option<(Note, f32)>,
        rate: u32,
    ) {
        let Some((note, note_hz)) = note else {
            self.run = None;
            return;
        };
        let bridge = (BRIDGE_GAP_SECS * rate as f32) as i64 + LIVE_HOP as i64;
        let run = self
            .run
            .filter(|r| r.note == note.start && song_frame - r.last <= bridge);
        let Some(hz) = hz else {
            self.run = run;
            return;
        };
        if cents_between(hz, note_hz).abs() > IN_TUNE_CENTS {
            self.run = None;
            return;
        }
        let r = run.map_or(
            InTuneRun {
                note: note.start,
                first: song_frame,
                last: song_frame,
            },
            |r| InTuneRun {
                last: song_frame,
                ..r
            },
        );
        self.run = Some(r);
        let need = (REACHED_SECS * rate as f32)
            .min((note.end - note.start) as f32 * REACHED_SHORT_SHARE) as i64;
        // Each frame stands for one hop of voice.
        if r.last - r.first + LIVE_HOP as i64 >= need {
            self.reached.insert(note.start);
        }
    }

    pub fn add(&mut self, song_frame: i64, hz: Option<f32>, clarity: f32) {
        if self.contour.hop == 0 {
            self.reset();
        }
        self.contour.push_at(song_frame, hz, clarity);
    }

    /// Scores phrases the playhead has left that this pass covered.
    pub fn update_scores(
        &mut self,
        reference: &Contour,
        phrases: &[Phrase],
        playhead: i64,
        rate: u32,
    ) {
        if self.contour.is_empty() {
            return;
        }
        let margin = (SCORE_MARGIN_SECS * rate as f32) as i64;
        for p in phrases {
            let passed = p.end + margin <= playhead;
            let covered = p.end > self.contour.start_frame && p.start < self.contour.end_frame();
            if passed && covered && !self.scores.iter().any(|s| s.phrase == *p) {
                if let Some(cents) = feedback::shape_score(reference, &self.contour, *p) {
                    self.scores.push(PhraseScore { phrase: *p, cents });
                } else {
                    // Mark as evaluated (no score) so it's not recomputed every frame.
                    self.scores.push(PhraseScore {
                        phrase: *p,
                        cents: f32::NAN,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const E4: f32 = 329.63;

    fn note(start_ms: i64, len_ms: i64, hz: f32) -> (Note, f32) {
        let n = Note {
            start: start_ms * 48,
            end: (start_ms + len_ms) * 48,
            midi: crate::pitch::note::hz_to_midi(hz),
        };
        (n, hz)
    }

    /// Feeds live frames every hop over `[from_ms, to_ms)` at `hz` (None = unvoiced).
    fn sing(p: &mut Pass, target: (Note, f32), from_ms: i64, to_ms: i64, hz: Option<f32>) {
        let mut f = from_ms * 48;
        while f < to_ms * 48 {
            let at = Some(target).filter(|(n, _)| n.contains(f));
            p.track_reached(f, hz, at, RATE);
            f += LIVE_HOP as i64;
        }
    }

    fn cents(hz: f32, c: f32) -> f32 {
        hz * 2f32.powf(c / 1200.0)
    }

    #[test]
    fn held_long_enough_is_reached() {
        let t = note(0, 400, E4);
        let mut p = Pass::default();
        sing(&mut p, t, 0, 100, None);
        sing(&mut p, t, 100, 250, Some(cents(E4, 8.0)));
        assert!(p.reached.contains(&t.0.start));
    }

    #[test]
    fn too_short_is_not_reached() {
        let t = note(0, 400, E4);
        let mut p = Pass::default();
        sing(&mut p, t, 0, 100, Some(cents(E4, 60.0)));
        sing(&mut p, t, 100, 160, Some(E4));
        sing(&mut p, t, 160, 400, Some(cents(E4, 60.0)));
        assert!(p.reached.is_empty());
    }

    #[test]
    fn short_note_needs_half_its_length() {
        let g4 = 392.0;
        let t = note(0, 80, g4);
        let mut p = Pass::default();
        sing(&mut p, t, 0, 35, None);
        sing(&mut p, t, 35, 80, Some(g4));
        assert!(p.reached.contains(&t.0.start));
    }

    #[test]
    fn off_pitch_is_not_reached() {
        let t = note(0, 400, E4);
        let mut p = Pass::default();
        sing(&mut p, t, 0, 400, Some(cents(E4, -60.0)));
        assert!(p.reached.is_empty());
    }

    #[test]
    fn short_dropouts_do_not_break_the_run() {
        let t = note(0, 400, E4);
        let mut p = Pass::default();
        // 40 ms in tune, 30 ms dropout, 40 ms in tune: 110 ms bridged run.
        sing(&mut p, t, 0, 40, Some(E4));
        sing(&mut p, t, 40, 70, None);
        sing(&mut p, t, 70, 110, Some(E4));
        assert!(p.reached.contains(&t.0.start));

        // A real pause (80 ms) restarts it.
        let mut p = Pass::default();
        sing(&mut p, t, 0, 60, Some(E4));
        sing(&mut p, t, 60, 140, None);
        sing(&mut p, t, 140, 200, Some(E4));
        assert!(p.reached.is_empty());
    }

    fn flat_contour(start: i64, secs: f32, midi: f32) -> Contour {
        let mut c = Contour::new(start, 256);
        for _ in 0..(secs * RATE as f32 / 256.0) as usize {
            c.push(Some(midi_to_hz(midi)), 0.9);
        }
        c
    }

    #[test]
    fn notes_follow_the_chosen_target() {
        let dir =
            std::env::temp_dir().join(format!("tuned-record-test-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Session::new(Project::create(&dir, RATE).unwrap(), true);
        s.reference = Some(flat_contour(0, 0.5, 57.0));
        s.takes.push(TakeState {
            analysed: true,
            ..TakeState::new(
                TakeEntry::new(2, 4_800),
                None,
                flat_contour(4_800, 0.4, 61.0),
            )
        });
        s.refresh_notes();
        assert_eq!(s.notes.len(), 1);
        assert!((s.notes[0].midi - 57.0).abs() < 0.01);

        // Harmony against take 2, transposed +2 st.
        s.project.manifest.guide.target_take = Some(2);
        s.project.manifest.guide.offset_cents = 200;
        s.refresh_notes();
        assert_eq!(s.notes.len(), 1);
        assert!((s.notes[0].midi - 61.0).abs() < 0.01);
        assert_eq!(s.notes[0].start, 4_800);
        let hz = s.target_hz_at(10_000).unwrap();
        assert!(cents_between(hz, midi_to_hz(63.0)).abs() < 1.0, "{hz}");

        s.project.manifest.guide.target_take = None;
        s.refresh_notes();
        assert!((s.notes[0].midi - 57.0).abs() < 0.01);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- the mix ---------------------------------------------------------------------------

    fn mono(frames: usize) -> Arc<Audio> {
        Arc::new(Audio::mono(vec![0.1; frames]))
    }

    /// A backing, an audible guide and three takes, each with its own audio.
    fn mix_session(name: &str) -> Session {
        let dir = std::env::temp_dir().join(format!(
            "tuned-record-test-mix-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Session::new(Project::create(&dir, RATE).unwrap(), true);
        s.backing = Some(mono(1_000));
        s.vocals = Some((mono(1_000), [0; 32]));
        s.project.manifest.guide.audible = true;
        for id in 1..=3 {
            s.project.manifest.takes.push(TakeEntry::new(id, 100));
            s.takes.push(TakeState::new(
                TakeEntry::new(id, 100),
                Some(mono(200)),
                Contour::new(100, 256),
            ));
        }
        s
    }

    /// Names of what a playback holds, in order, and each one's gain.
    fn heard(s: &Session, pb: &Playback) -> Vec<(String, f32)> {
        let st = s.stretched.as_ref();
        pb.tracks
            .iter()
            .map(|tr| {
                let is = |a: Option<&Arc<Audio>>| a.is_some_and(|a| Arc::ptr_eq(a, &tr.audio));
                let name = if is(s.backing.as_ref()) || is(st.and_then(|x| x.backing.as_ref())) {
                    "backing".to_string()
                } else if is(s.vocals.as_ref().map(|(a, _)| a))
                    || is(st.and_then(|x| x.vocals.as_ref()))
                {
                    "guide voice".to_string()
                } else {
                    s.takes
                        .iter()
                        .find(|t| is(t.audio.as_ref()))
                        .map(|t| t.entry.name())
                        .unwrap()
                };
                (name, tr.gain)
            })
            .collect()
    }

    fn names(s: &Session, listen: Option<Row>, speed: Ratio) -> Vec<String> {
        heard(s, &s.playback(listen, speed))
            .into_iter()
            .map(|(n, _)| n)
            .collect()
    }

    fn set(s: &mut Session, kind: SourceKind, f: impl FnOnce(&mut crate::project::SourceMix)) {
        let mut m = s.project.manifest.source_mix(kind);
        f(&mut m);
        s.project.manifest.set_source_mix(kind, m);
    }

    const FULL: Ratio = Ratio::ONE;

    #[test]
    fn playback_follows_mute_and_solo() {
        let mut s = mix_session("rule");
        let all = ["backing", "guide voice", "take 1", "take 2", "take 3"];
        assert_eq!(names(&s, None, FULL), all);

        // Solo restricts takes; the sources keep playing.
        s.takes[1].entry.soloed = true;
        assert_eq!(names(&s, None, FULL), ["backing", "guide voice", "take 2"]);
        // Muting the soloed take leaves the sources alone (mute wins).
        s.takes[1].entry.muted = true;
        assert_eq!(names(&s, None, FULL), ["backing", "guide voice"]);
        set(&mut s, SourceKind::Vocals, |m| m.muted = true);
        assert_eq!(names(&s, None, FULL), ["backing"], "the backing alone");
        assert_eq!(s.plays_summary(None, FULL), "backing");
        s.takes[1].entry.muted = false;
        assert_eq!(s.plays_summary(None, FULL), "backing + take 2");

        // Soloing the backing silences every take and the unsoloed guide.
        set(&mut s, SourceKind::Vocals, |m| m.muted = false);
        set(&mut s, SourceKind::Backing, |m| m.soloed = true);
        assert_eq!(names(&s, None, FULL), ["backing"]);
        // The guide soloed too (takes still soloed): the two sources, no take.
        set(&mut s, SourceKind::Vocals, |m| m.soloed = true);
        assert_eq!(names(&s, None, FULL), ["backing", "guide voice"]);
        set(&mut s, SourceKind::Backing, |m| m.soloed = false);
        assert_eq!(names(&s, None, FULL), ["guide voice"]);
        assert_eq!(s.plays_summary(None, FULL), "guide voice");
        // A muted source is never heard, soloed or not.
        set(&mut s, SourceKind::Vocals, |m| m.muted = true);
        assert_eq!(names(&s, None, FULL), Vec::<String>::new());
        assert!(s.plays_summary(None, FULL).starts_with("nothing — "));
    }

    #[test]
    fn one_row_is_soloed_at_a_time() {
        let mut s = mix_session("solo-only");
        let soloed = |s: &Session| -> Vec<String> {
            let mut v: Vec<String> = SourceKind::ALL
                .into_iter()
                .filter(|&k| s.project.manifest.source_mix(k).soloed)
                .map(|k| k.name().to_string())
                .collect();
            v.extend(
                s.takes
                    .iter()
                    .filter(|t| t.entry.soloed)
                    .map(|t| t.entry.name()),
            );
            v
        };
        s.solo_only(Row::Take(2));
        assert_eq!(soloed(&s), ["take 2"]);
        assert_eq!(names(&s, None, FULL), ["backing", "guide voice", "take 2"]);
        s.solo_only(Row::Take(3));
        assert_eq!(soloed(&s), ["take 3"]);
        s.solo_only(Row::Source(SourceKind::Vocals));
        assert_eq!(soloed(&s), ["guide voice"]);
        assert_eq!(names(&s, None, FULL), ["guide voice"]);
        s.solo_only(Row::Source(SourceKind::Backing));
        assert_eq!(soloed(&s), ["backing"]);
        s.solo_only(Row::Take(1));
        assert_eq!(soloed(&s), ["take 1"]);
        // The manifest follows (a project saved with several solos is cleared the same way).
        assert!(s.project.take(1).unwrap().soloed);
        assert!(!s.project.manifest.backing_mix.soloed);
        let _ = std::fs::remove_dir_all(&s.project.dir);
    }

    #[test]
    fn listening_to_a_row_bypasses_mute_and_solo() {
        let mut s = mix_session("listen");
        set(&mut s, SourceKind::Backing, |m| m.muted = true);
        s.takes[0].entry.soloed = true;
        s.takes[2].entry.muted = true;
        let b = Some(Row::Source(SourceKind::Backing));
        assert_eq!(names(&s, b, FULL), ["backing"]);
        assert_eq!(s.plays_summary(b, FULL), "backing");
        let g = Some(Row::Source(SourceKind::Vocals));
        assert_eq!(names(&s, g, FULL), ["guide voice"]);
        let t = Some(Row::Take(3));
        assert_eq!(names(&s, t, FULL), ["backing", "take 3"]);
    }

    #[test]
    fn practice_speed_keeps_the_rule_and_volumes() {
        let mut s = mix_session("speed");
        let slow = Ratio::new(3, 5);
        s.stretched = Some(Stretched {
            speed: slow,
            backing: Some(mono(1_667)),
            vocals: Some(mono(1_667)),
        });
        set(&mut s, SourceKind::Backing, |m| m.volume_db = -12.0);
        let quieter = db_to_gain(-12.0);
        for speed in [FULL, slow] {
            let h = heard(&s, &s.playback(None, speed));
            assert_eq!(h[0], ("backing".into(), quieter), "at {}", speed.percent());
        }
        // Takes are silent below 100 %; the sources follow mute and solo there too.
        assert_eq!(names(&s, None, slow), ["backing", "guide voice"]);
        s.takes[1].entry.soloed = true;
        assert_eq!(names(&s, None, slow), ["backing", "guide voice"]);
        set(&mut s, SourceKind::Vocals, |m| m.soloed = true);
        assert_eq!(names(&s, None, slow), ["guide voice"]);
        set(&mut s, SourceKind::Vocals, |m| m.muted = true);
        assert_eq!(names(&s, None, slow), Vec::<String>::new());
        assert_eq!(
            names(&s, Some(Row::Source(SourceKind::Backing)), slow),
            ["backing"]
        );
        // The guide's level is its row's volume.
        set(&mut s, SourceKind::Vocals, |m| {
            m.muted = false;
            m.soloed = false;
            m.volume_db = -3.0;
        });
        s.takes[1].entry.soloed = false;
        let h = heard(&s, &s.playback(None, slow));
        assert_eq!(h[1], ("guide voice".into(), db_to_gain(-3.0)));
    }

    #[test]
    fn export_input_carries_the_backing_row() {
        let mut s = mix_session("export");
        set(&mut s, SourceKind::Backing, |m| m.volume_db = -6.0);
        set(&mut s, SourceKind::Vocals, |m| m.soloed = true);
        let e = s.export_input();
        assert_eq!(e.backing_mix.volume_db, -6.0);
        assert!(e.guide_soloed);
        s.vocals = None;
        assert!(!s.export_input().guide_soloed, "no stem, no guide solo");
    }

    // ---- removing a source -----------------------------------------------------------------

    #[test]
    fn removing_the_stem_then_importing_it_again() {
        use crate::pitch::harmony::{Scale, ScaleKind};
        use crate::project::{Source, TunedFrom};
        let mut s = mix_session("remove-stem");
        s.project.manifest.vocals = Some(Source {
            file: SourceKind::Vocals.file().into(),
            original_name: "vocals.wav".into(),
        });
        // Take 4: tuned from the guide voice.
        let tuned = TakeEntry {
            tuned: Some(TunedFrom {
                source: TakeSource::Track(SourceKind::Vocals),
                scale: Scale::new(9, ScaleKind::NaturalMinor),
            }),
            ..TakeEntry::new(4, 0)
        };
        s.project.manifest.takes.push(tuned.clone());
        s.takes
            .push(TakeState::new(tuned, Some(mono(300)), Contour::new(0, 256)));
        s.takes[0] = TakeState {
            analysed: true,
            ..TakeState::new(
                TakeEntry::new(1, 0),
                Some(mono(200)),
                flat_contour(0, 0.5, 57.3),
            )
        };
        let reference = flat_contour(0, 0.5, 57.0);
        s.set_reference(reference.clone());
        s.refresh_notes();
        assert_eq!(s.phrases.len(), 1);
        assert_eq!(s.takes[0].scores.len(), 1);
        assert!(!s.notes.is_empty());
        let scores = s.project.take_file(1, "scores.json");
        assert!(scores.exists());

        s.remove_source(SourceKind::Vocals).unwrap();
        s.refresh_notes();
        assert!(s.vocals.is_none() && s.reference.is_none());
        assert!(s.phrases.is_empty() && s.notes.is_empty());
        assert!(s.takes.iter().all(|t| t.scores.is_empty()));
        assert!(!scores.exists());
        assert!(s.project.manifest.vocals.is_none());
        // The tuned take keeps playing, and its label.
        assert!(names(&s, None, FULL).contains(&"take 4".to_string()));
        let t4 = &s.takes[s.take_index(4).unwrap()].entry;
        assert_eq!(
            t4.tuned_label().as_deref(),
            Some("tuned guide voice · A natural minor")
        );
        assert_eq!(s.solo(), Solo::default());

        // Imported again: the reference comes back with its phrases and the scores.
        s.vocals = Some((mono(1_000), [0; 32]));
        s.set_reference(reference);
        s.refresh_notes();
        assert_eq!(s.phrases.len(), 1);
        assert_eq!(s.takes[0].scores.len(), 1);
        assert!(scores.exists());
        assert!(!s.notes.is_empty());
        let _ = std::fs::remove_dir_all(&s.project.dir);
    }

    #[test]
    fn removing_the_backing() {
        let mut s = mix_session("remove-backing");
        set(&mut s, SourceKind::Backing, |m| {
            m.soloed = true;
            m.volume_db = -8.0;
        });
        s.backing_contour = Some(flat_contour(0, 0.2, 50.0));
        s.remove_source(SourceKind::Backing).unwrap();
        assert!(s.backing.is_none() && s.backing_contour.is_none());
        assert_eq!(
            s.project.manifest.source_mix(SourceKind::Backing),
            crate::project::SourceMix::default()
        );
        assert_eq!(
            names(&s, None, FULL),
            ["guide voice", "take 1", "take 2", "take 3"]
        );
        let _ = std::fs::remove_dir_all(&s.project.dir);
    }

    #[test]
    fn reset_clears_reached() {
        let t = note(0, 400, E4);
        let mut p = Pass::default();
        sing(&mut p, t, 0, 200, Some(E4));
        assert!(!p.reached.is_empty());
        p.reset();
        assert!(p.reached.is_empty());
    }
}
