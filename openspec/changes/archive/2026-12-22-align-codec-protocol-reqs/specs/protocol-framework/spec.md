## RENAMED Requirements

- FROM: `### Requirement: R8.3 A machine returns six kinds of action`
- TO: `### Requirement: R8.3 The actions of a machine`

## MODIFIED Requirements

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
