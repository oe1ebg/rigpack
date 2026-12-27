## ADDED Requirements

### Requirement: R10.19 An ending that drops the machine's unsent leave frame sends the leave frame
When a session ends in mode leaving or left, the machine's own leave frame was never handed to the link and the ending drops it from the machine's batch, the session core SHALL send the declared leave frame once by the existing leave path. The error code SHALL stay as it was. See docs/SAFETY.md.

Tests: crates/rigpack-io/src/driver/leave_tests.rs, crates/rigpack-io/src/driver/unlock_tests.rs, crates/rigpack-io/src/driver/subscription_tests.rs, crates/rigpack-io/tests/integration/leave.rs

#### Scenario: An interrupt at the last progress still sends the leave frame
- **WHEN** a machine returns its last progress and its own leave frame in one batch with its mode leaving, and the interrupt is taken at that progress
- **THEN** exactly one leave frame is sent and the error is `interrupted` with a leave outcome

#### Scenario: A leave frame that was sent gets no second one
- **WHEN** the machine's own leave frame was handed to the link and its answer is missing or the link failed the send
- **THEN** the core sends no leave frame of its own

#### Scenario: A held-back re-lock goes first
- **WHEN** the batch with the machine's own leave frame is held back for a declared re-lock and the session ends before it is sent
- **THEN** the re-lock frame is sent once, then one leave frame, in that order

#### Scenario: A mode that was never left by a frame is unchanged
- **WHEN** the mode is leaving or left and the machine's batch never held a leave frame
- **THEN** the core sends no leave frame
