## MODIFIED Requirements

### Requirement: R8.10 The prepared read runs a declared mode and a block retry
The prepared read SHALL run the optional members of its declaration, a connect step first (R8.12), as its scenarios state: the enter and leave frames, the entering state until the enter answer, the one leave frame (R10.23), the block retry and the loader's refusals.

Tests: crates/rigpack-proto/src/tests/prepared_read.rs, crates/rigpack-io/src/driver/side_read_tests.rs, crates/rigpack-io/src/driver/leave_tests.rs, crates/rigpack-io/tests/integration/connect_step.rs

#### Scenario: The enter frame comes first
- **WHEN** the declaration names an enter step and no connect step
- **THEN** the first frame is the enter frame, and the prepare frame follows only after the enter answer is accepted, with the wait for its answer starting at the prepare frame

#### Scenario: The connect frame comes before the enter frame
- **WHEN** the declaration names a connect step
- **THEN** the first frame is the connect frame, sent once with the connect step's own timeout; the enter frame (else the prepare frame) follows only after the connect answer is accepted, and a block retry never repeats the connect frame

#### Scenario: A failed connect step sends no enter and no leave frame
- **WHEN** the connect answer is refused, lost, short, fails its check or is unexpected, or the link disconnects or the run is interrupted while it is awaited, or the gate refuses the connect frame
- **THEN** the run ends with that error at the connect step; no enter, prepare or leave frame is sent, the mode was never entering, and no backup is saved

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

#### Scenario: The mode follows the enter answer
- **WHEN** the batch with the enter frame is out
- **THEN** the mode is entering until the enter answer is taken; an accepted answer sets entered, a refusal of the enter hook with Nak sets not entered, and every other ending (timeout, short answer, checksum error, unexpected answer, disconnect, interrupt) leaves it at entering and fails the run with that first error

#### Scenario: The leave frame after a lost enter answer
- **WHEN** the enter frame was handed to the link and its answer is lost, short, fails its check or is unexpected
- **THEN** the mode stays entering, the session core sends the leave frame once, on the read path, and the error stays the failure of the enter step; a leave frame that gets no answer ends with the leave outcome unanswered and no further frame

#### Scenario: A refused enter gets no leave frame
- **WHEN** the enter hook refuses the enter answer with Nak, or the enter frame is never handed to the link
- **THEN** no leave frame is sent; the mode is not entered after the Nak, and it stays entering when the enter frame is never handed to the link

#### Scenario: A failed block read is repeated
- **WHEN** a block read times out and the declaration has `block_retry` with repeats left
- **THEN** the same block read is sent again with the declared drain window and pause, and the run fails with that reason only after `limit` repeats

#### Scenario: The loader refuses a wrong declaration
- **WHEN** a declaration has a retry limit of 0 or 9, a `window_ms` of 0, an unknown step, or a member under a schema version below 1.1.0
- **THEN** the loader refuses it with an error at the region `prepared_read`; the limit is 1 to 8 and the version message names 1.1.0. `enter_step` without `leave_step`, or the reverse, does not follow the schema and is refused. A `connect_step` that names no step, or a `connect_step` or `discard_ms` under a `schema_version` below 1.3.0, is refused with an error at `prepared_read` (the version message names 1.3.0); a `discard_ms` of 0 or above 1000 does not follow the schema

### Requirement: R8.12 The prepared read runs a declared connect step and discard window
The prepared read SHALL run the optional `connect_step` and `discard_ms` (schema 1.3.0): the connect frame first, once, never skipped; a window of at most `discard_ms` before the first frame that drops received bytes. After the accepted connect answer it SHALL report a progress point before its next frame. Hooks and declaration SHALL agree.

Tests: crates/rigpack-proto/src/tests/prepared_read.rs, crates/rigpack-io/src/driver/side_read_tests.rs, crates/rigpack-io/tests/integration/connect_step.rs

#### Scenario: The connect step runs first and once
- **WHEN** the declaration names a connect step with or without enter and leave steps
- **THEN** the frames on the link are connect, enter, prepare, blocks and leave (or connect, prepare and blocks), the wait for the connect answer is the connect step's own timeout, and the wait for the prepare answer starts at the prepare frame

#### Scenario: A failed connect step ends the run before the enter frame
- **WHEN** the connect answer is refused, lost, or the link disconnects or is interrupted while it is awaited
- **THEN** exactly one frame was sent, the run ends with the error at the connect step, the session core sends no leave frame and no backup is saved

#### Scenario: Stale bytes are dropped by the window
- **WHEN** stale bytes are in the receive buffer at open, and the declaration has `discard_ms`
- **THEN** they are dropped before the first frame and the read gets its image; without `discard_ms` the same bytes are taken as the first answer and the run fails at the first step

#### Scenario: The window comes once before the first frame
- **WHEN** the declaration has `discard_ms` with or without a connect step
- **THEN** the window comes before the connect frame, else the enter frame, else the prepare frame, never before a later frame, and the prepare deadline starts after the window when the prepare frame is first

#### Scenario: The hooks and the declaration must agree
- **WHEN** a declared connect step has no connect frame in the hooks, or the hooks have a connect frame without a declared connect step
- **THEN** the machine is refused with an error at `prepared_read`, the driver ends the read with a pack error before any line opens, and no frame is sent and no backup is saved

#### Scenario: No caller input changes the connect step
- **WHEN** a driver option, a shell, an MCP client or a binding tries to skip or change the connect step, the comparison of the hooks or `discard_ms`
- **THEN** none exists, and a connect frame outside the read allowlist is refused by the gate before any byte reaches the link

#### Scenario: The connect answer arrives after the interrupt
- **WHEN** an interruptible prepared read is interrupted while the connect answer is awaited and the answer then arrives, with or without an enter step, in the modes `prepared` and `prepared-announced`
- **THEN** exactly one frame, the connect frame, is on the link, the run ends with `interrupted`, no enter, prepare, block or leave frame is sent and no backup is saved; a run that is not interrupted still sends the frames in order

#### Scenario: A connect frame that vanishes after the build
- **WHEN** the hooks give the connect frame when the machine is built and none when the run starts
- **THEN** the read fails with a pack error that names `prepared_read` before any frame is sent, no enter or prepare frame takes the place of the connect frame, and no backup is saved

#### Scenario: The order of the steps and the time of the hook check
- **WHEN** a pack declares an unlock step with the connect step, or uses the prepared machine as its normal read
- **THEN** the unlock step comes before the connect frame; the machine of a live write is built before any line opens, and the machine of the normal read after the line opens, so its hook mismatch error comes then, still before any frame

#### Scenario: The window ends at its limit
- **WHEN** the link delivers bytes without a pause during the window, which uses receives only and no purge control
- **THEN** the window ends no later than `discard_ms` after it starts and the first frame of the run is sent; an empty receive of a USB packet link ends it at once, so older bytes can remain
