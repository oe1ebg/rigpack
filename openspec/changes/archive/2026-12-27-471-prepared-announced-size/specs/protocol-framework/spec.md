## ADDED Requirements

### Requirement: R8.11 The prepared-announced read takes its expected size from the prepare answer
A read in the mode `prepared-announced` SHALL take its expected size from the prepare answer, not from the caller's expected identity. A wrong or missing size SHALL fail the run with no backup. No write, restore or live run SHALL accept the mode.

Tests: crates/rigpack-io/tests/integration/prepared_read.rs, crates/rigpack-io/src/driver/read_mode_tests.rs, crates/rigpack-io/src/driver/side_read_tests.rs, crates/rigpack-proto/src/tests/radio_clone.rs, crates/rigpack-cli/tests/integration/read.rs

#### Scenario: A size inside the limits passes
- **WHEN** the prepare answer announces a size inside the limits and the expected identity has the right model and another size
- **THEN** the read returns the image of the announced size and saves the backup, and it sends the same frames as the mode `prepared`

#### Scenario: A size outside the limits fails
- **WHEN** the prepare answer announces a size below `min_size` or above `max_size`
- **THEN** the run fails at `prepared_read.size`, no block read is sent and no backup is saved

#### Scenario: An image length outside the limits fails
- **WHEN** the image length is below `min_size` or above `max_size`
- **THEN** the run ends with `size-mismatch` against the nearest limit

#### Scenario: An image that differs from the announced size fails
- **WHEN** the image length lies inside the limits but differs from the announced size
- **THEN** the run ends with `size-mismatch` and saves no backup, also when the pack reports the image length as the identity size

#### Scenario: A run without an announced size fails
- **WHEN** the run ends with an image but the prepare answer announced no size
- **THEN** the run fails with a `pack` error and saves no backup

#### Scenario: No caller input widens the mode
- **WHEN** a caller argument, binding option or configuration tries to set the limits or skip the model check
- **THEN** none exists: the pack's `prepared_read` sets the limits and the model is always compared

#### Scenario: The shells and bindings accept the name
- **WHEN** a shell or binding takes a read mode
- **THEN** it accepts `prepared-announced`; the model is still compared (`model-mismatch`, or `backup-unknown` when the pack cannot tell)

#### Scenario: Another model fails
- **WHEN** the model of the image differs from the expected model
- **THEN** the run ends with `model-mismatch` and saves no backup

#### Scenario: The mode keeps the read-path rules
- **WHEN** a read in this mode needs a frame of the write set, a model without access, or a backup folder that does not accept files
- **THEN** the gate or the driver refuses it as in the mode `prepared`, and the mode cannot be selected by a write, a restore or a live run
