# Delta Spec: add-source-take-rows

**Capability:** audio-export
**Change:** add-source-take-rows

## MODIFIED Requirements

### Requirement: Mixdown export
The system SHALL export a stereo mixdown WAV of the backing, when it is audible under the playback mix rules and at its volume, plus the takes audible under those rules at their volumes, excluding the vocal stem, starting at song t=0, with the same length and sample rate as the per-take files and without clipping.

#### Scenario: Mixdown reflects the mix
- **GIVEN** a backing and three takes with take 2 muted
- **WHEN** the user exports
- **THEN** the mixdown contains the backing, take 1 and take 3, but not take 2 and not the guide stem

#### Scenario: Loud mix does not clip
- **GIVEN** a backing and takes whose summed peaks exceed full scale
- **WHEN** the user exports
- **THEN** the mixdown file contains the summed signal without hard clipping

#### Scenario: Backing muted or turned down
- **GIVEN** the backing at −6 dB and two audible takes
- **WHEN** the user exports, and then exports again with the backing muted
- **THEN** the first mixdown has the backing 6 dB down, and the second has the takes only
