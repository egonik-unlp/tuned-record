# Proposal: Scale tuning — snap a take to a scale, then fix notes by hand

**Change ID:** add-scale-tuning
**Date:** 2026-11-26
**Author:** Eduardo Gonik
**Estado:** Aprobado — 2026-11-26

## Why

tuned-record is where the takes are recorded and exported to the DAW, but a take that is a little flat or sharp in places can only be fixed after export, in another tool (Melodyne or similar). For a production take that means a round trip out of the app for every fix, and a harmony made from an untuned take carries its intonation errors along.

The intent interview (context.md → Entrevista de intención) settled the shape: tuning works like Melodyne's pitch correction, for production, on takes only. A first "Snap to scale" creates a new tuned take. All later work happens on that take: moving notes, per-note correction amounts, splitting and joining notes, with undo. It always renders from its own copy of the original, so it stays editable and exports like any other take.

Most of the machinery already exists in the (uncommitted) harmony work: per-take pYIN contours, note segmentation (`feedback::notes`), key detection and scale snapping (`MusicalKey`, `detect_key`), and a formant-preserving, frame-aligned pitch shifter with a per-frame shift (`stretch::transpose`). Tuning reuses that path with a fractional, per-note shift toward the scale note, so the bulk of the new work is the editable note list, the region re-render, and the editing UI.

## Scope

**Comunidades afectadas:** see context.md → Nodos afectados (snapshot pending; Graphify MCP was unavailable and the graph predates the harmony work). The areas touched: the project model and take files (graph://community:7), the background worker and its jobs (graph://community:3), the offline stretcher (graph://community:34), note segmentation in feedback (graph://community:4), the pitch plot and its drag handling (graph://community:5), the take list, dialogs and hints in the UI (graph://community:8, graph://community:0), and the scale/key code in `pitch::harmony` (not in the graph yet).

**Archivos principales:** see context.md → Archivos relevantes (pending). Core, from the code read during exploration: `src/pitch/harmony.rs` (scales, snapping), `src/audio/stretch.rs` (`transpose`), `src/feedback/mod.rs` (`notes`), `src/project/mod.rs` (`TakeEntry`, take files, `delete_take`), `src/project/worker.rs` (jobs: snap, region render), `src/ui/plot.rs` (tune mode, note blobs, gestures), `src/ui/session.rs`, `src/ui/app.rs`, `src/ui/panels.rs` (take menu, snap dialog, hint bar, harmony dialog scales), `README.md`.

| Capability | Delta | What changes |
|---|---|---|
| `scale-tuning` | ADDED | Scales (chromatic, major, natural minor, harmonic minor, all 12 tonics), shared with the harmony dialog. "Snap to scale…" on a take: key detected or chosen, creates a new tuned take holding a copy of the original audio and an editable note list (start, end, sung pitch, target pitch, center %, drift %, manual flag). Tuned audio is always rendered from that original, with pitch ramping between notes. Tune mode on the plot: move a note (snapped to the scale, Shift = free cents), center % / drift % per note, split (double-click), join (two selected + J), undo/redo. Changing the key re-snaps only untouched notes. Each edit re-renders only the region around it, the contour redraws immediately, and the clicked or dropped note is auditioned. Hint bar, hover readouts, dialog explanation, README section. |

No other capability's requirements change. A tuned take is a take: it is listed, mixed, muted, soloed, deleted and exported through the existing take paths (take-layering, audio-export). Deleting a tuned take removes its extra files too.

## Impact

- **Takes become of two kinds.** A recorded take and a harmony take are immutable audio. A tuned take is audio *derived* from its own original plus an edit list, and its audio changes after every edit. Everything that holds a take's `Arc<Audio>` (mixer `Playback`, export, the plot's contour) must pick up the new render. The mixer already swaps immutable `Playback` snapshots, so audio reaches the callback the same way it does today. No DSP is added to the audio callback (real-time constraint).
- **Take files.** A tuned take adds two files next to `take-NNN.wav` (the copied original and the note list). `delete_take`, orphan recovery and project open must know about them. The take WAV stays the current render, so export and older code paths read it unchanged.
- **Note segmentation becomes stored data for tuned takes.** `feedback::notes` runs once at snap time. From then on the stored note list is the source of truth, and the plot's note drawing (today only for the target) gains a second source.
- **Plot gestures.** Drag means pan and Ctrl+drag transposes the guide. Tune mode adds note dragging, double-click split and selection without breaking those gestures outside notes or outside tune mode.
- **Harmony.** The new scales reach the harmony dialog. Harmony's integer shift (`shift_curve`) stays for harmonies, and tuning needs a fractional, ramped variant.
- **Undo.** The app has no undo anywhere today. This adds one, scoped to tune edits.
- **Dependency on uncommitted code.** This change builds on the harmony work in the working tree (`src/pitch/harmony.rs`, `HarmonyOf`, the harmony dialog and job), which no OpenSpec change describes and the graph does not include. Either it is committed first, or this change absorbs it (see Conflictos).
- **Disk.** Each tuned take stores about twice the audio of a take (original + render).

## Non-goals

- Changing timing or length of notes (no horizontal note drag, no time stretching of notes).
- A real-time resynthesis engine. The region re-render stands in for Melodyne's instant playback.
- Tuning the reference stem or anything other than takes.
- Editing vibrato depth, formants or amplitude per note.
- Undo outside tune mode (take deletion, mixer settings, guide transposition).
- Modes beyond chromatic, major, natural minor and harmonic minor.

## Criterios de aceptación

- Snapping a take with sustained notes at 100 % center creates a new take whose notes, measured again with pYIN, sit within ±10 ¢ of their scale note. It has the same length as the source, and its onsets are within 10 ms of the source's.
- The key in the snap dialog defaults to the one detected from the take, and any of the 48 scales (12 tonics × 4 types) can be chosen instead. The harmony dialog offers the same scales.
- In tune mode a note can be dragged to another scale note (or to any cent with Shift). The curve moves at once, the new pitch is heard on the next playback within about 1 s of mouse-up, and the audio outside the edited note's neighbours is unchanged sample for sample.
- Center % and drift % per note change how far a note is pulled toward its target and how much of its slow drift is flattened, while vibrato is kept.
- A note can be split at a point and two adjacent notes can be joined; each part can then be moved on its own.
- Changing the tuned take's key re-snaps only notes not edited by hand.
- Undo and redo cover every tune edit: move, amounts, split, join, key change.
- Deleting the source take leaves the tuned take fully editable, and reopening the project keeps all edits.
- Export writes the tuned take as its current render, a mono WAV aligned to song t=0 like any other take.
- In tune mode a permanent bar names the gestures. Hovering a note shows its sung pitch, target and amounts, the snap dialog explains what it does, and the README has a section on tuning.

## Conflictos con decisiones existentes

No `knowledge/` tree exists yet, so there is no `knowledge/decisions.md` to check. Against the project constraints and the open changes:

- **Sample alignment (project.md):** tuning must not move audio in time. `stretch::transpose` keeps frame alignment, and the region splice must keep it too (acceptance: onsets within 10 ms, outside region unchanged).
- **Real-time safety (project.md):** satisfied by rendering in the worker and swapping immutable buffers. This is also why Melodyne-style in-callback resynthesis is a non-goal.
- **take-layering, "Whole-take recording … MUST NOT modify any existing take":** not violated. Snapping creates a new take, and edits only change the tuned take's own render, never a recorded take.
- **Uncommitted harmony work (open):** the change depends on code no spec covers. To decide at this gate: commit the harmony work first (this change then only touches it to add scales), or fold harmony into this change's scope and specs.
- **Open changes:** `add-pitch-follow-recorder`, `add-practice-aids` and `add-windows-asio` are unarchived, so `openspec/specs/` is empty. This change adds a new capability and modifies none, so it doesn't conflict with their deltas.
