# Design: add-scale-tuning

> Graph references come from `graphify-out/graph.json` built at `9b44459`. The Graphify MCP did not connect, and the graph predates the harmony work in the working tree (`pitch::harmony`, `stretch::transpose`, the harmony job), so those are named by path. **Prerequisite (decided at the proposal gate):** the harmony work is committed separately before this change starts. This change extends it but does not specify it.

## Approach

### The pipeline: harmony's path with a different shift

```
 snap (once)                                                   every edit
 ───────────                                                   ──────────
 source take audio ──copy──► take-NNN.orig.wav ─────────────┐
 source take .f0   ──copy──► take-NNN.orig.f0 ──► notes()   │   Tuning (notes, scale)
                                                  │         │        │ edit
                                        snap to scale       │        ▼
                                                  ▼         │   tune_curve(notes, orig contour)
                                   take-NNN.tune.json ◄─────┼──      │ (semitones per hop)
                                                            ▼        ▼
                                                   stretch::transpose(orig[region], curve)
                                                            │
                                                            ▼ splice (crossfade inside region)
                                                   take-NNN.wav  = current render ──► Playback / export
```

The source take is never touched. The tuned take always renders from **its own copy** of the original (`orig.wav`, `orig.f0`), so it is independent of the source and edits never stack processing (decision D1).

### Data model (graph://node:project_mod_takeentry, graph://community:7)

- `TakeEntry` gains `tuned: Option<TunedFrom>`, next to `harmony`. `TunedFrom { source: u32, scale: Scale }` lives in the manifest. The take list label ("tuned take 3 · A harmonic minor") is built from it without loading anything.
- The note list goes in a sidecar, `take-NNN.tune.json`, like `.scores.json`:

```rust
struct Tuning { format: u32, notes: Vec<TuneNote> }
struct TuneNote {
    start: i64, end: i64,   // song frames
    sung: f32,              // fractional MIDI, core median of the original contour over [start,end)
    target: f32,            // fractional MIDI (scale note, or any cent after a Shift move)
    center: f32,            // 0..=1, default 1
    drift: f32,             // 0..=1, default 0
    manual: bool,           // edited by hand → kept on key change
}
```

- Files of a tuned take: `take-NNN.wav` (current render, so every existing reader works unchanged), `.orig.wav`, `.orig.f0`, `.tune.json`, `.start`. `Project::delete_take` (graph://node:project_mod_project) adds the three new extensions. `list_take_wavs` ignores `take-NNN.orig.wav` because `"NNN.orig"` does not parse as an id, so orphan recovery doesn't pick up the copies.

### Scales (`pitch::harmony`)

`MusicalKey { tonic, minor }` becomes `Scale { tonic, kind: ScaleKind }` with `ScaleKind = Chromatic | Major | NaturalMinor | HarmonicMinor`. The interval tables gain harmonic minor `[0,2,3,5,7,8,11]` and chromatic (all 12). `nearest_scale_note` becomes public and returns a fractional-free MIDI note. Chromatic is plain `round()`.

- **Serde compatibility:** manifests written by the harmony work hold `key = { tonic, minor }`. `Scale` deserializes both shapes: a legacy `minor: bool` maps to `Major`/`NaturalMinor`. It always serializes the new shape.
- **Key detection** stays on the 24 Krumhansl–Kessler keys and returns `Major` or `NaturalMinor`. Harmonic minor and chromatic are only chosen by hand (decision D7).
- **Harmony with the new scales:** `shift(midi, steps)` counts degrees of the chosen scale. In chromatic one degree is one semitone, so the harmony dialog labels steps as semitones ("+4 semitones") when chromatic is selected, and as intervals otherwise.

### The tuning curve (`pitch::tune`, new)

`tune_curve(notes, orig_contour) -> Vec<f32>` gives one shift in semitones per contour hop (256 frames, the same grid `transpose` reads at its `SHIFT_CHUNK`):

```
 inside note k:     s(t) = center_k · (target_k − sung_k)
                         + drift_k  · (sung_k − slow(t))        slow = contour (MIDI) smoothed by a
                                                                ~250 ms moving mean over voiced hops:
                                                                follows drift, averages vibrato out
 between k and k+1: raised-cosine ramp from s_k(end_k) to s_{k+1}(start_{k+1}) across the gap,
                    at most 120 ms long, centred on the gap's midpoint (hold outside it)
 before first / after last note: hold that note's edge value
```

- At `drift = 0` the note is moved as a block: vibrato, wobble and scoops are kept around the target (Melodyne's "pitch center"). The drift term removes only the part of the pitch that `slow` follows, so vibrato (5–7 Hz, averaged out by a 250 ms window) survives.
- Harmony keeps its integer `shift_curve`, which is unchanged.

### Snapping (graph://node:project_worker_job, graph://node:project_worker_run)

A new `Job::Tune { id, source, audio, contour, scale, rate, start_frame, project_dir }`, dispatched like `Job::Harmonise` (id reserved up front, disk thread retargeted):

1. `feedback::notes(contour, rate)` (graph://node:feedback_mod_notes) gives the note spans. `sung` = the core median it already computes. `target` = `scale.nearest(sung)`.
2. Write `orig.wav`, `orig.f0`, `tune.json`, `.start`.
3. Render the whole take with `stretch::transpose(orig, rate, |k| curve[(k)/hop])` and write `take-NNN.wav`.
4. `WorkerEvent::Tuned { project_dir, entry, audio, tuning, orig_contour }`. The app inserts the take as it does for `Harmonised`. Its displayed contour is the **predicted contour** (below), so it needs no pYIN pass.

`feedback` exposes a `note_pitch(contour, start, end) -> Option<f32>` helper (the core median). Split and join use it to give each resulting note its own `sung`.

### Re-rendering after an edit (decision D3)

An edit changes `tuning` → the app computes the **changed span**: the hops where the old and new `tune_curve` differ. That span is widened to whole neighbouring notes, so the region's edges fall where the curve didn't change. When the render is dispatched, it is widened again on each side to the **nearest quiet point of the original audio**: the 10 ms crossfade plus 20 ms either side at least 40 dB below the take's mean level (`SEAM_QUIET_DB`, `SEAM_MARGIN_SECS`), or the take's edge when there is none. The original's level is measured once per take in 2 ms blocks (`tune::Loudness`), so the search takes well under a millisecond. Then:

```
 Job::Retune { id, generation, region: [a,b), curve: Arc<[f32]>, orig: Arc<Audio>, render: Arc<Audio> }
   1. transpose(orig[a − PRE .. b + POST], curve)      PRE/POST ≈ 100 ms of context so the stretcher
                                                        is settled before a and after b
   2. out = render.clone(); write the new [a,b) into it with ~10 ms equal-power crossfades at a and b
   3. WorkerEvent::Retuned { id, generation, audio: Arc::new(out) }
```

- Outside `[a,b)` the samples are copied from the previous render, so they're **identical sample for sample**. Inside, the crossfades sit where the original is quiet, so both renders are nearly silent there and the seams aren't heard.
- **Why pauses, not the neighbour notes' edges (decided 2026-12-01, after measuring).** The stretcher accumulates output phase from wherever it starts, so a region rendered alone is a phase-rotated copy of the full render: with no shift they match to −124 dB, with a 0.3 st shift they differ by about −7 dB for the whole region and never converge. Crossfading two phase-rotated copies of a sung note cancels partials: a 4.5 dB dip in the 5 ms level with a 10 ms fade, 7–12 dB with 30 ms (longer is worse). With the seam in the middle of an 80 ms pause the envelope deviation is −30 dB relative to the take level; at a pause's edges, stretcher tails and pre-echo bring it to −10…−14 dB. The cost: in legato runs the region reaches past the neighbour notes. The crossfade is equal gain (raised cosine), not equal power: near the seams old and new are nearly the same signal.
- **Quiet in the audio, not unvoiced in pYIN (measured 2026-12-01 on real takes).** A first version put seams at the middle of unvoiced runs (≥ 50 ms) of the contour. On three real takes of the jp-tema-jp project (5 edits each, a note moved +2 st), the worst seam came out at −9 to −23 dB relative to the take level (5 ms envelope against a full render). Unvoiced stretches are often breaths or consonants at −7 to −18 dB. Searching the audio for quiet instead, with a 5 ms margin: −16 to −38 dB, because the stretcher smears onsets and tails into short silences. With a 20 ms margin: −36 to −44 dB worst per take, with regions of 1–31 s rendering in 30–400 ms (a 160 s take renders in full in 1.5 s). A 40–60 ms margin bought a few dB more for regions up to 37 s.
- **Generations:** each edit bumps the take's generation. A `Retuned` with a stale generation is dropped. While a render is in flight, later edits queue at most one follow-up job, which covers the union of pending spans and starts from the latest render.
- The app swaps the take's `Arc<Audio>` and calls `push_playback()`. The mixer takes an immutable `Playback` snapshot (graph://node:audio_mixer_playback), so nothing new runs in the callback, and the old buffer is retired off the audio thread as now.
- **Disk:** the worker writes `take-NNN.wav` and `tune.json` after the splice. A burst of edits coalesces through the follow-up job. `tune.json` is also written synchronously on every edit (it's small), so a crash loses at most audio that is re-renderable from `tune.json` + `orig.wav`. On open, if the render's mtime is older than `tune.json`, the take is re-rendered fully.
- A key change or undo of a key change can touch every note. The changed span is then the whole take, which is a full render with the same code path.

### Predicted contour (decision D4)

The tuned take's displayed contour is `orig_contour.hz[i] · 2^(curve[i]/12)`, recomputed on every edit (a few thousand multiplies). The plot redraws at once while the audio follows within about a second. The rendered audio is not analysed again.

### Undo (decision D5)

`App` holds a `TuneHistory { take: u32, undo: Vec<Tuning>, redo: Vec<Tuning> }` of whole-`Tuning` snapshots (hundreds of notes, a few KB each, capped at 200). Every edit pushes the previous state and clears `redo`. Ctrl+Z / Ctrl+Shift+Z swap states and go through the same changed-span → `Retune` path as an edit. A key change also changes `TunedFrom.scale`, so the snapshot holds the scale too. History is per tuned take, kept in memory only, and dropped when the project closes or that take is deleted.

### Tune mode on the plot (graph://node:ui_plot_show, graph://node:ui_plot_plotview, graph://node:ui_plot_drag)

- `PlotInput` gains `tune: Option<TuneView>` (the take's notes, scale, selection, predicted contour). `PlotResponse` gains `tune_edit: Option<TuneAction>` (Move / SetAmounts / Split / Join / Select / Audition). The plot stays a pure view, and `App` applies the actions (as with `seek` / `offset`).
- `Drag` gains `MoveNotes { ids, start_targets, accum }`. **Hit-testing decides the gesture** at `drag_started`: a press on a note block moves notes, anything else falls through to the existing Pan / Ctrl+Transpose. Snapped motion follows the existing Shift convention: snapped to scale notes by default, free cents with Shift.
- Click selects (Ctrl+click adds), double-click on a note splits it at that frame, and J joins the two selected adjacent notes. Esc or the take's "Tune" toggle leaves tune mode.
- Scale lines: horizontal rules at each scale note in view, the tonic stronger. They are drawn under the notes.
- Drawing: note blocks at `target`, the predicted contour through them, and the original contour dimmed. Hand-edited notes get a small mark.

### Audition

On drop or click, when the `Retuned` for that edit arrives (or at once for a plain click), the app plays `[note.start − 100 ms, note.end + 50 ms]` of the tuned take alone. It reuses the listen-to-take path (`listen_to_take` / `advance_audition`) with a range. Auditioning while the transport plays is skipped.

### Hints (graph://community:8)

- **Snap dialog:** a short paragraph (what snapping does, that the source take stays, that edits happen in tune mode), the detected key as default, and the scale picker.
- **Tune bar:** a permanent strip under the plot while tune mode is on. It shows the scale and the gestures (`drag: move (snap) · Shift: free · double-click: split · J: join · Ctrl+Z / Ctrl+Shift+Z`). This is not the 8 s `hint()`, which disappears.
- **Hover readout** on a note: `E4 −23 ¢ → E4 · center 100 % · drift 0 %`, plus "edited" if manual.
- `README.md` gets a "Tuning a take" section.

### Decisions taken during implementation

- **Drift smoothing is per note, two passes of a 250 ms moving mean.** One pass left about 20 % of a 5.5 Hz vibrato in `slow`, and subtracting it widened the vibrato (±0.30 → ±0.36 st in the test). Two passes leave about 5 %. The mean runs over the note's own frames only, so a neighbouring note at another pitch can't pull a note's slow pitch near its edges.
- **Ramps have a minimum length (30 ms).** Adjacent notes with no gap (e.g. after a split) would otherwise step, so the ramp reaches into both notes when the gap is shorter than that. The maximum is still 120 ms.
- **What `manual` means.** It means *target or amounts set by hand*. Split and join are structural: the halves of a split inherit the note's `manual`. Halves that weren't manual are each snapped to the scale from their own sung pitch, and manual halves keep the target. A join is manual if either side was. It keeps the target and amounts of the longer manual side, or snaps if neither was manual.
- **The scale lives in `Tuning`** (so an undo snapshot covers a key change). `TunedFrom.scale` in the manifest is a display copy for the take label, rewritten whenever the tuning is saved.
- **The chromatic scale is stored with tonic 0.** It is the same set on every tonic, and normalising keeps `Scale` equality meaningful (the "detected" mark, undo diffs). The tonic picker is disabled for it.
- **Tune renders run on a second worker thread** (`tune-render`: `Job::Retune`, `Job::LoadOriginal`). The main worker runs one job at a time, and a reference analysis or a practice-speed render there takes seconds, which would break the about-1 s target. The second thread reports no progress and no `Idle`, so it can't clear the main worker's progress line.
- **One render in flight per take; `dirty` is the union of every span changed since the audio on screen.** A render whose generation went stale stops early (its progress callback checks the ticket), isn't written to disk, and is dropped; the follow-up covers `dirty`, so it never builds on a render that was dropped. A `Retuned` carries its ticket, and the app matches it by pointer, so a render that finishes after another project opens can't land on a take there with the same id.
- **Stale render on open:** a tuned take's WAV is re-rendered from `.orig.wav` when it is missing, unreadable or older than `tune.json`. The WAV is written through a temporary file and a rename.
- **A tuned take has no `.f0`.** Its contour is predicted from `.orig.f0` and the tuning, both on open and after each edit, so it's never analysed with pYIN.
- **Harmony with the chromatic scale counts semitones.** The interval list and labels switch ("+4 semitones"), and switching between chromatic and a 7-note scale resets the interval to the default (a 3rd, or +4 semitones).

## Archivos a modificar

| Archivo | Cambio |
|---|---|
| `src/pitch/harmony.rs` | `MusicalKey` → `Scale`/`ScaleKind` (chromatic, harmonic minor), legacy serde, public `nearest`, semitone steps in chromatic |
| `src/pitch/tune.rs` (new) | `Tuning`, `TuneNote`, snap, `tune_curve`, changed span, predicted contour, edits (move, amounts, split, join, re-key) |
| `src/pitch/mod.rs` | `pub mod tune` |
| `src/feedback/mod.rs` | expose `note_pitch` (core median of a span) |
| `src/audio/stretch.rs` | region helper: transpose a slice with context and splice with crossfades |
| `src/project/mod.rs` | `TunedFrom`, `TakeEntry.tuned`, label, delete extra files, file paths |
| `src/project/takes.rs` | `tune.json` load/save |
| `src/project/worker.rs` | `Job::Tune`, `Job::Retune`, events `Tuned` / `Retuned`, load tuning on open, stale-render check |
| `src/ui/app.rs` | snap dialog state, tune mode state, `TuneHistory`, edit → render dispatch, generations, audition, shortcuts (J, Ctrl+Z, Ctrl+Shift+Z, Esc) |
| `src/ui/session.rs` | `TakeState` holds `Tuning` / original audio (lazy) for tuned takes; predicted contour |
| `src/ui/plot.rs` | tune view: note blocks, scale lines, hit-testing, `MoveNotes` drag, split/select, hover readout |
| `src/ui/panels.rs` | "Snap to scale…" in take row, snap dialog, "Tune" toggle, tune bar, amount sliders, harmony dialog scale picker |
| `README.md` | "Tuning a take" |

## Alternativas consideradas

- **D1: Edit in place on the source take** (destructive or with an undo layer). Rejected: the user wants the first snap to create a new take, and keeping the recorded take untouched matches take-layering's "never modify an existing take".
- **D1b: Render from the source take's files** instead of a copy. Rejected at the interview: deleting the source would break the tuned take. The copy costs one more take's worth of disk.
- **D1c: Process the previous render again** on each edit. Rejected: artifacts accumulate with every pass, and rendering always from the original keeps edits order-independent.
- **D3a: Real-time resynthesis in the callback** (what Melodyne does). Rejected: it breaks the "no DSP added to the callback" constraint and needs stretcher latency compensation in the engine. Region rendering gives about 1 s feedback without touching the engine.
- **D3b: A full re-render on every edit.** Simpler, but it scales with take length and probably misses the 1 s target on long takes (to be confirmed by the first task's measurement). It remains the path for key changes.
- **D4: Analyse the render again with pYIN** for the display. Rejected: seconds per edit for a contour we can predict exactly from the curve.
- **D5: Command-pattern undo** (inverse operations). Rejected: snapshots of a few-KB note list are simpler and can't drift out of sync, and split/join inverses are fiddly.
- **D6: Notes in `project.toml`.** Rejected: hundreds of notes would bloat a manifest that is rewritten on every mixer change. A sidecar matches `.scores.json`.
- **D7: Detect harmonic minor / chromatic automatically.** Rejected: the KK profiles separate major and minor, but a harmonic-vs-natural decision rests on a few leading tones and would flip-flop. The user picks it.
- **Re-segmenting the tuned take** on every load. Rejected: once tuned, the note list is user data (split/join), so it is stored, not derived.

## Riesgos

- **Segmentation of sung takes.** `feedback::notes` was tuned for guide stems. On the singer's takes it may merge or split notes badly. Split/join is the escape hatch. Watch the first real takes, and tune `NOTE_*` only if needed, since those constants also drive note-targets.
- **Splice artifacts.** Resolved by seaming where the original is quiet (see Re-rendering after an edit): −36 dB or better on the real takes measured. Residual risk: a take with no quiet point (a continuous drone, or room noise above −40 dB of the take level) renders out to its edges, which is a full render of about 2 s instead of about 1 s. Tests check bit-identity outside the region and envelope continuity across seams.
- **Render speed.** The about-1 s target assumes a region of a few seconds transposes in well under a second. Measured 2026-11-26 with `cargo run --release --example render_timing` (mono, 48 kHz, varying shift): a 180 s synthetic line renders in full in 1.75 s (103× real time), and a real 160 s take (`take-005.wav`) in 2.0 s (80×). A 3 s region with 2 × 100 ms context takes 35–41 ms. So a full re-render would miss the 1 s target and the region render (D3) is needed, with margin to spare: even a 30 s region stays under 0.5 s. A key change (full render, about 2 s) shows render progress rather than meeting the 1 s target. Debug builds are several times slower, so timing claims hold for release only.
- **Memory.** A tuned take in tune mode holds the original + render + the copy made during the splice: about 3 × 35 MB for a 3-minute mono take at 48 kHz. Load the original lazily, only in tune mode.
- **Drift filter.** The 250 ms window is a guess. Too short and vibrato counts as drift. Too long and it misses fast scoops. It's a constant with a test on synthetic vibrato + sag.
- **Large shifts.** Moving a note several semitones with formants kept can sound processed. That is inherent to the stretcher, the same as harmony.
- **Gesture conflicts.** Hit-testing notes must not take over a pan that starts on a note outside tune mode. Tune mode is explicit, and outside it nothing changes.
- **Serde of `Scale`.** Projects saved by the harmony work must still open. A test loads a legacy manifest.
- **Orphan recovery.** A crash between writing the tuned take's files and saving the manifest recovers it as a plain take: its `take-NNN.wav` render plays, but it isn't editable. That's acceptable. Restoring tuning from a found `tune.json` is a possible follow-up.
- **Stale graph.** `graphify-out` predates the harmony files. After the harmony commit, `graphify update .` should run so `/opsx:apply` and distill see `pitch::harmony` and `pitch::tune`.
