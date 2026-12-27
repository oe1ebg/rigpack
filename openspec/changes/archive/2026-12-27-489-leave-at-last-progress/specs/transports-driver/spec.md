## ADDED Requirements

### Requirement: R10.19 An ending that drops the machine's unsent leave frame sends the leave frame
The session core SHALL treat a machine whose mode is leaving or left as left only when it handed the machine's own leave frame to the link. When a session ends by an interrupt, a machine failure, a rule's error or a disconnect while the mode is leaving or left, and the machine's leave frame is still in the part of the batch that the core drops (gated and waiting, or held back for a re-lock), the core SHALL send the machine's declared leave frame once by the existing leave path: through the gate of the session's path, with the leave step's declared timeout, and with its outcome in the error. The error code SHALL stay as it was. No subscribe, cancel or re-lock frame SHALL be sent a second time because of this rule. A held-back re-lock SHALL be sent once before the leave frame, except after a disconnect. See docs/SAFETY.md.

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
