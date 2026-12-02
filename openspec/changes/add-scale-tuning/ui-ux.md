# UI/UX: add-scale-tuning

**Estado:** Aplica

**Justificación si "No aplica":** —

## Componentes y flujos

Builds on the take list, harmony dialog, pitch plot and hint line from the earlier changes and the harmony work. Nodes are referenced from the graph at `9b44459`, which predates the harmony UI. Those are named by symbol.

| Componente | Cambio | Estados |
|---|---|---|
| Take row (`ui::panels`, graph://community:8) | Recorded and harmony takes get a **"Snap to scale…"** action next to "Make a harmony". Tuned takes get a **"Tune"** toggle instead, and their label reads `tuned take 3 · A harmonic minor`. Snap is disabled with a tooltip while the take isn't analysed yet or while recording | not analysed (disabled, tooltip "Analysing take…"), ready, tuning in progress (progress in the status line, as harmony), tuned take (Tune toggle on/off) |
| Snap dialog (new modal, same style as the harmony dialog) | Heading "Snap take 3 to a scale". An explanatory paragraph (below), then **Scale** picker = tonic combo (C … B) + type combo (Chromatic · Major · Natural minor · Harmonic minor), defaulting to the detected key and marked "(detected)". Buttons **Snap** / **Cancel**. Esc cancels | detected key shown, other key chosen, no sung notes (error instead of the dialog: "Take 3 has no sung notes to tune.") |
| Harmony dialog (existing) | The key combo becomes the same tonic + type pickers. With Chromatic, the interval combo lists semitone steps ("+3 semitones") instead of scale intervals | as today |
| Pitch plot, tune mode (`ui::plot::show`, graph://node:ui_plot_show) | While a tuned take's Tune toggle is on: **scale lines** (thin rules at each scale note, tonic stronger) behind everything, the take's **note blocks** (rounded bars at the target pitch, the take's colour), the **predicted contour** through them, the **original contour** dimmed and dashed. Selected notes get an outline. Hand-edited notes get a small dot at the left end. Other takes, the guide and the live line stay as they are but dimmed | idle, hovering a note (readout), dragging (the block follows, snapped or free, and the target label shows next to the cursor), rendering (the edited region shows a thin progress underline until the audio is swapped), render failed (hint with the error, edit kept, retried on next edit) |
| Note readout (hover tooltip on a note block) | `E4 −23 ¢ → E4` on the first line. `center 100 % · drift 0 %` on the second. `edited by hand` on a third if manual | — |
| Tune bar (new, under the plot while tune mode is on) | Permanent strip: `Tuning take 7 · A harmonic minor [change…]` on the left. On the right: `drag: move (snaps to scale) · Shift: free · click: select · double-click: split · J: join · Ctrl+Z / Ctrl+Shift+Z: undo / redo · Esc: done`. With notes selected, **Center** and **Drift** sliders (0–100 %) appear in the bar for the selection | no selection (gestures only), selection (sliders + "3 notes"), key change pending confirmation |
| Change key (from the tune bar's `[change…]`) | The same scale pickers in a small popup. Text: "Notes you moved by hand keep their pitch; the others snap to the new scale." Apply / Cancel | — |
| Audition | Dropping or clicking a note while stopped plays that note once (with a short lead-in). No UI beyond the playhead moving through it | stopped (auditions), playing (no audition) |
| README | New section "Tuning a take": snap, tune mode, gestures table, center vs drift, what happens to the source take, export | — |

**Main flow:**

```
 take 3 row ─► Snap to scale… ─► dialog (A minor detected) ─► Snap
   └─► progress "Tuning take 3 → take 7…" ─► take 7 appears: "tuned take 3 · A minor"
 take 7 row ─► Tune (on) ─► plot shows notes + scale lines + tune bar
   ├─ drag a note up ─► snaps to next scale note ─► contour moves now ─► ~1 s later audio follows, note auditioned
   ├─ Shift+drag ─► free cents
   ├─ double-click a note ─► split ─► drag each half
   ├─ click + Ctrl+click two notes ─► J ─► joined
   ├─ select notes ─► Center 70 % / Drift 100 % in the bar
   ├─ [change…] ─► G major ─► untouched notes re-snap
   ├─ Ctrl+Z / Ctrl+Shift+Z
   └─ Esc / Tune (off) ─► normal plot
 Export ─► take 7 exported as its current render
```

**Keyboard shortcuts added (tune mode only):** `J` join · `Ctrl+Z` undo · `Ctrl+Shift+Z` redo · `Esc` leave tune mode · `Shift` (while dragging) free pitch. Outside tune mode these keys keep their current meaning. Check `handle_shortcuts` for clashes, and add them to the README keyboard table.

**Snap dialog text (draft):**

> Makes a new take where every sung note is pulled to the nearest note of the scale. Take 3 is kept as it is. Your vibrato and slides stay; only each note's pitch centre moves. Open the new take with **Tune** to move notes, split or join them, or change how strongly each one is corrected.

## Wireframes / mockups

Sin mockup visual. ASCII layout of the changed areas:

```
 Takes
 ┌─────────────────────────────────────────────────────────────────────────────────────┐
 │ ● take 3          ▶ M S ─────●── 0 dB  👁  [Make a harmony…] [Snap to scale…]  🗑   │
 │ ● tuned take 3 · A harmonic minor   ▶ M S ──●──  👁  [Tune ◉]                    🗑   │
 └─────────────────────────────────────────────────────────────────────────────────────┘

 Pitch plot, tune mode
 ┌─────────────────────────────────────────────────────────────────────────────────────┐
 │ C5 ─────────────────────────────────────────────────────────────── (scale lines)    │
 │ B4 ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─    │
 │ A4 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ (tonic)       │
 │          ╭~~~~~~~~~~~╮                    ┌────────────────┐                        │
 │ G#4 ─ ─ ─│ ███████████ │─ ─ ─ ─ ─ ─ ─ ─ ─ ─│▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒▒│ ◄ selected            │
 │          ╰~~~~~~~~~~~╯                    └────────────────┘                        │
 │ F4 ─ ─ ─ ─ ─ ─ ─ ─ ·████████████· ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─ ─    │
 │                    ↑ hand-edited dot      ┌───────────────────┐                     │
 │                                           │ G#4 −18 ¢ → G#4   │  hover readout      │
 │                                           │ center 100 % · drift 0 %                │
 │                                           └───────────────────┘                     │
 ├─────────────────────────────────────────────────────────────────────────────────────┤
 │ Tuning take 7 · A harmonic minor [change…]   1 note   Center ─────●── 100 %         │
 │                                                       Drift  ●────────   0 %        │
 │ drag: move (snaps) · Shift: free · click: select · double-click: split · J: join ·  │
 │ Ctrl+Z / Ctrl+Shift+Z: undo / redo · Esc: done                                      │
 └─────────────────────────────────────────────────────────────────────────────────────┘

 Snap dialog
 ┌──────────────────────────────────────────────────────┐
 │ Snap take 3 to a scale                               │
 │ Makes a new take where every sung note is pulled to  │
 │ the nearest note of the scale. Take 3 is kept …      │
 │                                                      │
 │ Scale  [ A ▾ ] [ Natural minor ▾ ]  (detected)       │
 │                                                      │
 │                              [ Cancel ]  [ Snap ]    │
 └──────────────────────────────────────────────────────┘
```

## Accesibilidad

egui draws its own widgets. Buttons, combos, sliders and the modal reuse egui primitives (focusable, keyboard-operable, AccessKit labels when enabled), as the existing harmony and delete dialogs do. The note blocks are custom-painted on the plot and are not focusable widgets.

| Aspecto | Decisión |
|---|---|
| Roles ARIA | Not web. egui's AccessKit roles come with the stock widgets (dialog, combo, slider, button). Note blocks have no accessible role. Tuning by hand is a pointer task, the same as the plot's existing drag gestures. |
| Navegación por teclado | Dialog: Tab through pickers, Enter = Snap, Esc = Cancel. Tune mode: J, Ctrl+Z, Ctrl+Shift+Z and Esc work from the keyboard. The Center/Drift sliders take arrow keys when focused. Moving notes by keyboard (e.g. ↑/↓ on the selection) is not in scope. Noted as a candidate follow-up. |
| Foco visible | egui's default focus ring on dialog widgets and sliders. The note selection is shown by an outline that doesn't rely on colour (a 2 px stroke), and the hand-edited mark is a dot, not a hue change. |
| Contraste | Note blocks use the take's colour at full opacity over the dimmed rest of the plot. Scale lines are thin and low-contrast, so they don't compete with notes, and the tonic line is heavier, not just a different colour. Tune bar text uses `TEXT_DIM` for the gesture list and normal text for the take/scale. Both are existing theme colours already used on the same background. |
