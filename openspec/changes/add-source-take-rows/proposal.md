# Proposal: Backing and guide as special takes — the same controls, mute wins over solo

**Change ID:** add-source-take-rows
**Date:** 2026-12-02
**Author:** Eduardo Gonik
**Estado:** Aprobado — 2026-12-02

## Why

The singer can't hear the backing track on its own once a take is soloed. While any take is soloed, mute is ignored, so muting the soloed take does nothing (`take_audible`, `src/audio/mixer.rs`). The backing itself has no controls: it always plays at full level, in playback and in the exported mixdown, and can only be replaced. The guide voice has its own separate controls (an audible toggle and a level in the Guide panel) that work differently from a take's.

The intent interview (context.md → Entrevista de intención) settled the shape. The backing and the vocal stem become **special takes**: each gets a row in the takes list with a take's controls (▶ listen, M, S, volume, Delete). An opt-in per row adds the pitch tools a take has (show contour, Make a harmony, Snap to scale). Mute wins over solo everywhere. The two source rows stay outside the takes' solo, so soloing a take still plays it over the track, as today.

## Scope

**Comunidades afectadas:** see context.md → Nodos afectados (snapshot pending: the Graphify MCP did not connect and `graphify` is not installed). The areas touched: the mixer's audibility rule and the session's playback build (graph://community:3 / `ui::session`), the project manifest (graph://community:7), export (graph://community:3), the takes panel and Guide panel (graph://community:8), the plot's take contours (graph://community:5), and the harmony and tuning jobs (`project::worker`, `pitch::tune`, not in the graph yet).

**Archivos principales:** see context.md → Archivos relevantes (pending). Core, from the code read while reporting the bug: `src/audio/mixer.rs` (`take_audible`), `src/ui/session.rs` (`playback`, `plays_summary`, `export_input`), `src/project/mod.rs` (`Manifest`, `Guide`), `src/project/export.rs` (mixdown), `src/ui/panels.rs` (takes panel, Guide panel), `src/ui/app.rs` and `src/ui/app/tune.rs` (listen, harmony, snap, delete), `src/project/worker.rs` (`Job::Harmonise`, `Job::Tune`), `src/ui/plot.rs`, `README.md`.

| Capability | Delta | What changes |
|---|---|---|
| `source-tracks` | ADDED | The backing and the vocal stem each have a row at the top of the takes list with ▶ listen (that source alone), M, S, volume and Delete (with confirmation; Import adds it again). Their mute, solo, volume and opt-in are saved with the project. Older projects open with the backing at 0 dB, unmuted, and the guide's audible/level carried over to its M and volume. A per-row "Pitch tools" opt-in (off by default) adds 👁 show contour, Make a harmony and Snap to scale. Those make a new take from the source, as from a take. On the backing they warn that it is a mix. G toggles the guide row's M. |
| `audio-engine` | MODIFIED | *Playback mix*: every track has mute, solo and volume. A muted track is never heard. Soloing takes restricts the takes only, and the backing and guide keep playing unless muted. Soloing a source silences every take. Applies at practice speeds too. |
| `audio-export` | MODIFIED | *Mixdown*: the backing at its volume and only if audible under the same rule. The guide stays out of the mixdown, as today. |
| `reference-contour` | MODIFIED | *Audible guide*: the guide's on/off and level are its row's M and volume (G still toggles it). Deleting the vocal stem removes the reference: no guide, phrases or scores until one is imported again. |

## Impact

- **One audibility rule for every row.** `take_audible` gains the source rows and the mute-over-solo order. Playback, "Play plays…", the mixdown and recording all go through it, so they stay consistent. Listening with ▶ keeps bypassing mute and solo.
- **Manifest.** The backing gains mute/solo/volume/opt-in, and `Guide` gains solo/opt-in, with its `audible`/`level_db` read as M and volume. Defaults keep older projects sounding as before.
- **Harmony and tuned takes from a source.** `HarmonyOf.source` and `TunedFrom.source` are take ids today. They need to say "the vocal stem" or "the backing", including in labels ("tuned guide · A minor") and when that source is later deleted or replaced. The reference contour is already the guide's pYIN contour, so the guide's pitch tools need no new analysis. The backing's need one pYIN pass over the mix, cached like the reference.
- **Deleting a source.** Removing the backing is the playback mix minus one track. Removing the vocal stem also removes the reference contour, phrases, phrase scores and note targets, which several parts of the UI assume exist when a stem was imported (the plot's notes, scoring, Snap to voice, Fit).
- **Practice speeds.** Muted and soloed sources must behave the same in the stretched copies. A muted source can skip its stretched render.
- **UI.** The Guide panel loses its audible checkbox and level slider (they move to the guide row) but keeps import, target and offset. The takes list gains two rows that look like takes but can't be recorded over or targeted the same way.
- **Real-time.** No change to the callback: volumes and mute are applied when the `Playback` snapshot is built, as for takes.

## Non-goals

- Transposing, time-shifting or editing a source's audio in place, and pan, EQ or effects on any row.
- Turning a source into an ordinary take: the backing stays the accompaniment and the vocal stem stays the reference the singer is scored against.
- Separating a vocal line out of the backing mix (the backing's pitch tools follow whatever voice dominates, with a warning).
- Exporting the backing or the guide as separate files: export stays as it is apart from the mixdown rule.
- Undo for mute/solo/volume or for deleting a source.

## Criterios de aceptación

- With a take soloed, muting the backing leaves that take alone, and muting the soloed take leaves the backing alone. More generally, every mute/solo combination over takes and sources plays what the rule says: in playback, in the "Play plays…" line, while recording, and in the mixdown.
- A muted row is never heard, soloed or not.
- Soloing a take keeps the backing and an audible guide playing. Soloing the backing or the guide silences every take.
- ▶ on the backing row plays the backing alone. ▶ on the guide row plays the vocal stem alone.
- Lowering the backing's volume lowers it in playback, at practice speeds, and in the exported mixdown.
- G toggles the guide row's M. The guide's former audible state and level carry over when an older project opens, and the backing opens at 0 dB, unmuted.
- Mute, solo, volume and the Pitch tools opt-in of both rows survive closing and reopening the project.
- With Pitch tools on for the guide, its contour can be shown or hidden, and Make a harmony and Snap to scale create a new take from the vocal stem, aligned to song t=0, labelled as made from the guide. On the backing the same tools work after a warning that it is a mix.
- Delete on a source row (confirmed) removes it from the project. Deleting the vocal stem leaves no guide, phrases or scores, and the app keeps working until one is imported again. Takes made from a deleted source keep playing.

## Conflictos con decisiones existentes

There is no `knowledge/` yet, so there is no `decisions.md` to check. Conflicts with the open (unarchived) changes, all intended:

- **`add-pitch-follow-recorder` → audio-engine *Playback mix*:** "the takes that are audible under the mute/solo rules" with solo winning over mute (asserted in a test). This change makes mute win and adds the sources to the rule. Its scenario "Solo restricts takes" (backing still heard) survives.
- **`add-pitch-follow-recorder` → reference-contour *Audible guide*** and the Guide panel's audible/level controls: replaced by the guide row's M and volume.
- **`add-pitch-follow-recorder` → audio-export *Mixdown*:** "the backing plus the audible takes" becomes "the backing if audible, at its volume, plus the audible takes".
- **`add-scale-tuning` → scale-tuning:** a tuned take's source and a harmony's source are takes. This change allows a source track as well, and adds its own requirement for that rather than modifying the tuning spec.

**Sequencing:** the MODIFIED deltas need the main specs `audio-engine`, `audio-export` and `reference-contour`, which exist only once `add-pitch-follow-recorder` (and `add-practice-aids`, which also modifies `audio-engine`) are archived. Like `add-windows-asio`, this change archives after them. Implementation does not have to wait.
