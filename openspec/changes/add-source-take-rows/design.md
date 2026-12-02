# Design: add-source-take-rows

> Graph references follow `graphify-out/graph.json` at `9b44459` (the Graphify MCP did not connect and `graphify` is not installed, so the graph predates the harmony and tuning work). Code that is newer than the graph (`pitch::tune`, `ui::app::tune`, `HarmonyOf`, `TunedFrom`) is named by path.

## Approach

The two sources stay what they are in the model, the manifest's `backing` and `vocals` with their audio in `Session`. They gain mix settings and are drawn as rows in the takes list. They do not become `TakeEntry`s: a take has an id, a start frame, a contour that is scored, and files under `takes/`, and none of that fits a source (decision D1). What they share with takes is one audibility rule and the row UI.

### One audibility rule (graph://node:audio_mixer_playback, `audio::mixer::take_audible`)

```rust
pub struct Solo { pub takes: bool, pub sources: bool }        // is anything soloed, per group

pub fn take_audible(muted: bool, soloed: bool, solo: Solo) -> bool {
    !muted && !solo.sources && (!solo.takes || soloed)
}
pub fn source_audible(muted: bool, soloed: bool, solo: Solo) -> bool {
    !muted && (!solo.sources || soloed)
}
```

- **Mute wins** (decision D2): `!muted` comes first in both. The old test `take_audible(true, true, true) == true` flips.
- **One solo at a time** (decision D8, asked for after the first build): S on any row (a take, the backing or the guide) turns off every other row's solo (`Session::solo_only`). The rule above still allows several soloed rows, which a project saved earlier may hold; the next S pressed clears them.
- **Sources apart from the takes' solo** (decision D3): a take's solo never silences a source. A source's solo silences every take and the other source.
- Callers: `Session::playback` (playback, recording, practice speeds), `Session::plays_summary`, `ExportInput::mixdown_playback` (graph://community:3). `Session` gets one `solo()` helper, and export receives the source settings in `ExportInput`.
- Listening with ▶ keeps bypassing the rule. `Audition { take: u32 }` becomes `Audition { what: Listen }` with `Listen::Take(u32)` (backing + that take, as today) or `Listen::Source(SourceTrack)` (that source alone). `Session::playback(audition, speed)` takes the `Listen`.

### Settings in the manifest (graph://node:project_mod_takeentry's neighbour `Manifest`, graph://community:7)

```rust
#[derive(Serialize, Deserialize, Default)]
pub struct SourceMix { pub muted: bool, pub soloed: bool, pub volume_db: f32, pub pitch_tools: bool, pub show_contour: bool }

Manifest {
    #[serde(default)] backing_mix: SourceMix,      // default: unmuted, 0 dB, no pitch tools
    guide: Guide {                                 // existing
        audible: bool, level_db: f32,              // kept: the guide row's M (inverted) and volume
        #[serde(default)] soloed: bool,
        #[serde(default)] pitch_tools: bool,
        #[serde(default = "yes")] show_contour: bool,
        offset_cents, target_take,                 // unchanged
    },
}
```

- **The guide keeps its `audible`/`level_db` fields** (decision D4). The guide row's M is `!audible` and its volume is `level_db`. Older projects then open exactly as they sounded, with no migration code, and `G` (`App::toggle_guide`) keeps flipping the same field. The backing's settings are new, and their defaults reproduce today's always-on, 0 dB backing.
- `SourceTrack { Backing, Guide }` (serde `"backing"` / `"guide"`) names a source wherever one is referenced.

### Harmony and tuned takes from a source

- `HarmonyOf.source` and `TunedFrom.source` become `TakeSource`:

```rust
#[serde(untagged)]
pub enum TakeSource { Take(u32), Track(SourceTrack) }   // old manifests: `source = 3` → Take(3)
```

  Labels: "3rd above guide voice · G major", "tuned guide voice · A minor", "tuned backing · …".
- `Job::Harmonise` and `Job::Tune` already take `audio`, `contour` and `start_frame`. From a source they get the source's audio **downmixed to mono** (takes are mono, and per-take export writes mono; decision D5), its contour, and `start_frame = 0`. Nothing else in the jobs changes. The tuned take's `.orig.wav` is the mono copy, so it doesn't depend on the source either.
- **Contours.** The guide's is the reference contour (`Session::reference`), already analysed and cached. The backing's is new: when its pitch tools are first turned on, a `Job::AnalyseBacking` (the same code as `AnalyseReference`, on the mono downmix) runs and caches `cache/backing.f0`, keyed by the backing's hash like the reference. It is loaded on open when `pitch_tools` is on and the hash matches. `Session.backing_contour: Option<Contour>`.
- The snap and harmony dialogs carry a `TakeSource` instead of a take id (`SnapDialog.source`, `HarmonyDialog.source`). `App::open_snap` / `open_harmony` look up the audio and contour by source.

### Showing a source's contour (graph://node:ui_plot_show)

- **Guide:** 👁 hides or shows the dimmed raw reference contour drawn under the note bars. The note bars and their corridor are the target and stay. This is the existing dimmed `draw_contour` call, gated by `guide.show_contour`.
- **Backing:** its contour is drawn like a take's, in a fixed neutral colour (`theme::REFERENCE_GHOST`), when `backing_mix.show_contour` is on. It is not scored and not a target.

### Removing a source

- `Project::remove_source(SourceTrack)` deletes `sources/<kind>.wav`, its stretch caches (`cache/stretch-<kind>-*`), its contour cache (`cache/reference.f0` or `cache/backing.f0`), and clears the manifest entry. Mix settings go back to their defaults.
- **Vocal stem** (decision D6): `Session` drops `vocals`, `reference`, `phrases` and every take's `scores` (and their `scores.json`, which were scored against it). `refresh_notes` then finds no target unless a take is the target. Everything that reads these already handles `None` and empty, because a project without a stem is a valid state today. The plot shows "Import a vocal stem to see the guide".
- **Backing:** `Session.backing = None`, `backing_contour = None`.
- Either way, if a practice speed is active the app goes back to 100 % (`reset_speed`), as it does on re-import. Takes made from a removed source keep their label (it names the source kind, not a file) and their own audio.

### Practice speeds

Both sources are still rendered for a speed whether muted or not (decision D7). Unmuting is then instant, and the cache already makes the second time free. Mute, solo and volume apply when `Playback` is built, as for takes.

### Row UI (graph://community:8, `ui::panels::takes_panel`)

The takes panel starts with up to two source rows, drawn by the same row function as takes. The row function is factored out of `takes_panel` and takes a `RowKind`, which decides which controls appear:

| | ▶ | M | S | volume | 👁 | ♫ harmony | Snap to scale… | Tune | 🗑 | Pitch tools |
|---|---|---|---|---|---|---|---|---|---|---|
| recorded / harmony take | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | | ✓ | |
| tuned take | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | | ✓ | ✓ | |
| source, pitch tools off | ✓ | ✓ | ✓ | ✓ | | | | | ✓ | switch |
| source, pitch tools on | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | | ✓ | switch |

The Guide panel loses its "Audible guide (G)" checkbox and level slider. It keeps the imports, the lyrics, the target and the offset.

## Archivos a modificar

| Archivo | Cambio |
|---|---|
| `src/audio/mixer.rs` | `Solo`, `take_audible` (mute wins, source solo), `source_audible`; tests |
| `src/project/mod.rs` | `SourceMix`, `SourceTrack`, `TakeSource` (untagged serde), `Guide.soloed/pitch_tools/show_contour`, `Manifest.backing_mix`, labels, `remove_source`; legacy-manifest test |
| `src/project/export.rs` | `ExportInput` carries the source settings; mixdown uses the rule and the backing volume |
| `src/project/worker.rs` | `Job::AnalyseBacking` + event, load `backing.f0` on open; `TakeSource` in `Harmonise` / `Tune` |
| `src/ui/session.rs` | `solo()`, `playback` / `plays_summary` with sources and `Listen`, `backing_contour`, `remove_source` side effects |
| `src/ui/app.rs`, `src/ui/app/tune.rs` | `Listen` audition, snap/harmony from a source, delete-source confirm, backing pitch-tools warning |
| `src/ui/panels.rs` | shared row function, source rows, Guide panel without audible/level |
| `src/ui/plot.rs` | guide contour gated by `show_contour`; backing contour |
| `README.md` | source rows, mute/solo rule, pitch tools on sources |

## Alternativas consideradas

- **D1: Make the sources real `TakeEntry`s** (ids, files under `takes/`). Rejected: a take is something sung over the song, with a start frame, a scored contour and recording semantics. The reference role of the stem and the accompaniment role of the backing would need special cases in every take path (scoring, target choice, recording, per-take export). Shared rule plus shared row UI gives the "same controls" without that.
- **D2: Keep solo winning over mute.** Rejected by the user: it is the reported bug, and mute-wins is the DAW convention.
- **D3: Uniform DAW solo** (a take's solo silences the sources). Rejected by the user: hearing a take over the track would need two solos.
- **D4: Migrate the guide's `audible`/`level_db` into a `SourceMix`.** Rejected: same behaviour, plus migration code and a format bump. Keeping the fields makes old projects open unchanged for free.
- **D5: Keep a source's channels in a take made from it.** Rejected: per-take export is mono, and a stereo backing made into a "take" would break that contract.
- **D6: Keep the reference contour after deleting the stem.** Rejected: the guide would be drawn and scored against audio that is gone, and re-importing would show stale data until re-analysis.
- **D8: Several rows soloed at once** (as in a DAW, as first built). Rejected by the user while checking the build: one solo at a time is simpler to read, and the soloed row is always the only one. Ctrl+S-style additive solo was not asked for.
- **D7: Skip stretching muted sources.** Rejected: unmuting at a practice speed would then wait for a render. Rendering is cached per source and speed, so it costs once.

## Decisiones de implementación

Taken while implementing, for `/documenter distill`:

- **`SourceTrack` is the existing `SourceKind`**, moved from `project::worker` to `project` (re-exported by the worker) and given serde names `"backing"` / `"guide"`. A second enum for the same two sources would have needed conversions everywhere. `SourceKind::name()` gives the row and label name ("backing", "guide voice"); `label()` stays for import messages.
- **`Manifest::source_mix(kind)` / `set_source_mix(kind, mix)`** give both rows one `SourceMix` view. For the guide they read and write `audible` (inverted), `level_db`, `soloed`, `pitch_tools`, `show_contour` (D4 unchanged).
- **`SourceMix::default()` has `show_contour = true`**, so the backing's line shows as soon as its pitch tools are on. The guide's raw contour is hidden only while its pitch tools are on and 👁 is off. With pitch tools off it shows as it always did, so turning them off can't leave it hidden with no control to bring it back.
- **The jobs downmix, not the app.** `Job::Harmonise` / `Job::Tune` turn any stereo `audio` into mono first (`worker::mono`), so the tuned take's `.orig.wav` is the mono copy and the rule is tested where it runs.
- **`Job::AnalyseBacking { audio, source, cache, rate }`** hashes the backing file itself and reads `cache/backing.f0` when the hash and analyser version match, else analyses and caches. On open, the app just queues it when the backing's pitch tools are on, so "loaded on open" goes through the same path. `WorkerEvent::BackingAnalysed` carries the `Arc<Audio>` it was made for, and a result for a backing removed or replaced meanwhile is dropped. `ReferenceReady` is now dropped too unless its hash is the current stem's (removing the stem during its analysis).
- **Export:** `ExportInput` gains `backing_mix: SourceMix` and `guide_soloed: bool` (only with a stem). The guide's solo is needed because it silences the takes and an unsoloed backing in the mixdown, though the guide itself is never in it.
- **▶ on a source** plays from the playhead (from the start once past its end) to its end, at the current speed (sources have practice renders). ▶ on a take still needs 100 %. `Listen::Take` now plays the backing at its row volume (it was always gain 1), still ignoring its mute.
- **Row UI:** `panels::row_controls` draws ▶ M S 👁 volume ♫ 🗑 for both kinds (`RowKind::{Take, Source { pitch_tools }}`). Takes keep their Snap/Tune line above it. Sources have a line with the Pitch tools switch and Snap to scale…. The volume slider's accessible label is now capitalised ("Take 3 volume", "Backing volume").
- **Rows have one identity type:** `session::Row { Take(id), Source(kind) }` (first named `Listen`) is what ▶ plays and what `solo_only` keeps soloed. `RowEvents.soloed` tells the panel that S was turned on, so it calls `App::solo_only` after the row's own change.
- **"File missing" row state (ui-ux.md) is not reachable:** opening a project whose source file is missing fails, as before this change. Making open tolerant of a missing source is out of scope here.

## Riesgos

- **Sequencing of specs.** The MODIFIED deltas (audio-engine, audio-export, reference-contour) need `add-pitch-follow-recorder` and `add-practice-aids` archived first. Implementation doesn't wait.
- **Backing pitch tools are weak by nature.** pYIN on a full mix follows the loudest pitched part, or nothing. The warning says so. The output is a normal take, deletable like any other.
- **Deleting the stem touches every reader of the reference.** `None` and empty are already valid states (a project without a stem), but a test should open, delete and re-import a stem in a session, and the manual check covers the UI.
- **Untagged serde for `TakeSource`.** A number must keep parsing as `Take`. A test loads a manifest written by `add-scale-tuning`.
- **Row-function refactor.** Factoring the take row out of `takes_panel` touches code that just changed (tuning). The table above is the contract: every control a take row has today stays.
