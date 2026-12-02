# UI/UX: add-source-take-rows

**Estado:** Aplica

**Justificación si "No aplica":** —

## Componentes y flujos

Builds on the takes panel and the Guide panel (graph://community:8) and the pitch plot (graph://node:ui_plot_show). Which controls each row shows is in design.md → Row UI.

| Componente | Cambio | Estados |
|---|---|---|
| Source rows (top of the Takes panel) | Up to two rows, "Backing" and "Guide voice", above the takes and separated from them by a thin rule. Each shows its imported file name, dimmed. They have the same frame and controls as a take row, with a neutral grey swatch instead of a take colour. Controls: ▶, M, S, volume, 🗑, and a **Pitch tools** switch. With Pitch tools on: 👁, ♫ (Make a harmony), **Snap to scale…**. They can't be selected as the "target" and are not selected by clicking their name. | not imported (row absent), imported, muted, soloed, playing alone (▶), pitch tools on, analysing (backing: spinner while its pitch is analysed), source missing on open (row shows "file missing", ▶ disabled) |
| Pitch tools switch | A small toggle labelled "Pitch tools". Turning it on for the backing first shows a confirm: "The backing is a mix. Its pitch line follows the most prominent voice, if any, so harmonies and tuning made from it may sound wrong." **Turn on** / **Cancel**. On the guide it turns on directly (the stem is already analysed). | off, on, analysing (backing) |
| Delete confirm (source) | Same modal as deleting a take. Heading "Remove the backing track?" / "Remove the guide voice?". Text: backing: "Its audio is removed from the project. Takes stay. Import a backing track again at any time."; guide: "Its audio, pitch line, phrases and phrase scores are removed from the project. Takes, including those made from it, stay." **Remove** / **Cancel**, Esc cancels. | — |
| Guide panel | Loses the "Audible guide (G)" checkbox and level slider: those live on the Guide voice row now. A one-line pointer stays where they were: "Guide voice volume and mute are in the Takes list (G mutes it)." Imports, lyrics, target and offset unchanged. | — |
| "Play plays…" line | Uses the new rule, e.g. "backing + take 3" with take 3 soloed, "backing" with take 3 soloed and muted, "guide voice" with the guide soloed. | — |
| Plot | The guide's dimmed raw contour follows its 👁. The backing's contour, when shown, is a thin grey line labelled "backing". | — |
| Labels of takes made from a source | "♫ 3rd above guide voice · G major", "♮ tuned guide voice · A minor" in the take row's subtitle line, as for takes. | — |

**Main flows:**

```
 backing alone, with a take soloed
   take 3: S ─► hears backing + take 3 ─► take 3: M ─► hears backing only
   (or: Backing: ▶ ─► hears backing only, nothing else)

 quieter backing
   Backing: volume ─► −8 dB ─► playback, slowed practice and the exported mixdown follow

 harmony from the guide voice
   Guide voice: Pitch tools (on) ─► ♫ ─► harmony dialog (scale detected from the stem) ─► new take "3rd above guide voice"

 remove the guide voice
   Guide voice: 🗑 ─► confirm ─► guide, note bars, phrases and scores disappear ─► Import vocal stem… brings it back
```

**Keyboard:** no new shortcuts. G mutes or unmutes the Guide voice row (the same key, now shown on the row's M tooltip). Space, L, Delete etc. unchanged. Delete with a source row focused does nothing (only the selected *take* is deleted by the key).

## Wireframes / mockups

Sin mockup visual. ASCII of the Takes panel:

```
 Takes
 ┌─────────────────────────────────────────────────────────────────────┐
 │ ▪ Backing      mix-final.wav                                         │
 │   ▶  M  S  ───────●── 0 dB                    ☐ Pitch tools    🗑    │
 ├─────────────────────────────────────────────────────────────────────┤
 │ ▪ Guide voice  vocals.wav                                            │
 │   ▶  M  S  ────●───── −6 dB  👁  ♫  [Snap to scale…]  ☑ Pitch tools 🗑 │
 ╞═════════════════════════════════════════════════════════════════════╡
 │ ● take 3                    0:12.4 · 1:02.1                          │
 │   ▶  M  S  👁  ───────●── 0 dB  ♫  🗑                                │
 │   [Snap to scale…]                                                   │
 │ ● tuned guide voice · A minor                                        │
 │   ▶  M  S  👁  ───────●── 0 dB  ♫  🗑      [Tune]                    │
 └─────────────────────────────────────────────────────────────────────┘
```

## Accesibilidad

Every control is a stock egui widget (button, selectable label, slider, checkbox, modal) through the existing `labeled_button` / `labeled_toggle` helpers. Focus, keyboard operation and AccessKit labels are inherited as on take rows.

| Aspecto | Decisión |
|---|---|
| Roles ARIA | Not web. AccessKit roles come from the stock widgets. Labels name the source: "Mute backing", "Solo guide voice", "Backing volume", "Pitch tools for the backing" (checkbox role, selected state exposed). |
| Navegación por teclado | Tab reaches the source rows before the takes, in visual order. The Pitch tools confirm and the delete confirm take Enter (confirm) and Esc (cancel), as the existing dialogs. Sliders take arrow keys. |
| Foco visible | egui's default focus ring on all row controls. |
| Contraste | Row text uses the existing normal and `TEXT_DIM` colours. M/S/👁 state is shown by the selectable label's filled background, not by colour alone, as on take rows. The source swatch is grey, so it doesn't compete with take colours. |
| Lectores de pantalla | The "Play plays…" line already describes what is heard in words. With the new rule it names sources too, so the mute/solo state can be checked without looking at the buttons. |
