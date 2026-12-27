## ADDED Requirements

### Requirement: R10.23 An uncertain enter outcome sends the leave frame
When a session ends with the machine in mode entering and the core handed a frame of the machine to the link while the machine reported entering, the session core SHALL send the machine's declared leave frame exactly once by the existing leave path (the gate of the session's path, the leave step's timeout, the outcome in the leave member). It SHALL send no leave frame when no such frame reached the link. The error code SHALL stay as it was. A machine in mode entering SHALL start no subscribe frame and get no cancel frame. The leave frame SHALL never be retried and no link SHALL be reopened. No binding, client or run-time option SHALL enable, disable or widen this leave. See docs/SAFETY.md.

Tests: crates/rigpack-io/src/driver/leave_tests.rs, crates/rigpack-io/src/driver/side_read_tests.rs, crates/rigpack-proto/src/tests/prepared_read.rs

#### Scenario: A lost enter answer sends one leave frame
- **WHEN** the enter frame was handed to the link and its answer times out
- **THEN** one leave frame is sent on the read path, the error stays `timeout` and a leave outcome is recorded

#### Scenario: A machine failure, a disconnect or an interrupt while entering
- **WHEN** the enter answer fails its check, the link disconnects while the answer is awaited, or an interrupt is taken while the mode is entering
- **THEN** the core hands one leave frame to the same link (unsent when the link stays gone) and the error stays as it was

#### Scenario: An unsent enter frame gets no leave frame
- **WHEN** the gate refuses the enter frame, or the session ends before the enter frame reaches the link
- **THEN** no leave frame is sent and the error is the gate refusal or the earlier failure

#### Scenario: The gate checks the leave frame
- **WHEN** the gate of the read path refuses the leave frame after an uncertain enter outcome
- **THEN** the leave outcome is refused, no bytes are sent and the first error stays
