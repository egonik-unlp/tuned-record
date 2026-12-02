# Delta Spec: add-scale-tuning

**Capability:** scale-tuning
**Change:** add-scale-tuning

## Purpose

Bring a recorded take into tune inside the app, for production: snap it to a scale into a new tuned take, then correct its notes by hand, and export the result to the DAW like any other take.

## ADDED Requirements

### Requirement: Scales
The system SHALL offer scales of four types — chromatic, major, natural minor and harmonic minor — on each of the 12 tonics, and SHALL offer the same set wherever a key is chosen, including when making a harmony from a take. Snapping a pitch to a scale SHALL choose the nearest scale note; with the chromatic scale that is the nearest semitone.

#### Scenario: Harmonic minor keeps the leading tone
- **GIVEN** a note sung at G#4, 20 cents flat
- **WHEN** it is snapped to A harmonic minor
- **THEN** its target is G#4
- **AND** snapped to A natural minor its target would be G4 or A4, whichever is nearer

#### Scenario: Chromatic snaps to the nearest semitone
- **GIVEN** a note sung at 40 cents above D4
- **WHEN** it is snapped to the chromatic scale
- **THEN** its target is D4

#### Scenario: Harmony dialog offers the same scales
- **GIVEN** the harmony dialog is open for a take
- **WHEN** the user opens the key choice
- **THEN** chromatic, major, natural minor and harmonic minor are offered for every tonic

### Requirement: Snap a take to a scale
The system SHALL let the user snap a recorded or harmony take to a scale, choosing the key detected from that take (offered as the default) or any other scale. Snapping SHALL create a new tuned take at the same song position and length as the source, labelled as tuned from the source with its scale, and MUST NOT modify the source take. The tuned take SHALL keep its own copy of the source's original audio and an editable list of notes, each with its span, its sung pitch, its target pitch, a center amount, a drift amount and whether it was edited by hand. A tuned take SHALL NOT itself be offered for snapping.

#### Scenario: Snapping with the detected key
- **GIVEN** take 3, detected as A minor
- **WHEN** the user chooses "Snap to scale…" on take 3 and confirms without changing the key
- **THEN** a new take exists, labelled as tuned from take 3 in A minor, at take 3's position and with its length
- **AND** take 3 is unchanged

#### Scenario: Choosing another scale
- **GIVEN** the snap dialog for a take detected as C major
- **WHEN** the user chooses D harmonic minor and confirms
- **THEN** the tuned take's notes are snapped to D harmonic minor

#### Scenario: Nothing sung
- **GIVEN** a take with no sung notes
- **WHEN** the user tries to snap it
- **THEN** no take is created and the user is told the take has no notes to tune

### Requirement: Pitch-center correction
The system SHALL render a tuned take by shifting each note toward its target by its center amount (0–100 %, 100 % by default), keeping the note's own vibrato, wobble and glides around the new pitch, with formants preserved. The render SHALL stay sample-aligned to the song timeline: the same length as the source and every onset in place.

#### Scenario: Full correction lands on the scale
- **GIVEN** a take with sustained notes up to 40 cents off their scale notes
- **WHEN** it is snapped at 100 % center
- **THEN** each note, measured again in the tuned take, sits within ±10 cents of its scale note
- **AND** the tuned take has the source's length and its onsets are within 10 ms of the source's

#### Scenario: Partial correction
- **GIVEN** a note sung 40 cents flat of its target
- **WHEN** its center amount is set to 50 %
- **THEN** the rendered note sits about 20 cents flat of its target

#### Scenario: Vibrato kept
- **GIVEN** a held note with a ±30 cent vibrato
- **WHEN** it is moved to its target at 100 % center
- **THEN** the rendered note still has a ±30 cent vibrato around the target

### Requirement: Pitch-drift correction
The system SHALL let the user set a drift amount per note (0–100 %, 0 % by default) that flattens the note's slow pitch drift (sagging, scooping into the note) toward its center by that share, while keeping vibrato.

#### Scenario: Flattening a sag
- **GIVEN** a held note that sags 30 cents over its last half, with vibrato
- **WHEN** its drift amount is set to 100 %
- **THEN** the rendered note no longer sags
- **AND** its vibrato is still present

### Requirement: Transitions between notes
The system SHALL move the applied correction gradually from one note's shift to the next across the gap or glide between them, so that no audible step in pitch occurs between notes with different corrections.

#### Scenario: Glide between corrected notes
- **GIVEN** two adjacent notes corrected by −30 and +20 cents with a glide between them
- **WHEN** the tuned take is played
- **THEN** the pitch through the glide changes continuously, with no jump at the midpoint

### Requirement: Tune mode
The system SHALL provide a tune mode for a tuned take in which the plot shows that take's notes as editable blocks at their target pitches over its contour, together with the lines of its scale. The contour shown SHALL reflect the current edits immediately after each edit, without waiting for the audio. Outside notes, and outside tune mode, the existing plot gestures (pan, seek, guide transposition) SHALL keep working as before.

#### Scenario: Entering tune mode
- **GIVEN** a tuned take
- **WHEN** the user enters tune mode on it
- **THEN** its notes and the scale lines are drawn on the plot

#### Scenario: Panning still works
- **GIVEN** tune mode on a tuned take
- **WHEN** the user drags on empty space in the plot
- **THEN** the view pans as it does outside tune mode

### Requirement: Moving notes
In tune mode the system SHALL let the user drag a note vertically to change its target, snapping to the notes of the take's scale, or to any cent while Shift is held. A note moved this way SHALL be marked as edited by hand.

#### Scenario: Snapped move
- **GIVEN** a note targeted at E4 in C major
- **WHEN** the user drags it up by about two semitones
- **THEN** its target becomes F4 or G4, whichever scale note is nearest to where it was dropped

#### Scenario: Free move
- **GIVEN** a note targeted at E4
- **WHEN** the user drags it up while holding Shift and drops it 15 cents higher
- **THEN** its target is E4 + 15 cents

### Requirement: Correction amounts per note
In tune mode the system SHALL let the user set the center and drift amounts of the selected note or notes. A note whose amounts are changed SHALL be marked as edited by hand.

#### Scenario: Amount on a selection
- **GIVEN** three selected notes at 100 % center
- **WHEN** the user sets center to 70 %
- **THEN** all three are corrected at 70 %

### Requirement: Splitting and joining notes
In tune mode the system SHALL let the user split a note in two at a chosen point (double-click on the note) and join two adjacent selected notes into one (J). Each resulting note SHALL take its sung pitch from its own frames and SHALL be movable on its own.

#### Scenario: Splitting a merged note
- **GIVEN** a note that covers two sung pitches, A3 then B3
- **WHEN** the user double-clicks it where B3 starts
- **THEN** there are two notes, at A3 and at B3, each movable on its own

#### Scenario: Joining two notes
- **GIVEN** two adjacent notes, both selected
- **WHEN** the user presses J
- **THEN** they become one note spanning both

### Requirement: Changing the key of a tuned take
The system SHALL let the user change the scale of a tuned take. Notes not edited by hand SHALL be re-snapped to the new scale; notes edited by hand MUST keep their targets.

#### Scenario: Hand edits survive a key change
- **GIVEN** a tuned take in C major where one note was moved by hand to F#4
- **WHEN** the user changes the key to G major
- **THEN** the hand-moved note stays at F#4
- **AND** every other note is re-snapped to G major

### Requirement: Undo and redo of tune edits
The system SHALL let the user undo and redo every tune edit — moving notes, changing amounts, splitting, joining and changing the key — with Ctrl+Z and Ctrl+Shift+Z, in order, and the audio SHALL follow the restored state.

#### Scenario: Undoing a move
- **GIVEN** a note moved from E4 to F4
- **WHEN** the user presses Ctrl+Z
- **THEN** the note is back at E4 and is heard at E4 again

#### Scenario: Redoing a split
- **GIVEN** a note was split and the split was undone
- **WHEN** the user presses Ctrl+Shift+Z
- **THEN** the note is split again at the same point

### Requirement: Hearing edits
After an edit the system SHALL re-render only the part of the tuned take affected by it: the edited notes and their neighbours, extended on each side to the nearest pause in the singing (where the original take is quiet) so that the re-rendered part joins the rest inaudibly. The new audio SHALL be heard on playback within about one second of the edit. Audio outside that part MUST remain unchanged sample for sample. When the user clicks or drops a note, the system SHALL play that note once (audition).

#### Scenario: Quick feedback
- **GIVEN** a three-minute tuned take
- **WHEN** the user drops a moved note and plays over it about a second later
- **THEN** the note is heard at its new pitch

#### Scenario: Rest of the take untouched
- **GIVEN** a tuned take
- **WHEN** a note in the middle is moved
- **THEN** the audio before the pause preceding the previous note, and after the pause following the next note, is identical to before the edit

#### Scenario: No audible join
- **GIVEN** a tuned take
- **WHEN** a note is moved and its region re-rendered
- **THEN** the level of the take does not dip or jump where the re-rendered part meets the rest

#### Scenario: Audition
- **GIVEN** tune mode with the transport stopped
- **WHEN** the user drops a note at a new pitch
- **THEN** that note is played once at its new pitch

### Requirement: Tuned take persistence
The system SHALL save a tuned take's original copy, notes, scale and edits with the project, so that reopening the project restores it fully editable with the same sound. A tuned take SHALL stay fully editable after its source take is deleted. Deleting a tuned take SHALL remove all of its files.

#### Scenario: Source deleted
- **GIVEN** take 7 tuned from take 3
- **WHEN** the user deletes take 3
- **THEN** take 7 still plays the same and its notes can still be edited

#### Scenario: Reopening
- **GIVEN** a tuned take with hand edits
- **WHEN** the project is closed and reopened
- **THEN** the edits, scale and sound of the tuned take are as before

### Requirement: Exporting a tuned take
The system SHALL export a tuned take like any other take: as its current render, a mono WAV starting at song t=0, and in the mixdown if audible.

#### Scenario: Export after edits
- **GIVEN** a tuned take with a note moved after the snap
- **WHEN** the user exports the project
- **THEN** the tuned take's WAV contains the moved note at its new pitch, aligned to song t=0

### Requirement: Tuning hints
The system SHALL explain tuning where it is used: the snap dialog SHALL say what snapping does and that the source take is kept; while in tune mode a permanent bar SHALL list the scale and the gestures (drag, Shift, double-click, J, undo/redo); hovering a note SHALL show its sung pitch, its target and its amounts. The README SHALL describe tuning.

#### Scenario: Gestures visible
- **GIVEN** tune mode on a tuned take
- **WHEN** the user looks below the plot
- **THEN** a bar names the scale and the editing gestures, and it stays while tune mode is on

#### Scenario: Note readout
- **GIVEN** tune mode
- **WHEN** the user hovers a note sung 23 cents flat of E4 and targeted at E4 at 100 % center and 0 % drift
- **THEN** the readout shows the sung pitch (E4 −23 ¢), the target (E4) and the amounts
