# Delta Spec: add-source-take-rows

**Capability:** audio-engine
**Change:** add-source-take-rows

## MODIFIED Requirements

### Requirement: Playback mix
The system SHALL output the sum of the backing track, the vocal stem and the takes that are audible, each at its own volume. A muted track MUST NOT be heard, whether or not it is soloed. When any take is soloed, only soloed takes are heard among the takes, and the backing and the vocal stem are heard unless muted. When the backing or the vocal stem is soloed, no take is heard, and among the two sources only the soloed ones are heard. At most one row (a take, the backing or the vocal stem) SHALL be soloed at a time: soloing a row SHALL turn off every other row's solo. The same rule SHALL apply at every practice speed, to the line that says what Play plays, and while recording.

#### Scenario: Takes audible during playback
- **GIVEN** a project with a backing track and two unmuted takes
- **WHEN** playback runs over a region where both takes have audio
- **THEN** the backing and both takes are heard together

#### Scenario: Solo restricts takes
- **GIVEN** three takes with take 2 soloed
- **WHEN** playback runs
- **THEN** only take 2 is heard among the takes
- **AND** the backing is still heard

#### Scenario: Mute wins over solo
- **GIVEN** take 2 soloed and muted, and the backing unmuted
- **WHEN** playback runs
- **THEN** only the backing is heard

#### Scenario: Backing alone with a take soloed
- **GIVEN** take 2 soloed and the backing unmuted
- **WHEN** the user mutes take 2
- **THEN** only the backing is heard

#### Scenario: Soloing a source
- **GIVEN** a backing, an unmuted vocal stem and three unmuted takes
- **WHEN** the user solos the backing
- **THEN** only the backing is heard

#### Scenario: One solo at a time
- **GIVEN** take 2 soloed
- **WHEN** the user solos take 3, and then the backing
- **THEN** take 3 is soloed and take 2 is not; then only the backing is soloed and no take is
- **AND** only the backing is heard

#### Scenario: Source volume
- **GIVEN** the backing's volume set to −12 dB
- **WHEN** playback runs at 100 % and at 60 %
- **THEN** the backing is heard 12 dB quieter at both speeds
