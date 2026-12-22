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

### Requirement: R8.3 A machine returns six kinds of action
A machine SHALL return the actions `Send`, `Wait`, `Progress`, `SaveBackup`, `Done` and `Failed`.

Tests: crates/rigpack-proto/src/tests/clone.rs

#### Scenario: A write saves the backup first
- **WHEN** a `toyclone` write runs
- **THEN** the machine returns `SaveBackup` before the first block write and `Progress` for each block

### Requirement: R8.4 A machine returns transport settings
A machine SHALL return the transport settings as an action, in addition to the six kinds.

Tests: crates/rigpack-proto/src/tests/clone.rs

#### Scenario: Configure comes first
- **WHEN** a `toyclone` run starts
- **THEN** the first action is `Configure` with the serial settings of the spec, before any `Send`

### Requirement: R8.5 Framers are pluggable
The framers SHALL be pluggable, with the kinds terminator, length-prefixed and fixed-size.

Tests: crates/rigpack-proto/src/tests/framer.rs

#### Scenario: A terminator frame does not depend on the split
- **WHEN** a stream with terminator frames arrives in any split
- **THEN** the framer returns the same frames

#### Scenario: A length-prefixed frame
- **WHEN** a `toypacket` answer arrives with its length field
- **THEN** the framer returns one frame of the declared length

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
The machines of the synthetic packs SHALL reproduce their recorded frame sequences exactly.

Tests: crates/rigpack-proto/tests/integration/main.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: A recorded sequence replays
- **WHEN** a recorded `toyclone` sequence is replayed, by whole frames and by single bytes
- **THEN** the machine sends exactly the recorded frames

#### Scenario: A changed byte fails the replay
- **WHEN** one byte of an expected frame is changed
- **THEN** the replay fails

### Requirement: R8.9 Each fault ends in its documented failure reason
A timeout, a NAK, a short answer, a checksum error and a disconnect SHALL each end in the documented `Failed` reason.

Tests: crates/rigpack-proto/tests/integration/main.rs, crates/rigpack-proto/src/tests/clone.rs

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
