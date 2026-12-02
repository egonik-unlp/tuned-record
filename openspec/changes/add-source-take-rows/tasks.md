# Tasks: add-source-take-rows

<!-- Tasks de implementación en orden. Ver design.md para el approach técnico. -->

## Implementation

### 0. Prerequisites
- [ ] Specs only: archive `add-pitch-follow-recorder`, then `add-practice-aids`, before archiving this change, so the `audio-engine`, `audio-export` and `reference-contour` main specs exist for the MODIFIED deltas (proposal.md → Conflictos). Implementation does not wait.

### 1. Audibility rule (specs/audio-engine → Playback mix)
- [x] `mixer::Solo`, `take_audible` (mute wins, source solo silences takes), `source_audible` (design.md → One audibility rule)
- [x] Unit tests: every case in the spec's scenarios, including muted+soloed take, a take soloed with the backing on, backing soloed, guide soloed with takes soloed
- [x] One solo at a time across every row: S on a row turns the others' solo off (`Session::solo_only`; decision D8); test

### 2. Model (specs/source-tracks → Source settings persistence)
- [x] `SourceTrack`, `SourceMix`, `Manifest.backing_mix`, `Guide.soloed / pitch_tools / show_contour` with serde defaults (design.md → Settings in the manifest)
- [x] `TakeSource` (untagged: number = take) in `HarmonyOf` and `TunedFrom`; labels for source-made takes
- [x] Tests: a manifest written before this change (with `add-scale-tuning`'s tuned and harmony takes) opens with the backing at 0 dB unmuted and the guide's audible/level unchanged; round-trip of the new fields

### 3. Playback, summary and export (specs/audio-engine, specs/audio-export)
- [x] `Session::solo()`, `playback` and `plays_summary` with source mute/solo/volume at every speed; `Listen::{Take, Source}` audition (design.md → One audibility rule)
- [x] `ExportInput` carries the backing's settings; mixdown uses the rule and the backing volume
- [x] Tests: playback track lists for the spec scenarios (including at 60 %); mixdown with the backing at −6 dB and muted

### 4. Source rows (specs/source-tracks → Source rows; ui-ux.md)
- [x] Factor the take row out of `takes_panel` into a row function driven by row kind; take rows unchanged (design.md → Row UI table)
- [x] Backing and Guide voice rows above the takes: ▶ (source alone), M, S, volume, 🗑; G toggles the guide row's M; tooltips name the key
- [x] Guide panel: remove the audible checkbox and level slider, add the pointer line (ui-ux.md → Guide panel)

### 5. Pitch tools on a source (specs/source-tracks → Pitch tools on a source)
- [x] Pitch tools switch per row; the backing's confirm warning
- [x] `Job::AnalyseBacking` + `cache/backing.f0` keyed by hash, loaded on open when pitch tools are on; spinner while analysing
- [x] 👁: guide's raw contour gated by `show_contour`; backing contour drawn grey with its label (design.md → Showing a source's contour)
- [x] Harmony and snap dialogs and jobs from a `TakeSource`: mono downmix, `start_frame = 0`, source's contour (design.md → Harmony and tuned takes from a source)
- [x] Tests: a harmony and a tuned take made from a stereo source are mono, as long as the source, and labelled from it

### 6. Removing a source (specs/source-tracks → Removing a source)
- [x] `Project::remove_source`: file, stretch caches, contour cache, manifest entry, settings reset
- [x] Session side effects: vocals → reference, phrases, take scores (+ `scores.json`) cleared; back to 100 % if slowed; delete confirm modal (ui-ux.md → Delete confirm)
- [x] Tests: remove the stem then re-import it in one session (phrases and scores come back); a take tuned from the guide keeps playing and its label after the stem is removed

### 7. Documentation
- [x] README: source rows, the mute/solo rule, pitch tools on sources, removing a source; Keyboard table (G)

## Validation

- [x] `cargo build --release` and `cargo test` pass; `cargo clippy` with no new warnings
- [x] Windows cross-build (`scripts/build-windows.sh`) still builds
- [ ] Manual: with a take soloed, mute it and hear the backing alone; ▶ on each source row; backing at −8 dB at 100 % and 60 %; reopen the project and find every setting kept
- [ ] Manual: open a project saved before this change: it sounds the same, G behaves as before
- [ ] Manual: guide pitch tools → harmony and snap from the guide voice, both aligned in the DAW export; backing pitch tools show the warning and an analysis
- [ ] Manual: remove and re-import the backing and the vocal stem; the app stays usable in between
- [ ] A11y (ui-ux.md → Accesibilidad): Tab order sources → takes; labels name the source; confirms take Enter/Esc; M/S/Pitch tools state exposed without colour (check with Orca if the accessibility bus is enabled)

## Post-archive

- [ ] post-archive: `/documenter distill <dated-change-id>` (auto-ejecutado por `/opsx:archive`; correr a mano solo si el auto-trigger falló)
      Re-run con el id completo con fecha, ej. `2026-12-02-add-source-take-rows`. Sincroniza el use-case (knowledge/modules/<m>/use-cases/) con los deltas del change (spec narrativa, decisiones, lore). Humano revisa y acepta edits propuestos.
