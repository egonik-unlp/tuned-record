# Delta Spec: add-source-take-rows

**Capability:** source-tracks
**Change:** add-source-take-rows

## Purpose

Give the backing track and the vocal stem the controls of a take, so the singer can hear any combination of the song's sources and their takes, at the levels they choose.

## ADDED Requirements

### Requirement: Source rows
The system SHALL show the backing track and the vocal stem, when imported, as two rows at the top of the takes list, each with the controls of a take: listen (that source alone, from where the playhead is), mute, solo, volume and delete. A source row SHALL be told apart from a take by its name ("Backing", "Guide voice") and the imported file name. It SHALL NOT offer recording over it or choosing it as a take.

#### Scenario: Rows appear on import
- **GIVEN** a project with no sources
- **WHEN** the user imports a backing track and a vocal stem
- **THEN** a "Backing" row and a "Guide voice" row appear above the takes, each with listen, M, S, volume and delete

#### Scenario: Listening to the backing alone
- **GIVEN** a project with a backing, a vocal stem and two audible takes
- **WHEN** the user presses listen on the backing row
- **THEN** only the backing is heard

#### Scenario: Guide row replaces the guide switch
- **GIVEN** a project with a vocal stem and its row muted
- **WHEN** the user presses G
- **THEN** the guide row is unmuted and the vocal stem is heard at its volume

### Requirement: Source settings persistence
The system SHALL save each source's mute, solo, volume and pitch-tools choice with the project and restore them when it is opened. A project saved before source rows existed SHALL open with the backing unmuted at 0 dB, and with the guide row muted or not and at the level that its former audible-guide switch and level had.

#### Scenario: Reopening keeps the settings
- **GIVEN** the backing at −8 dB and the guide row soloed
- **WHEN** the project is closed and reopened
- **THEN** the backing is at −8 dB and the guide row is soloed

#### Scenario: Older project
- **GIVEN** a project saved before this change, with the audible guide off at −6 dB
- **WHEN** it is opened
- **THEN** the backing row is unmuted at 0 dB and the guide row is muted at −6 dB
- **AND** playback sounds as it did before

### Requirement: Pitch tools on a source
The system SHALL let the user opt in, per source row and off by default, to the pitch tools a take has: showing or hiding its pitch contour on the plot, making a harmony from it, and snapping it to a scale. A harmony or a tuned take made from a source SHALL be a new take, aligned to song t=0 like the source, and labelled with the source it came from. When the backing's pitch tools are turned on, the system SHALL warn that the backing is a mix and that its pitch line follows the most prominent voice only.

#### Scenario: Snapping the guide voice
- **GIVEN** a vocal stem with pitch tools turned on for its row
- **WHEN** the user chooses "Snap to scale…" on the guide row and confirms A minor
- **THEN** a new take appears, labelled as tuned from the guide voice in A minor, starting at song t=0 with the stem's length

#### Scenario: Harmony from the guide voice
- **GIVEN** a vocal stem with pitch tools turned on for its row
- **WHEN** the user makes a harmony a 3rd above from the guide row
- **THEN** a new take appears, labelled as a 3rd above the guide voice, aligned to the song

#### Scenario: Pitch tools are opt-in
- **GIVEN** a backing row with pitch tools off
- **WHEN** the user looks at the row
- **THEN** it offers no contour, harmony or snap controls

#### Scenario: Warning on the backing
- **GIVEN** a backing row with pitch tools off
- **WHEN** the user turns them on
- **THEN** the user is told that the backing is a mix and its pitch line follows the most prominent voice only

### Requirement: Removing a source
The system SHALL let the user delete the backing or the vocal stem from the project after confirming. Deleting the vocal stem SHALL also remove its reference contour, phrases, phrase scores and note targets, and the app SHALL keep working without them until a stem is imported again. Takes made from a deleted source SHALL keep playing and SHALL keep their label.

#### Scenario: Deleting the backing
- **GIVEN** a project with a backing and takes
- **WHEN** the user deletes the backing row and confirms
- **THEN** the backing row is gone, playback plays the takes only, and "Import backing track…" adds one again

#### Scenario: Deleting the guide voice
- **GIVEN** a project with a vocal stem, its phrases scored, and a take tuned from the guide voice
- **WHEN** the user deletes the guide row and confirms
- **THEN** no guide, note bars, phrases or phrase scores are shown
- **AND** the tuned take still plays and is still labelled as tuned from the guide voice
