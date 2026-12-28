# protocol-framework Specification

## Purpose

`rigpack-proto` holds the protocol machines of the kit as a sans-IO state machine. This capability states the machine trait, its actions, the framers and the two machine kinds.

## Requirements

### Requirement: R8.1 The protocol crate does no I/O
`rigpack-proto` SHALL be sans-IO, with no async and no I/O. Its dependencies and the detail are in [ARCHITECTURE.md](../../../docs/ARCHITECTURE.md).

Tests: tools/tests/test_proto_sans_io.py

#### Scenario: A source scan finds no I/O
- **WHEN** the manifest and the sources of `rigpack-proto` are scanned
- **THEN** the scan finds no `std::net`, `std::fs`, `async`, `.await` or `unsafe`

### Requirement: R8.2 The Machine trait has four calls
The `Machine` trait SHALL have the calls `start`, `feed`, `tick` and `disconnected`, and each call SHALL return actions.

Tests: crates/rigpack-proto/src/tests/clone.rs, crates/rigpack-proto/src/tests/live.rs

#### Scenario: Chunking does not matter
- **WHEN** a `toyclone` read is fed in chunks of one byte, and again in one chunk
- **THEN** both runs return the same actions

### Requirement: R8.3 The actions of a machine
A machine SHALL return the actions `Configure`, `Send`, `Serve`, `Wait`, `Progress`, `SaveBackup`, `Done` and `Failed`. `Serve` SHALL be the typed data frame of a request-driven write and never a plain `Send`.

Tests: crates/rigpack-proto/src/tests/clone.rs, crates/rigpack-proto/src/tests/request_write.rs

#### Scenario: A write saves the backup first
- **WHEN** a `toyclone` write runs
- **THEN** the machine returns `SaveBackup` before the first block write and `Progress` for each block

#### Scenario: A request-driven write serves its data
- **WHEN** a request-driven write answers a request for data
- **THEN** the machine returns the data frame as `Serve` and not as `Send`

### Requirement: R8.4 A machine returns transport settings
A machine SHALL return the transport settings as the action `Configure`. `Configure` SHALL come at most once before the first `Send`, and after that only right after an accepted rate-change answer.

Tests: crates/rigpack-proto/src/tests/clone.rs

#### Scenario: Configure comes first
- **WHEN** a `toyclone` run starts
- **THEN** the first action is `Configure` with the serial settings of the spec, before any `Send`

### Requirement: R8.5 Framers are pluggable
The framers SHALL be pluggable, with the kinds terminator, length-prefixed, fixed-size and padded. The padded framer SHALL be a length-prefixed variant that releases a frame at the idle gap and drops padding up to a declared maximum.

Tests: crates/rigpack-proto/src/tests/framer.rs

#### Scenario: A terminator frame does not depend on the split
- **WHEN** a stream with terminator frames arrives in any split
- **THEN** the framer returns the same frames

#### Scenario: A length-prefixed frame
- **WHEN** a `toypacket` answer arrives with its length field
- **THEN** the framer returns one frame of the declared length

#### Scenario: A padded frame
- **WHEN** a padded answer is followed by padding bytes and the line idles
- **THEN** the framer releases the frame at the idle gap and drops the padding, and more padding than the declared maximum is a framing error

### Requirement: R8.6 The block clone machine takes its plan from the spec
The block clone machine kind SHALL take its plan from the spec, and its hooks SHALL be code.

Tests: crates/rigpack-proto/src/tests/clone.rs, crates/rigpack-proto/tests/integration/main.rs

#### Scenario: A read gives the whole image
- **WHEN** a `toyclone` block clone read runs against its fake radio
- **THEN** the run ends with `Done` and the image, with progress from one to the block count

### Requirement: R8.7 The live memory machine sends one command per item
The live memory machine kind SHALL send one command per item.

Tests: crates/rigpack-proto/src/tests/live.rs, crates/rigpack-proto/src/tests/live_set.rs

#### Scenario: A get of three items
- **WHEN** a `toyclone` get of three items runs
- **THEN** the machine sends three frames in order, one at a time

### Requirement: R8.8 The machines reproduce the recorded frame sequences
The machines of the synthetic packs SHALL reproduce their recorded frame sequences exactly. The integration tier of `rigpack-proto` SHALL replay the recorded `toyclone` frame sequences, and the integration tier of the `toypacket` pack SHALL replay the `toypacket` machines.

Tests: crates/rigpack-proto/tests/integration/main.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: A recorded sequence replays
- **WHEN** a recorded `toyclone` sequence is replayed, by whole frames and by single bytes
- **THEN** the machine sends exactly the recorded frames

#### Scenario: A changed byte fails the replay
- **WHEN** one byte of an expected frame is changed
- **THEN** the replay fails

#### Scenario: The toypacket replay
- **WHEN** the `toypacket` machines run against their recorded transcripts in the pack's integration tier
- **THEN** the machines send exactly the recorded frames

### Requirement: R8.9 Each fault ends in its documented failure reason
A fault SHALL end in a `Failed` action with one reason of a closed list with stable codes: `timeout`, `nak`, `short-answer`, `checksum`, `disconnected`, `unexpected-answer` and `image-size`.

Tests: crates/rigpack-proto/tests/integration/main.rs, crates/rigpack-proto/src/tests/clone.rs, crates/rigpack-proto/src/tests/framer.rs

#### Scenario: Timeout
- **WHEN** the radio does not answer before the deadline
- **THEN** the run ends with `Failed` and the reason `timeout`

#### Scenario: NAK
- **WHEN** the radio refuses a frame
- **THEN** the run ends with `Failed` and the reason `nak`

#### Scenario: Short answer
- **WHEN** a part of an answer is buffered and the deadline runs out
- **THEN** the run ends with `Failed` and the reason `short-answer`

#### Scenario: Checksum error
- **WHEN** an answer has a wrong checksum
- **THEN** the run ends with `Failed` and the reason `checksum`

#### Scenario: Disconnect
- **WHEN** the caller reports that the radio is gone
- **THEN** the run ends with `Failed` and the reason `disconnected`

#### Scenario: Unexpected answer
- **WHEN** a complete answer has the wrong form
- **THEN** the run ends with `Failed` and the reason `unexpected-answer`

#### Scenario: Image size
- **WHEN** the image to write does not have the size of the plan
- **THEN** the run ends with `Failed` and the reason `image-size`

#### Scenario: The list is closed
- **WHEN** the reasons of `Failed` are listed
- **THEN** the list is the seven reasons of the requirement with their stable codes

### Requirement: R8.10 The prepared read runs a declared mode and a block retry
The prepared read SHALL run the optional members of its declaration (schema 1.1.0). After an accepted or uncertain enter (R10.23) every way out of the run SHALL send the leave frame exactly once; a refused or unsent enter gets none. A failed block read SHALL be repeated up to the declared limit. The loader SHALL refuse a wrong declaration.

Tests: crates/rigpack-proto/src/tests/prepared_read.rs, crates/rigpack-io/src/driver/side_read_tests.rs, crates/rigpack-io/src/driver/leave_tests.rs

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
- **THEN** the loader refuses it with an error at the region `prepared_read`; the limit is 1 to 8 and the version message names 1.1.0. `enter_step` without `leave_step`, or the reverse, does not follow the schema and is refused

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
