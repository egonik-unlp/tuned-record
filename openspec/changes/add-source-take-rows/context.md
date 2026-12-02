# Context: add-source-take-rows

## Entrevista de intención

Conducida por `/opsx:propose` (camino directo), a partir de un bug encontrado al probar `add-scale-tuning` en la app.

### Q&A

| Pregunta | Respuesta |
|---|---|
| (Síntoma) Con una toma en solo, ¿cómo se escucha solo el backing? | No hay forma: con un solo activo el mute se ignora (`take_audible`), y el backing no tiene controles propios. |
| ¿Se puede manipular el backing? | Hoy no: siempre suena a ganancia 1, solo se reemplaza con Import. El usuario pide tratarlo como una toma especial, "con los mismos controles". |
| Con el backing como toma especial, ¿qué hace Solo? | El backing queda aparte del solo de las tomas: con una toma en solo el backing sigue sonando; solo su propio M lo silencia; su S silencia todas las tomas. |
| Mute y solo a la vez, ¿quién gana? | Gana el mute (regla de DAW); arregla el bug reportado. |
| Los controles de toma que no aplican al backing (ver contorno, armonía, snap to scale, borrar), ¿qué pasa con ellos? | Los quiere como opt-in: se puede optar por tener snap to scale, armonía, etc. |
| ¿El stem vocal (guía) también pasa a ser una fila de toma especial? | Sí, los dos. |
| ¿Qué activa el opt-in? | Un switch "Pitch tools" por fila, apagado por defecto: muestra su contorno (👁) y habilita Make a harmony y Snap to scale, que crean una toma nueva desde esa pista como desde una toma. En el backing avisa que es una mezcla y el resultado depende de que domine una voz. |
| ¿Las filas de backing y guía tienen Delete? | Sí, siempre (con confirmación): quita la pista del proyecto; Import la vuelve a agregar. |
| ¿La guía sigue la misma regla de solo que el backing? | Sí, igual que el backing; G sigue alternando el M de la guía. |

### Intent brief

**Intención:** Let the singer control the backing track and the guide voice the way they control a take, so they can hear any combination (for example the backing alone while a take is soloed) and set each source's level. Today the backing always plays at full level with no controls, and muting a soloed take does nothing.

**Alcance:** The backing and the vocal stem each get a special row in the takes list with a take's controls: ▶ listen, M, S, volume and Delete. A per-row "Pitch tools" opt-in (off by default) adds 👁 show contour, Make a harmony and Snap to scale from that source. These create new takes, as from a take. The two rows replace the guide's current audible toggle and level (G toggles the guide's M). Mute/solo rule for every row: mute wins over solo. The two source rows sit outside the takes' solo: soloing a take keeps them playing, and S on a source row silences all takes. Levels, mute, solo and the opt-ins are saved with the project and apply to playback, practice speeds and the exported mixdown.

**Comportamiento observable:** With take 3 soloed, muting the backing leaves take 3 alone, and pressing M on take 3 leaves the backing alone. ▶ on the backing row plays the backing by itself. Lowering the backing's volume lowers it in playback and in the mixdown. With Pitch tools on for the guide row, its contour can be hidden or shown, and "Snap to scale…" / "Make a harmony" make a new take from the vocal stem. On the backing row the same tools come with a warning that it is a mix. Delete on the backing row (after confirming) removes it from the project.

**Non-goals:** Transposing, time-shifting or editing the source audio in place. Pan, EQ or effects. Turning sources into ordinary takes (they keep their roles: the backing is the accompaniment, the vocal stem is the reference the singer is scored against). Separating a vocal line out of the backing mix.

**Criterios de aceptación:** Every combination of mute/solo across takes and the two sources plays what the rule says, in playback, in "Play plays…", and in the mixdown. A muted track is never heard. The backing alone can be heard with any take soloed. Source volumes and states survive reopening the project. Projects saved before this change open with the backing at 0 dB and the guide's audible/level carried over. A harmony or tuned take made from the vocal stem lines up with the song from t=0.

**Incertidumbres abiertas:** How a tuned or harmony take records a source that is not a take (`TunedFrom.source` and `HarmonyOf.source` are take ids today). Whether deleting the vocal stem has to clear the reference, phrases, scores and note targets, and what the plot shows then. What practice speeds do with a source muted or soloed (the stretched copies are per source). Whether the guide's Pitch tools need a new analysis, since the reference contour already exists.

## Nodos afectados

_Pendiente — correr /opsx:explore add-source-take-rows para consolidar el snapshot técnico._

## Archivos relevantes

_Pendiente — correr /opsx:explore add-source-take-rows para consolidar el snapshot técnico._

## Contexto knowledge

_Pendiente — correr /opsx:explore add-source-take-rows para consolidar el snapshot técnico._

## Riesgos identificados

_Pendiente — correr /opsx:explore add-source-take-rows para consolidar el snapshot técnico._
