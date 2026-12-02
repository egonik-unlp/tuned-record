//! Tuning takes: the snap dialog, tune mode and its edits, and re-rendering them.
//!
//! Every edit replaces the tuned take's [`Tuning`], redraws its predicted contour at once, saves
//! `tune.json`, and queues a region re-render on the tune renderer thread (one at a time per
//! take; edits made meanwhile are covered by the next one).

use std::collections::HashMap;

use super::*;
use crate::audio::stretch::SPLICE_FADE_SECS;
use crate::pitch::tune::{Loudness, ShiftCurve, Tuning, render_span};

/// Undo snapshots kept per tuned take.
const HISTORY_CAP: usize = 200;
/// Lead-in and tail around a note when auditioning it.
const AUDITION_PRE_SECS: f32 = 0.1;
const AUDITION_POST_SECS: f32 = 0.05;

/// Choosing the scale to snap a take to.
pub struct SnapDialog {
    pub source: u32,
    pub scale: Scale,
    /// Key detected from the take, shown as the default.
    pub detected: Scale,
}

/// Editing one tuned take's notes on the plot.
pub struct TuneMode {
    pub take: u32,
    /// Indices of the selected notes, ascending.
    pub selected: Vec<usize>,
    /// The key-change popup is open with this scale chosen.
    pub change_key: Option<Scale>,
    /// Center and drift (%) shown while a slider is dragged, before they are applied.
    pub amounts: Option<(f32, f32)>,
}

/// Whole-tuning snapshots for undo and redo, per tuned take, in memory only.
#[derive(Default)]
pub struct TuneHistory {
    undo: Vec<Tuning>,
    redo: Vec<Tuning>,
}

impl TuneHistory {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

/// A note to play once its edit is heard: when the render for `generation` is in.
#[derive(Clone, Copy)]
pub struct PendingAudition {
    take: u32,
    generation: u64,
    start: i64,
    end: i64,
}

/// What the tune maps of [`App`] start as.
pub fn histories() -> HashMap<u32, TuneHistory> {
    HashMap::new()
}

impl App {
    // ---- snapping ---------------------------------------------------------------------------

    /// Opens the snap dialog for a take, with the key detected from what was sung.
    pub fn open_snap(&mut self, source: u32) {
        let Some(t) = self
            .session
            .as_ref()
            .and_then(|s| s.take_index(source).map(|i| &s.takes[i]))
        else {
            return;
        };
        match harmony::detect_key(&t.contour) {
            Some(key) => {
                self.snap = Some(SnapDialog {
                    source,
                    scale: key,
                    detected: key,
                })
            }
            None => self.error(format!("Take {source} has no sung notes to tune.")),
        }
    }

    /// Queues the snap chosen in the dialog; the tuned take appears once rendered.
    pub fn snap_take(&mut self) {
        let Some(d) = self.snap.take() else { return };
        if self.recording() {
            return;
        }
        let Some(s) = &mut self.session else { return };
        let Some(i) = s.take_index(d.source) else {
            return;
        };
        let t = &s.takes[i];
        let (Some(audio), true) = (t.audio.clone(), t.analysed) else {
            return;
        };
        let (contour, start_frame) = (t.contour.clone(), t.entry.start_frame);
        let id = self.reserve_take_id();
        let Some(s) = &self.session else { return };
        let _ = self.jobs.send(Job::Tune {
            id,
            source: d.source,
            audio,
            contour,
            scale: d.scale,
            rate: s.rate(),
            start_frame,
            project_dir: s.project.dir.clone(),
        });
        self.hint(format!(
            "Tuning take {} → take {id} in {}…",
            d.source,
            d.scale.name()
        ));
    }

    /// Takes the next take id now (so a take recorded meanwhile gets the one after) and tells the
    /// disk thread.
    pub(super) fn reserve_take_id(&mut self) -> u32 {
        let Some(s) = &mut self.session else { return 0 };
        let id = s.project.manifest.next_take_id;
        s.project.manifest.next_take_id += 1;
        if let Some(err) = s.save_now() {
            self.error(err);
        }
        let s = self.session.as_ref().unwrap();
        if let Some(ctl) = &self.disk_ctl {
            let _ = ctl.send(DiskControl::SetTarget {
                takes_dir: s.project.takes_dir(),
                next_id: s.project.manifest.next_take_id,
            });
        }
        id
    }

    /// A snapped take is on disk: adds it to the project.
    pub(super) fn tuned(
        &mut self,
        project_dir: PathBuf,
        entry: TakeEntry,
        audio: Arc<Audio>,
        orig: Arc<Audio>,
        orig_contour: Contour,
        tuning: Tuning,
    ) {
        let Some(s) = &mut self.session else { return };
        if s.project.dir != project_dir {
            return; // another project was opened meanwhile; it is recovered there
        }
        let id = entry.id;
        let label = entry.tuned_label().unwrap_or_default();
        s.project.manifest.takes.push(entry.clone());
        s.project.manifest.takes.sort_by_key(|t| t.id);
        if let Some(err) = s.save_now() {
            self.error(err);
        }
        let s = self.session.as_mut().unwrap();
        let rate = s.rate();
        let tune = TuneState::new(tuning, orig_contour, Some(orig), rate);
        let at = s.takes.partition_point(|t| t.entry.id < id);
        s.takes.insert(
            at,
            TakeState {
                analysed: true,
                tune: Some(tune),
                ..TakeState::new(entry, Some(audio), Contour::new(0, LIVE_HOP as u32))
            },
        );
        let t = &mut s.takes[at];
        t.contour = t.tune.as_ref().unwrap().predicted();
        s.rescore_take(at);
        self.selected_take = Some(id);
        self.push_playback();
        self.hint(format!(
            "Take {id} added: {label}. Press Tune on its row to edit its notes."
        ));
    }

    // ---- tune mode --------------------------------------------------------------------------

    /// The tuned take being edited and its state.
    pub fn tune_take(&self) -> Option<&TakeState> {
        let id = self.tune.as_ref()?.take;
        let s = self.session.as_ref()?;
        s.takes.get(s.take_index(id)?).filter(|t| t.tune.is_some())
    }

    pub fn tune_history(&self) -> Option<&TuneHistory> {
        self.tune_histories.get(&self.tune.as_ref()?.take)
    }

    /// Enters tune mode on a tuned take, or leaves it.
    pub fn toggle_tune(&mut self, id: u32) {
        if self.tune.as_ref().is_some_and(|m| m.take == id) {
            self.leave_tune();
            return;
        }
        self.leave_tune();
        let Some(s) = &mut self.session else { return };
        let Some(i) = s.take_index(id) else { return };
        if s.takes[i].tune.is_none() {
            return;
        }
        self.tune = Some(TuneMode {
            take: id,
            selected: Vec::new(),
            change_key: None,
            amounts: None,
        });
        self.selected_take = Some(id);
        self.load_original(id);
    }

    /// Leaves tune mode; the original audio is let go once nothing needs it.
    pub fn leave_tune(&mut self) {
        let Some(m) = self.tune.take() else { return };
        if let Some(s) = &mut self.session
            && let Some(i) = s.take_index(m.take)
            && let Some(ts) = &mut s.takes[i].tune
            && !ts.in_flight
            && ts.dirty.is_none()
        {
            ts.orig = None;
        }
    }

    /// Asks for a tuned take's original audio unless it is here or on its way.
    fn load_original(&mut self, id: u32) {
        let Some(s) = &mut self.session else { return };
        let Some(i) = s.take_index(id) else { return };
        let path = s.project.take_file(id, "orig.wav");
        let Some(ts) = &mut s.takes[i].tune else {
            return;
        };
        if ts.orig.is_none() && !ts.loading_orig {
            ts.loading_orig = true;
            let _ = self.tune_jobs.send(Job::LoadOriginal { id, path });
        }
    }

    pub(super) fn original_loaded(
        &mut self,
        id: u32,
        path: PathBuf,
        result: Result<Arc<Audio>, String>,
    ) {
        let Some(s) = &mut self.session else { return };
        if s.project.take_file(id, "orig.wav") != path {
            return; // from a project closed since
        }
        let Some(i) = s.take_index(id) else { return };
        let Some(ts) = &mut s.takes[i].tune else {
            return;
        };
        ts.loading_orig = false;
        match result {
            Ok(a) => {
                ts.orig = Some(a);
                self.dispatch_retune(id);
            }
            Err(e) => self.error(format!(
                "Take {id}'s original audio could not be read, so its edits can't be heard: {e}"
            )),
        }
    }

    // ---- edits ------------------------------------------------------------------------------

    /// Applies `edit` to the tuning of the take in tune mode (given the original contour and the
    /// rate); when it changes anything, records the previous tuning for undo and commits it.
    fn edit_tuning(&mut self, edit: impl FnOnce(&mut Tuning, &Contour, u32) -> bool) -> bool {
        let Some(id) = self.tune.as_ref().map(|m| m.take) else {
            return false;
        };
        let Some(t) = self.tune_take() else {
            return false;
        };
        let ts = t.tune.as_ref().unwrap();
        let rate = self.session.as_ref().unwrap().rate();
        let old = ts.tuning.clone();
        let mut new = old.clone();
        if !edit(&mut new, &ts.orig_contour, rate) || new == old {
            return false;
        }
        let h = self.tune_histories.entry(id).or_default();
        h.undo.push(old);
        if h.undo.len() > HISTORY_CAP {
            h.undo.remove(0);
        }
        h.redo.clear();
        self.commit_tuning(id, new);
        true
    }

    /// Makes `new` the take's tuning: predicted contour, `tune.json`, the label's scale, and a
    /// re-render of what changed.
    fn commit_tuning(&mut self, id: u32, new: Tuning) {
        let Some(s) = &mut self.session else { return };
        let rate = s.rate();
        let Some(i) = s.take_index(id) else { return };
        let path = s.project.take_file(id, "tune.json");
        let t = &mut s.takes[i];
        let Some(ts) = &mut t.tune else { return };
        let curve = new.curve(&ts.orig_contour, rate);
        if let Some(r) = new.changed_span(&ts.orig_contour, &ts.curve, &curve) {
            ts.dirty = Some(ts.dirty.map_or(r, |(a, b)| (a.min(r.0), b.max(r.1))));
            ts.generation += 1;
            ts.current.store(ts.generation, Relaxed);
        }
        ts.tuning = new;
        ts.curve = curve;
        let saved = takes::save_tuning(&path, &ts.tuning);
        let scale = ts.tuning.scale;
        t.contour = ts.predicted();
        let relabel = t
            .entry
            .tuned
            .as_mut()
            .filter(|f| f.scale != scale)
            .map(|f| f.scale = scale)
            .is_some();
        if relabel {
            s.sync_take(i);
        }
        s.rescore_take(i);
        if let Err(e) = saved {
            self.error(format!("Could not save take {id}'s notes: {e:#}"));
        }
        self.dispatch_retune(id);
    }

    /// Starts a region render of what changed, unless one is running (its result triggers the
    /// next) or the original audio is not loaded yet (its arrival does).
    fn dispatch_retune(&mut self, id: u32) {
        let Some(s) = &mut self.session else { return };
        let rate = s.rate();
        let Some(i) = s.take_index(id) else { return };
        let wav = s.project.take_wav(id);
        let t = &mut s.takes[i];
        let render = t.audio.clone();
        let start_frame = t.entry.start_frame;
        let Some(ts) = &mut t.tune else { return };
        let (Some(region), false) = (ts.dirty, ts.in_flight) else {
            return;
        };
        let (Some(orig), Some(render)) = (ts.orig.clone(), render) else {
            self.load_original(id);
            return;
        };
        ts.in_flight = true;
        // Out to where the original is quiet, so the seams can't be heard.
        let fade = (SPLICE_FADE_SECS * rate as f32) as i64;
        let loud = ts
            .loudness
            .get_or_insert_with(|| Arc::new(Loudness::new(&orig.to_mono(), rate)))
            .clone();
        let region = render_span(&loud, start_frame, region, fade, rate);
        let _ = self.tune_jobs.send(Job::Retune {
            id,
            ticket: StretchTicket {
                generation: ts.generation,
                current: ts.current.clone(),
            },
            region,
            curve: ShiftCurve::new(&ts.orig_contour, ts.curve.clone()),
            orig,
            render,
            start_frame,
            rate,
            wav,
        });
    }

    /// A region render finished: swapped in when it is of the latest edit, else the next one
    /// (covering everything changed since the audio) starts.
    pub(super) fn retuned(
        &mut self,
        id: u32,
        ticket: StretchTicket,
        result: Result<Arc<Audio>, String>,
    ) {
        let Some(s) = &mut self.session else { return };
        let Some(i) = s.take_index(id) else { return };
        let t = &mut s.takes[i];
        let Some(ts) = &mut t.tune else { return };
        if !Arc::ptr_eq(&ts.current, &ticket.current) {
            return; // a take of a project closed since
        }
        ts.in_flight = false;
        if ticket.generation != ts.generation {
            self.dispatch_retune(id);
            return;
        }
        match result {
            Ok(audio) => {
                t.audio = Some(audio);
                ts.dirty = None;
                ts.error = None;
                self.push_playback();
                if let Some(a) = self.tune_audition
                    && a.take == id
                    && a.generation <= ticket.generation
                {
                    self.tune_audition = None;
                    if !self.playing() {
                        self.listen_range(id, a.start, a.end);
                    }
                }
                if self.tune.as_ref().is_none_or(|m| m.take != id) {
                    self.leave_tune_cleanup(id);
                }
            }
            Err(e) => {
                ts.error = Some(e.clone());
                self.hint(format!(
                    "Take {id}: the edit could not be rendered ({e}). It is kept and tried again with the next edit."
                ));
            }
        }
    }

    /// Lets go of the original audio of a take no longer in tune mode once its render is in.
    fn leave_tune_cleanup(&mut self, id: u32) {
        if let Some(s) = &mut self.session
            && let Some(i) = s.take_index(id)
            && let Some(ts) = &mut s.takes[i].tune
            && !ts.in_flight
            && ts.dirty.is_none()
        {
            ts.orig = None;
        }
    }

    /// Plays note `i` of the take in tune mode once its audio is current (at once if it is), if
    /// the transport is stopped.
    pub fn audition_note(&mut self, i: usize) {
        if self.playing() {
            return;
        }
        let Some(t) = self.tune_take() else { return };
        let ts = t.tune.as_ref().unwrap();
        let Some(n) = ts.tuning.notes.get(i) else {
            return;
        };
        let a = PendingAudition {
            take: t.entry.id,
            generation: ts.generation,
            start: n.start - self.secs(AUDITION_PRE_SECS),
            end: n.end + self.secs(AUDITION_POST_SECS),
        };
        if ts.rendering() {
            self.tune_audition = Some(a);
        } else {
            self.tune_audition = None;
            self.listen_range(a.take, a.start, a.end);
        }
    }

    /// Selects note `i` (adding it to the selection with `add`), or clears the selection.
    pub fn tune_select(&mut self, i: Option<usize>, add: bool) {
        let Some(m) = &mut self.tune else { return };
        match (i, add) {
            (None, _) => m.selected.clear(),
            (Some(i), true) => {
                if let Some(k) = m.selected.iter().position(|&s| s == i) {
                    m.selected.remove(k);
                } else {
                    m.selected.push(i);
                    m.selected.sort_unstable();
                }
            }
            (Some(i), false) => m.selected = vec![i],
        }
    }

    /// Sets the targets of some notes (by hand), then auditions the first of them.
    pub fn tune_move(&mut self, moves: &[(usize, f32)]) {
        let moved = self.edit_tuning(|t, _, _| {
            for &(i, target) in moves {
                t.set_target(i, target);
            }
            true
        });
        if moved && let Some(&(i, _)) = moves.first() {
            self.audition_note(i);
        }
    }

    /// Sets the center and/or drift amount of the selected notes.
    pub fn tune_amounts(&mut self, center: Option<f32>, drift: Option<f32>) {
        let sel = self
            .tune
            .as_ref()
            .map(|m| m.selected.clone())
            .unwrap_or_default();
        if sel.is_empty() {
            return;
        }
        self.edit_tuning(|t, _, _| {
            t.set_amounts(&sel, center, drift);
            true
        });
    }

    /// Splits note `i` at song frame `at`; the two halves become the selection.
    pub fn tune_split(&mut self, i: usize, at: i64) {
        if self.edit_tuning(|t, orig, rate| t.split(i, at, orig, rate)) {
            if let Some(m) = &mut self.tune {
                m.selected = vec![i, i + 1];
            }
        } else {
            self.hint("Too close to the note's edge to split it there.");
        }
    }

    /// Joins the two selected notes when they are neighbours.
    pub fn tune_join(&mut self) {
        let sel = self
            .tune
            .as_ref()
            .map(|m| m.selected.clone())
            .unwrap_or_default();
        match sel[..] {
            [a, b] if b == a + 1 => {
                if self.edit_tuning(|t, orig, _| t.join(a, orig))
                    && let Some(m) = &mut self.tune
                {
                    m.selected = vec![a];
                }
            }
            _ => self.hint("Select two neighbouring notes (click, then Ctrl+click) to join them."),
        }
    }

    /// Changes the tuned take's scale: notes not set by hand are snapped to it.
    pub fn tune_rekey(&mut self, scale: Scale) {
        self.edit_tuning(|t, _, _| {
            t.rekey(scale);
            true
        });
    }

    /// Undoes (or with `redo`, redoes) the last tune edit of the take in tune mode.
    pub fn tune_undo(&mut self, redo: bool) {
        let Some(id) = self.tune.as_ref().map(|m| m.take) else {
            return;
        };
        let Some(current) = self
            .tune_take()
            .map(|t| t.tune.as_ref().unwrap().tuning.clone())
        else {
            return;
        };
        let Some(h) = self.tune_histories.get_mut(&id) else {
            return;
        };
        let (from, to) = if redo {
            (&mut h.redo, &mut h.undo)
        } else {
            (&mut h.undo, &mut h.redo)
        };
        let Some(prev) = from.pop() else {
            self.hint(if redo {
                "Nothing to redo."
            } else {
                "Nothing to undo."
            });
            return;
        };
        to.push(current);
        if let Some(m) = &mut self.tune {
            m.selected.retain(|&i| i < prev.notes.len());
        }
        self.commit_tuning(id, prev);
    }

    /// Forgets a deleted take's tune state.
    pub(super) fn forget_tune(&mut self, id: u32) {
        self.tune_histories.remove(&id);
        if self.tune.as_ref().is_some_and(|m| m.take == id) {
            self.tune = None;
        }
        if self.tune_audition.is_some_and(|a| a.take == id) {
            self.tune_audition = None;
        }
    }
}
