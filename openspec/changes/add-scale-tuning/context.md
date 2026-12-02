# Context: add-scale-tuning

## Entrevista de intención

### Q&A

| Pregunta | Respuesta |
|---|---|
| ¿Para qué es el resultado afinado: producción (exportar al DAW) o práctica? | Producción: se exporta al DAW. |
| ¿El snap crea una toma nueva o edita en el lugar? | El primer snap crea una toma nueva; todas las ediciones posteriores caen sobre esa misma toma. |
| ¿Hasta dónde llega la edición manual? (a) mover notas con snap a escala, (b) + amount center/drift por nota, (c) + split/join, (d) + timing/duración | a, b y c. Timing/duración (d) queda fuera. |
| ¿De dónde sale la escala? | La detectada sobre la toma, o una que el usuario elija. |
| ¿Qué se puede afinar: tomas o también el stem de referencia? | Solo tomas. |
| La toma afinada necesita el audio original para re-renderizar: ¿bloquear el borrado de la fuente, copiar el original o "congelar"? | Copiar el original dentro de la toma afinada (autocontenida). |
| ¿Cómo se escucha una edición (velocidad de preview)? | "Lo que hace Melodyne." Melodyne resintetiza en tiempo real y audiciona la nota al clickearla; se acepta la aproximación propuesta: re-render solo de la región editada (nota anterior … siguiente) desde el original, empalmada con crossfades, contorno predicho redibujado al instante, y audición de la nota al clickear/soltar. Un motor de resíntesis en tiempo real queda fuera. |
| Al cambiar la tonalidad de una toma ya editada, ¿qué se re-snapea? | Solo las notas no tocadas a mano (flag `manual` por nota). |
| ¿Hace falta undo? | Sí, undo/redo de las ediciones. |
| Gestos en el plot (modo tune: drag sobre nota = mover con snap, Shift = libre, drag en vacío = pan, doble-click = split, seleccionar 2 + J = join, sliders center%/drift% de la nota seleccionada) | De acuerdo; además quiere documentación/hints claros: barra de hints permanente en modo tune, lecturas al hover, explicación en el diálogo de snap y una sección en el README. |
| ¿Solo mayor/menor natural, o también cromática y otras escalas? | Cromática y menor armónica además de mayor/menor natural; también disponibles en el diálogo de armonía. |
| Confirmación de intención, alcance, non-goals, criterios de aceptación, dependencia de la armonía y nombre `add-scale-tuning` (ronda agrupada) | "Sí" a todo. No resolvió la disyuntiva de la dependencia de armonía ni si se quieren modos: quedan en incertidumbres. |
| (/opsx:propose, gate) El trabajo de armonía sin commitear (`MusicalKey`, `detect_key`, `HarmonyOf`, diálogo y job): ¿commitearlo antes o absorberlo en este change? | Commitearlo antes, por separado; este change solo lo extiende con las escalas nuevas. |

### Intent brief

**Intención:** Let the singer-producer bring a recorded take into tune inside tuned-record, by snapping it to a scale (like Melodyne) and fixing notes by hand, then export it to the DAW. Today that tuning has to happen in another tool after export.

**Alcance:** "Snap to scale" on a take creates a new tuned take with its own copy of the original audio. The key is detected or chosen; the scales are chromatic, major, natural minor and harmonic minor, and the harmony dialog gets the same scales. The tuned take stores a note list (start, end, sung pitch, target pitch, center%, drift%, a manual flag) and is always rendered from its original. Hand edits on that take: move a note (snapped to the scale, Shift for free cents), per-note center% and drift%, split and join notes. Changing the key re-snaps only untouched notes. Undo/redo of edits. After each edit, only the region around it is re-rendered, and a clicked or dropped note is auditioned. Pitch ramps between notes instead of jumping. A tune-mode hint bar, hover readouts, explanations in the snap dialog, and a README section.

**Comportamiento observable:** The take menu offers "Snap to scale…", which shows the detected key and a scale picker and produces a new take labelled as tuned from the source. In tune mode the plot shows that take's notes and the scale lines. Dragging a note moves its pitch and the curve redraws immediately; the new audio follows on the next playback within about a second, and the dropped note is auditioned. Double-click splits a note, J joins two selected notes, and Ctrl+Z / Ctrl+Shift+Z undo and redo. A permanent bar lists these gestures, and hovering a note shows its sung pitch, target pitch and amounts. Export writes the tuned take as one more aligned WAV.

**Non-goals:** Changing timing or length of notes. A real-time resynthesis engine (the region render stands in for it). Tuning the reference stem. Editing vibrato depth, formants or amplitude per note. Undo outside tune mode, such as take deletion.

**Criterios de aceptación:** With 100% center, a snapped take's notes, measured again with pYIN, sit within ±10¢ of their scale note, with the same length as the source and onsets within 10 ms. A moved note can be heard within about 1 s of mouse-up, and nothing outside its neighbouring notes changes. Deleting the source take leaves the tuned take fully editable. Changing the key doesn't move hand-edited notes. Undo/redo covers move, amounts, split, join and key change. The exported WAV of a tuned take is its current render, aligned to song t=0.

**Incertidumbres abiertas:** The harmony work this builds on (`MusicalKey`, `detect_key`, `shift_curve`, `HarmonyOf`) is uncommitted and has no OpenSpec change; resolved at the proposal gate: it is committed separately first, and this change only extends it with the new scales. Whether modes beyond the four scales are wanted (read as no). How long a region render actually takes, and whether spliced joins can be heard (needs a spike). How well `feedback::notes()` segments the singer's own takes, as opposed to reference targets. The 3 Hz cutoff for drift vs vibrato is a guess. How the plot switches between pan and tune gestures in detail.

## Nodos afectados

_Pendiente — correr /opsx:explore add-scale-tuning para consolidar el snapshot técnico._

## Archivos relevantes

_Pendiente — correr /opsx:explore add-scale-tuning para consolidar el snapshot técnico._

## Contexto knowledge

_Pendiente — correr /opsx:explore add-scale-tuning para consolidar el snapshot técnico._

## Riesgos identificados

_Pendiente — correr /opsx:explore add-scale-tuning para consolidar el snapshot técnico._
