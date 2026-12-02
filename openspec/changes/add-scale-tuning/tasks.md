# Tasks: add-scale-tuning

<!-- Tasks de implementación en orden. Ver design.md para el approach técnico. -->

## Implementation

### 0. Prerequisites
- [x] The harmony work (`src/pitch/harmony.rs`, `HarmonyOf`, harmony dialog and job, `stretch::transpose`) is committed separately before this change starts (decided at the proposal gate; design.md → header)
      _2026-11-26: split from the working tree into `23d731a` (harmony), `48174bd` (lyrics), `0b4b3cb` (input gain), `1bafba4` (Windows installer + Cargo.lock); each compiles alone, harmony's tree passes `cargo test --lib`._
- [ ] `graphify update .` after that commit, so the graph includes `pitch::harmony` and `stretch::transpose`
      _2026-12-01: blocked — the `graphify` CLI fails with `ModuleNotFoundError: No module named 'graphify'` (its Python package is missing)._
- [x] Measure: `stretch::transpose` time for a full 3-minute mono take and for a 3 s region with 100 ms context, in release. Record the numbers in design.md → Riesgos (render speed). If a region takes > 300 ms, reconsider `PRE`/`POST` before task 4
      _2026-11-26: `examples/render_timing.rs`; full 1.75–2.0 s, region 35–41 ms → region render confirmed, no change to PRE/POST._

### 1. Scales (specs/scale-tuning → Scales)
- [x] `MusicalKey` → `Scale { tonic, kind: ScaleKind }` with chromatic and harmonic minor tables; public `nearest`; degree stepping per kind (design.md → Scales)
- [x] Serde: deserialize legacy `{ tonic, minor }`; test that loads a manifest saved by the harmony work
- [x] Unit tests: harmonic minor keeps G# in A minor; chromatic snaps to the nearest semitone; existing harmony tests still pass with `Major`/`NaturalMinor`
- [x] Harmony dialog: tonic + type pickers; semitone step labels for chromatic (ui-ux.md → Harmony dialog)

### 2. Tuning model and curve (specs/scale-tuning → Pitch-center, Pitch-drift, Transitions, Splitting and joining, Changing the key)
- [x] `pitch::tune`: `Tuning`, `TuneNote`, `snap(notes, scale)`, edits (move, set amounts, split, join, re-key that skips `manual`) (design.md → Data model, The tuning curve)
- [x] `feedback::note_pitch(contour, start, end)` exposed (the core median `notes()` already uses)
- [x] `tune_curve`: center term, drift term with the 250 ms smoothed contour, raised-cosine ramps between notes (≤ 120 ms), hold at the edges
- [x] `changed_span(old, new)` widened to whole neighbouring notes; `predicted_contour(orig, curve)`
- [x] Unit tests: 50 % center → half the offset; synthetic vibrato + sag at drift 100 % → sag removed, vibrato depth kept within 10 %; ramp has no step between notes; split gives each half its own `sung`; re-key leaves manual notes alone; changed span of a single move covers only that note and its neighbours

### 3. Snapping a take (specs/scale-tuning → Snap a take to a scale, Tuned take persistence)
- [x] `TunedFrom` + `TakeEntry.tuned`, label, file paths for `orig.wav` / `orig.f0` / `tune.json`; `delete_take` removes them (design.md → Data model)
- [x] `tune.json` load/save in `project::takes`
- [x] `Job::Tune` / `WorkerEvent::Tuned`: segment, snap, copy original audio and contour, full render, write files (design.md → Snapping)
- [x] App: dispatch like `make_harmony` (reserve id, retarget disk thread), insert the tuned take with its predicted contour; "no sung notes" error
- [x] Open project: load `tuned` entries, `tune.json`, re-render if the WAV is older than `tune.json`; original audio loaded lazily on entering tune mode
- [x] Tests: snapped synthetic take (notes 20–40 ¢ off) → re-analysed with `offline::analyse`, every note within ±10 ¢ of its scale note, same length, onsets within 10 ms; deleting the source leaves the tuned take loadable and editable; save → reopen round-trip of a tuned take with edits

### 4. Region re-render (specs/scale-tuning → Hearing edits)
- [x] `stretch` region helper: transpose `orig[a−PRE .. b+POST]` with the curve, splice `[a,b)` into a copy of the render with ~10 ms equal-gain crossfades; `pitch::tune::render_span` picks `[a,b)` as the changed span extended on each side to the nearest point where the original audio is quiet (design.md → Re-rendering after an edit)
- [x] `Job::Retune` / `WorkerEvent::Retuned` with per-take generations; drop stale results; at most one queued follow-up covering the union of pending spans
      _2026-12-01: runs on its own `tune-render` thread (with `Job::LoadOriginal`), so an edit isn't queued behind a reference analysis or a practice-speed render on the main worker; a stale render stops early and isn't written (design.md → Decisions taken during implementation)._
- [x] App: swap the take's audio and `push_playback()`; write `tune.json` on every edit, the WAV from the worker after the splice
- [x] Tests: samples outside `[a,b)` are bit-identical to the previous render; with seams in pauses, the spliced result's 5 ms level envelope stays within −25 dB (relative to the take level) of a full render's across the seams; the region reaches out to the nearest quiet point, or the take's edge when there is none; stale generations are ignored
      _2026-12-01: decided with the user: waveform match against a full render (−40 dB) is unattainable, see design.md → Re-rendering after an edit._

### 5. Tune mode UI (specs/scale-tuning → Tune mode, Moving notes, Correction amounts, Splitting and joining, Undo and redo, Tuning hints)
- [x] Take row: "Snap to scale…" (recorded and harmony takes, disabled until analysed or while recording) and "Tune" toggle (tuned takes) (ui-ux.md → Take row)
- [x] Snap dialog with detected key default and the explanatory text (ui-ux.md → Snap dialog)
- [x] Plot tune view: scale lines, note blocks at target, predicted contour, dimmed original, selection outline, hand-edited dot (design.md → Tune mode on the plot)
- [x] Hit-testing at drag start: `MoveNotes` drag on a note (scale-snapped, Shift free), pan / Ctrl+transpose elsewhere unchanged; click/Ctrl+click select; double-click split; J join
- [x] Hover readout on notes (ui-ux.md → Note readout)
- [x] Tune bar: scale + `[change…]` popup, gesture list, Center/Drift sliders for the selection (ui-ux.md → Tune bar, Change key)
- [x] `TuneHistory` with Ctrl+Z / Ctrl+Shift+Z over every edit kind, through the same render path (design.md → Undo)
- [x] Audition on drop/click while stopped, after the matching `Retuned` arrives (design.md → Audition)
- [x] Shortcuts (J, Ctrl+Z, Ctrl+Shift+Z, Esc) active only in tune mode; check `handle_shortcuts` for clashes
- [x] Rendering progress underline and render-error hint (ui-ux.md → Pitch plot, tune mode states)

### 6. Documentation
- [x] README: "Tuning a take" section (snap, tune mode, gestures table, center vs drift, source take kept, export) and the keyboard table updated

## Validation

- [x] `cargo build --release` and `cargo test` pass; `cargo clippy` with no new warnings
- [x] Windows cross-build (`scripts/build-windows.sh`) still builds
      _2026-12-01: 110 tests pass, clippy clean, release and Windows setup build. The tune-mode UI (§5) is implemented but has not been run in the app yet: the manual checks below are its first run._
- [ ] Manual, on a real take: snap with the detected key; listen to the tuned take against the source; move a note, split one, join two, set drift on a sagging note, change the key with a hand-edited note present; undo/redo through all of them; each edit audible within about 1 s; no clicks at region seams
- [ ] Manual: delete the source take, reopen the project, keep editing the tuned take
- [ ] Manual: export; drop the tuned take's WAV into the DAW at 0 and check it lines up with the source take's WAV and carries the latest edits
- [ ] Manual: outside tune mode, plot pan / seek / Ctrl+drag transpose behave exactly as before
- [ ] A11y: snap dialog and harmony dialog operable by keyboard (Tab, Enter, Esc); sliders by arrow keys; selection and hand-edited marks visible without relying on colour; tune-mode shortcuts listed in the tune bar and README (ui-ux.md → Accesibilidad)

## Post-archive

- [ ] `/documenter distill <dated-change-id>` — **auto-ejecutado por `/opsx:archive`**.
      Solo correr a mano si el auto-trigger falló (re-run con el id completo con fecha,
      ej. `2026-11-26-add-scale-tuning`). Sincroniza el use-case (knowledge/modules/<m>/use-cases/) con los deltas del change
      (spec narrativa, decisiones, lore). Humano revisa y acepta edits propuestos.
