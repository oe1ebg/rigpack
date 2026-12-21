# gate Specification

## Purpose

The gate mechanism of the kit (SPEC R9): which frames the read path and the write path admit, the image-level write policy, and the reference twin and differential corpus that check the gate. The kit owns the mechanism; the pack owns the rules (see [docs/SAFETY.md](../../../docs/SAFETY.md)).

## Requirements

### Requirement: R9.1 Read path admits only the read_allowlist
The read path SHALL admit only the pack's `read_allowlist`. See invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md) and [ADR 0012](../../../docs/adr/0012-gate-matcher-model-and-image-write-policy.md).

Tests: crates/rigpack-proto/src/tests/gate.rs, packs/toyclone/src/tests.rs, packs/toypacket/src/radio_tests.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: A command outside the allowlist never reaches a transport
- **WHEN** a read-path session of the `toyclone` or the `toypacket` pack tries to send a command outside the pack's `read_allowlist`
- **THEN** the gate refuses it and nothing reaches the fake radio's transport

#### Scenario: A set form is refused on the read path
- **WHEN** a read-path session of the `toyclone` or the `toypacket` pack tries to send a set form
- **THEN** the gate refuses it before it reaches the transport

### Requirement: R9.2 Write path admits write_set plus the read path
The write path SHALL admit its `write_set` plus the read path. See invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-proto/src/tests/gate.rs, packs/toyclone/src/tests.rs, tools/tests/test_protocol_gate.py

#### Scenario: A read-path frame is admitted on the write path
- **WHEN** a write-path gate of the `toyclone` pack checks a frame that the `read_allowlist` admits
- **THEN** the gate admits it

#### Scenario: A set form outside the write set is refused
- **WHEN** a write-path gate of the `toyclone` pack checks a set form that no `write_set` entry admits
- **THEN** the gate refuses it before it reaches a transport

### Requirement: R9.3 Deny wins
`deny` SHALL win as in jayt. See invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md) for the `except` list.

Tests: crates/rigpack-proto/src/tests/gate.rs, tools/tests/test_protocol_gate.py

#### Scenario: A denied frame is refused although an entry admits it
- **WHEN** a frame matches an entry of the `toyclone` pack's `read_allowlist` and also a `deny` entry
- **THEN** the gate refuses the frame and names the deny entry

### Requirement: R9.4 Opt-ins are declared
Opt-ins SHALL be declared.

Tests: crates/rigpack-proto/src/tests/gate.rs, tools/tests/test_protocol_gate.py

#### Scenario: An undeclared opt-in is an error
- **WHEN** a session of the `toyclone` pack enables an opt-in that the pack's protocol dictionary does not declare
- **THEN** no gate is built and the run ends with an error

### Requirement: R9.5 Literal, portable regex and structured match
The match kinds SHALL be: literal, portable regex, and a structured matcher (fields of a frame layout: command, address range, length bounds). See [ADR 0012](../../../docs/adr/0012-gate-matcher-model-and-image-write-policy.md).

Tests: crates/rigpack-proto/src/tests/gate.rs, tools/tests/test_protocol_gate.py

#### Scenario: Each match kind admits
- **WHEN** the `toyclone` gate checks a frame that an entry of each match kind (literal, portable regex, structured) matches
- **THEN** the gate admits the frame with that entry

#### Scenario: A regex outside the portable subset is refused
- **WHEN** a protocol dictionary has an entry with a regex outside the portable subset
- **THEN** the dictionary does not load and the error names the entry

### Requirement: R9.6 Packs may add matchers
Packs SHALL be able to add matchers. See "Pack refinements" in [ADR 0012](../../../docs/adr/0012-gate-matcher-model-and-image-write-policy.md).

Tests: crates/rigpack-proto/src/tests/gate.rs

#### Scenario: A pack's own matcher takes part in the decision
- **WHEN** an entry of the `toyclone` pack names a matcher that the pack added in its compiled-in code
- **THEN** the gate applies that matcher when it checks a frame against the entry

### Requirement: R9.7 Image-level write policy
Before a write machine builds frames, rigpack SHALL check the image change against the pack's writable image ranges. See invariant 2 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-proto/src/tests/write_policy.rs, packs/toyclone/src/tests.rs, crates/rigpack-io/src/tests/driver.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: An image change outside the writable ranges is refused
- **WHEN** a write to the fake `toyclone` or `toypacket` radio carries an image change outside the pack's writable image ranges
- **THEN** the change is refused before any frame is built

### Requirement: R9.8 Only a gate-created value reaches a transport
A frame SHALL reach a transport only as a value that the gate created. See invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-proto/src/gate/frame.rs, crates/rigpack-io/src/transport.rs

#### Scenario: Raw bytes cannot be sent
- **WHEN** code tries to hand raw bytes, not a value that the gate created, to a transport
- **THEN** the code does not compile

### Requirement: R9.9 Gate coverage
The gate SHALL have 100% branch coverage.

Tests: tools/check_coverage.py, tools/coverage_floors.json

#### Scenario: The coverage check enforces the gate floor
- **WHEN** `tools/ci.sh --coverage` runs and the gate is below 100% coverage
- **THEN** the coverage check fails

### Requirement: R9.10 Reference gate driven only by the dictionary
A repo-internal Python reference gate in `tools/` SHALL be driven only by a synthetic pack's protocol dictionary (`read_allowlist`, `write_set`, `deny`, `opt_ins`).

Tests: tools/tests/test_protocol_gate.py

#### Scenario: The twin decides from the toyclone dictionary
- **WHEN** the reference gate `tools/protocol_gate.py` loads the protocol dictionary of the `toyclone` pack and checks a frame
- **THEN** it decides from that dictionary alone

### Requirement: R9.11 Reference gate holds no command string
The reference gate SHALL carry no command string of its own.

Tests: tools/tests/test_protocol_gate.py

#### Scenario: The twin source holds no frame of the pack
- **WHEN** the source of `tools/protocol_gate.py` is searched for the frames of the `toyclone` pack
- **THEN** none is found

### Requirement: R9.12 Fixed-seed differential corpus
A fixed-seed differential corpus of random and mutated frames under several gate configurations SHALL be generated with the other conformance fixtures by `tools/make_fixtures.py`.

Tests: tools/tests/test_make_fixtures.py

#### Scenario: The corpus is generated with the fixtures
- **WHEN** `tools/make_fixtures.py` runs twice
- **THEN** it writes the same gate corpus for the `toyclone` pack both times, with frames under several gate configurations

### Requirement: R9.13 Corpus listed in MANIFEST.json
The differential corpus SHALL be listed in `MANIFEST.json`.

Tests: tools/tests/test_make_fixtures.py

#### Scenario: The corpus is in the manifest
- **WHEN** the conformance fixtures are generated
- **THEN** `conformance/MANIFEST.json` lists the gate corpus of the `toyclone` pack

### Requirement: R9.14 Refined decisions are a subset of the twin
For every corpus frame and configuration whose decision rests on a pack refinement, every frame the Rust gate admits SHALL also be admitted by the twin with the same entry (Rust admits are a subset of twin admits).

Tests: crates/rigpack-conformance/src/gate.rs, packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: A refined admit is a twin admit
- **WHEN** the `toyclone` gate admits a corpus frame whose decision rests on a pack refinement
- **THEN** the twin admits the same frame under the same configuration with the same entry

### Requirement: R9.15 Other decisions are exactly equal
For every other frame and configuration, the decision and the admitting or deny entry SHALL be exactly equal.

Tests: crates/rigpack-conformance/src/gate.rs, packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/radio.rs, tools/tests/test_protocol_gate.py

#### Scenario: An unrefined decision is the twin's decision
- **WHEN** the `toyclone` gate checks a corpus frame whose decision does not rest on a pack refinement
- **THEN** its decision and its admitting or deny entry are exactly equal to the twin's

### Requirement: R9.16 Integration replay of the corpus
An integration test SHALL replay the corpus against the Rust gate.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: The integration tier replays the corpus
- **WHEN** the integration tier of the `toyclone` pack runs
- **THEN** it replays every case of `conformance/toyclone/gate/corpus.json` against the Rust gate
