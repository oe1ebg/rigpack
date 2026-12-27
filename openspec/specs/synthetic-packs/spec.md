# synthetic-packs Specification

## Purpose

The synthetic packs `toyclone` and `toypacket` carry made-up facts and exercise every mechanism of the kit. This capability states what the two packs are and what their fixtures guarantee.

## Requirements

### Requirement: R11.1 The synthetic packs hold made-up facts
The synthetic packs SHALL live in `packs/` and SHALL hold made-up facts only. The pack guide is [PACKS.md](../../../docs/PACKS.md).

Tests: no test

#### Scenario: The radio is made up
- **WHEN** a reader looks at the radio of `toyclone`
- **THEN** its model, layouts and values are invented and describe no real radio

### Requirement: R11.2 The fixtures are deterministic
The synthetic packs SHALL have deterministic fixtures from `tools/make_fixtures.py`.

Tests: tools/tests/test_make_fixtures.py, tools/tests/test_make_fixtures_toypacket.py, crates/rigpack-conformance/src/apply.rs

#### Scenario: Regeneration reproduces every file
- **WHEN** the fixtures are regenerated
- **THEN** every file is reproduced byte for byte

### Requirement: R11.3 The manifest matches the fixtures
`MANIFEST.json` SHALL match the generated fixtures.

Tests: tools/tests/test_make_fixtures.py, crates/rigpack-conformance/src/apply.rs

#### Scenario: The manifest lists every file
- **WHEN** the fixtures are regenerated
- **THEN** `MANIFEST.json` holds a hash for every other file and the hashes match

### Requirement: R11.4 toyclone is a serial block-clone radio
`toyclone` SHALL be a serial block-clone radio with an ident handshake, and a block read and write with checksum and ack.

Tests: crates/rigpack-proto/tests/integration/main.rs, crates/rigpack-proto/src/tests/clone.rs

#### Scenario: A clone read
- **WHEN** the machine of `toyclone` reads an image from its fake radio
- **THEN** it sends the ident, then one read frame for each block, and each answer passes its checksum

#### Scenario: A clone write
- **WHEN** the machine of `toyclone` writes an image
- **THEN** each block write is followed by its ack

### Requirement: R11.5 toyclone has a fixed-layout image
`toyclone` SHALL have a fixed-layout image.

Tests: packs/toyclone/tests/integration/main.rs, tools/tests/test_make_fixtures.py

#### Scenario: Two layouts with fixed sizes
- **WHEN** the image fixtures of `toyclone` are generated
- **THEN** each image has the fixed size of its layout

### Requirement: R11.6 toyclone has live-memory get and set
`toyclone` SHALL have live-memory get and set.

Tests: packs/toyclone/src/live_set_tests.rs, crates/rigpack-proto/src/tests/live_set.rs

#### Scenario: A live set
- **WHEN** a set of two items runs against the fake radio of `toyclone`
- **THEN** the machine sends two frames and completes

### Requirement: R11.7 toypacket is a packet radio with binary frames
`toypacket` SHALL be a packet radio over a USB-bulk-like transport with binary frames and a length and checksum header.

Tests: packs/toypacket/src/radio_tests.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: No serial transport
- **WHEN** the machines of `toypacket` start
- **THEN** they emit no `Configure`, and the protocol holds USB settings

### Requirement: R11.8 toypacket has a directory of runtime-sized tables
`toypacket` SHALL have an image with a directory of tables whose sizes are known only at run time, and UTF-16 names.

Tests: packs/toypacket/src/tests.rs

#### Scenario: Records of two sizes
- **WHEN** two images of `toypacket` with different record sizes are parsed and built
- **THEN** each rebuilds byte for byte

#### Scenario: A UTF-16 name
- **WHEN** a channel name of `toypacket` is decoded and encoded
- **THEN** it round-trips as UTF-16 text

### Requirement: R11.9 toypacket transforms the image on write
`toypacket` SHALL have a transformed image on write.

Tests: packs/toypacket/src/radio_tests.rs

#### Scenario: The commit rewrites declared bytes
- **WHEN** the fake radio of `toypacket` commits a write and is told to rewrite a range
- **THEN** it rewrites the declared bytes only

### Requirement: R11.10 Both packs have fake radios
Both synthetic packs SHALL have fake radios.

Tests: packs/toyclone/src/tests.rs, packs/toypacket/src/radio_tests.rs

#### Scenario: A run against a fake radio
- **WHEN** a machine of either pack runs against its fake radio
- **THEN** the run ends with `Done` or a `Failed` reason, and never touches a real radio

### Requirement: R11.11 Each pack passes the pack requirements
Each synthetic pack SHALL pass the requirements R4 to R10.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/main.rs

#### Scenario: The shared runner passes
- **WHEN** the shared runner replays every fixture of `toyclone` and of `toypacket`
- **THEN** every case passes

### Requirement: R11.12 The packs test every row of the capability matrix
Between them, the two packs SHALL have a test for every row of the capability matrix. The matrix is [CAPABILITIES.md](../../../docs/CAPABILITIES.md).

Tests: tools/tests/test_check_capability_matrix.py, tools/tests/test_matrix_toy_tests.py

#### Scenario: Every needed row is covered
- **WHEN** the matrix check gets the row IDs F1, F2, P1 and P2
- **THEN** it reports all of them covered

#### Scenario: A covered row names a test that does not exist
- **WHEN** the Toy test cell of a covered row names a test that no Rust, Python, JS or TS test of the repository has
- **THEN** the check fails and names the row and the missing test
