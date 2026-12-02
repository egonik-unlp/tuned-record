# Delta Spec: add-source-take-rows

**Capability:** reference-contour
**Change:** add-source-take-rows

## MODIFIED Requirements

### Requirement: Audible guide
The system SHALL let the user switch playback of the vocal stem on and off and set its level, independently of the backing, with the mute and volume of the guide voice's row in the takes list; G SHALL toggle that mute.

#### Scenario: Guide enabled
- **GIVEN** a project with a vocal stem and its row unmuted
- **WHEN** playback runs
- **THEN** the vocal stem is heard together with the backing at the guide row's volume

#### Scenario: Guide disabled
- **GIVEN** the guide row is muted
- **WHEN** playback runs
- **THEN** only the backing and the audible takes are heard
