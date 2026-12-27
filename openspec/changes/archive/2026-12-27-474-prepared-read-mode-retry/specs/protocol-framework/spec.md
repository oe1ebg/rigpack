## ADDED Requirements

### Requirement: R8.10 The prepared read runs a declared mode and a block retry
The prepared read SHALL run the optional members of its declaration (schema 1.1.0). The enter frame SHALL come before the prepare frame and the leave frame after the last block. After an accepted enter answer, every way out of the run SHALL send the leave frame exactly once. A failed block read SHALL be repeated up to the declared limit. The loader SHALL refuse a wrong declaration.

Tests: crates/rigpack-proto/src/tests/prepared_read.rs, crates/rigpack-io/src/driver/side_read_tests.rs

#### Scenario: The enter frame comes first
- **WHEN** the declaration names an enter step
- **THEN** the first frame is the enter frame, and the prepare frame follows only after the enter answer is accepted, with the wait for its answer starting at the prepare frame

#### Scenario: The leave frame follows the last block
- **WHEN** the declaration names a leave step and the last block is accepted
- **THEN** the machine sends the leave frame once and ends with the image after the leave answer is accepted

#### Scenario: The leave frame after a failure
- **WHEN** a block read fails after the enter answer was accepted
- **THEN** the session core sends the leave frame once, on the read path, and the error stays the failure of the machine; the enter, prepare and leave steps are never repeated

#### Scenario: The leave frame after a disconnect
- **WHEN** the link reports a disconnect while a block read is awaited, after the enter answer was accepted
- **THEN** the session core hands the leave frame once to the same link; a link that stays gone records it as `unsent`, and it is not sent again

#### Scenario: The leave frame after an interrupt
- **WHEN** an interruptible run is interrupted at a progress point after the enter answer was accepted, the progress of the last block included
- **THEN** the leave frame is sent exactly once and the run ends with `interrupted`; the machine reports the progress of the last block after its own leave frame, so an interrupt there finds the frame sent and the session core sends no second one

#### Scenario: A failed block read is repeated
- **WHEN** a block read times out and the declaration has `block_retry` with repeats left
- **THEN** the same block read is sent again with the declared drain window and pause, and the run fails with that reason only after `limit` repeats

#### Scenario: The loader refuses a wrong declaration
- **WHEN** a declaration has a retry limit of 0 or 9, a `window_ms` of 0, an unknown step, or a member under a schema version below 1.1.0
- **THEN** the loader refuses it with an error at the region `prepared_read`; the limit is 1 to 8 and the version message names 1.1.0. `enter_step` without `leave_step`, or the reverse, does not follow the schema and is refused
