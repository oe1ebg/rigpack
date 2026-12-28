# gate Specification

## Purpose

The gate mechanism of the kit (SPEC R9): which frames the read path and the write path admit, the image-level write policy, and the reference twin and differential corpus that check the gate. The kit owns the mechanism; the pack owns the rules (see [docs/SAFETY.md](../../../docs/SAFETY.md)).

## Requirements

### Requirement: R9.1 Read path admits only enabled read_allowlist entries
The read path SHALL admit only the enabled entries of the pack's `read_allowlist`, plus only the lists that R9.17 and R9.18 name for it. Opt-ins, targets and bounds SHALL only narrow. See invariant 1 of [SAFETY](../../../docs/SAFETY.md), ADR 0012, ADR 0040 and the SAFETY section "Credential frames and the per-run secret".

Tests: crates/rigpack-proto/src/tests/gate.rs, packs/toyclone/src/tests.rs, packs/toypacket/src/radio_tests.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: A command outside the allowlist never reaches a transport
- **WHEN** a read-path session of the `toyclone` or the `toypacket` pack tries to send a command outside the pack's `read_allowlist`
- **THEN** the gate refuses it and nothing reaches the fake radio's transport

#### Scenario: A set form is refused on the read path
- **WHEN** a read-path session of the `toyclone` or the `toypacket` pack tries to send a set form
- **THEN** the gate refuses it before it reaches the transport

### Requirement: R9.2 Write path admits write_set plus the read path
The write path SHALL admit the enabled entries of its `write_set`, plus the read path, plus only the compiled-in lists that R9.17 and R9.18 name for the write path. Every set form outside the `write_set` SHALL be refused before it reaches a transport. See invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md), ADR 0040 and the SAFETY section "Credential frames and the per-run secret".

Tests: crates/rigpack-proto/src/tests/gate.rs, packs/toyclone/src/tests.rs, tools/tests/test_protocol_gate.py

#### Scenario: A read-path frame is admitted on the write path
- **WHEN** a write-path gate of the `toyclone` pack checks a frame that the `read_allowlist` admits
- **THEN** the gate admits it

#### Scenario: A set form outside the write set is refused
- **WHEN** a write-path gate of the `toyclone` pack checks a set form that no `write_set` entry admits
- **THEN** the gate refuses it before it reaches a transport

### Requirement: R9.3 Deny wins
A `deny` entry SHALL win over every admitting entry, unless every admitting entry is in the `except` list of that deny entry. A USB vendor deny entry SHALL always win; it has no `except` list. See invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md) and [ADR 0015](../../../docs/adr/0015-vendor-control-requests-and-packet-stream-adapter.md).

Tests: crates/rigpack-proto/src/tests/gate.rs, tools/tests/test_protocol_gate.py

#### Scenario: A denied frame is refused although an entry admits it
- **WHEN** a frame matches an entry of the `toyclone` pack's `read_allowlist` and also a `deny` entry
- **THEN** the gate refuses the frame and names the deny entry

#### Scenario: Every admitter is excepted
- **WHEN** a frame matches a `deny` entry and every entry that admits it is in the `except` list of that deny entry
- **THEN** the gate admits the frame

#### Scenario: A vendor deny entry refuses
- **WHEN** a vendor control request matches a vendor entry that admits it and also a vendor deny entry
- **THEN** the gate refuses the request and names the deny entry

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

### Requirement: R9.6 Pack refinements only narrow
A pack MAY add a refinement: a named, compiled-in predicate that the gate ANDs with the kit matcher of an entry. A refinement SHALL only narrow: it never admits a frame that the kit matcher refuses. A `deny` entry SHALL NOT have a refinement. See "Pack refinements" in [ADR 0012](../../../docs/adr/0012-gate-matcher-model-and-image-write-policy.md) (option 3) and invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: crates/rigpack-proto/src/tests/gate.rs

#### Scenario: A refinement that refuses narrows the entry
- **WHEN** an entry of the `toyclone` pack names a refinement and the refinement refuses a frame that the kit matcher of the entry matches
- **THEN** the gate does not admit the frame with that entry

#### Scenario: A refinement never admits more
- **WHEN** the kit matcher of an entry refuses a frame and the refinement of the entry would accept it
- **THEN** the gate does not admit the frame with that entry

#### Scenario: A deny entry with a refinement does not load
- **WHEN** a protocol dictionary has a `deny` entry that names a refinement
- **THEN** the dictionary does not load and the error names the entry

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

#### Scenario: A reported answer bound never makes a gate admit a refused frame
- **WHEN** a machine reports an answer bound for a session and the session core rebuilds the gate of that session
- **THEN** the rebuilt gate admits no frame that the gate before it refused

### Requirement: R9.9 Gate coverage
The Rust gate and the write policy SHALL have 100% line and region coverage, and the Python twin SHALL have 100% branch coverage, as `tools/coverage_floors.json` enforces. See invariant 10 of [docs/SAFETY.md](../../../docs/SAFETY.md).

Tests: tools/check_coverage.py, tools/coverage_floors.json

#### Scenario: The coverage check enforces the floors
- **WHEN** `tools/ci.sh --coverage` runs and a gate or write-policy file is below 100% lines or regions, or the twin is below 100% branches
- **THEN** the coverage check fails

### Requirement: R9.10 Reference gate driven only by the dictionary
A repo-internal Python reference gate in `tools/` SHALL be driven only by the protocol dictionary of a synthetic pack: its allow, write, deny and opt-in lists, its layouts, its image policy, its `vendor_control` table, its `request_framing` and its credential section. It SHALL implement no pack refinement.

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

### Requirement: R9.12 Fixed-seed differential corpora
Three fixed-seed differential corpora SHALL be generated with the other conformance fixtures: the `toyclone` corpus of random and mutated frames and the `toyclone` vendor corpus of vendor control requests, both by `tools/make_fixtures.py`, and the `toypacket` corpus by `tools/make_fixtures_toypacket.py`. Each corpus holds its cases under several gate configurations.

Tests: tools/tests/test_make_fixtures.py

#### Scenario: The corpora are generated with the fixtures
- **WHEN** `tools/make_fixtures.py` runs twice
- **THEN** it writes the same `toyclone` corpus and the same `toyclone` vendor corpus both times

### Requirement: R9.13 Corpora listed in MANIFEST.json
The three differential corpora SHALL be listed in `MANIFEST.json`.

Tests: tools/tests/test_make_fixtures.py

#### Scenario: The corpora are in the manifest
- **WHEN** the conformance fixtures are generated
- **THEN** `conformance/MANIFEST.json` lists the `toyclone` corpus, the `toyclone` vendor corpus and the `toypacket` corpus

### Requirement: R9.14 Refined decisions are a subset of the twin
For every frame of the `toyclone` and `toypacket` corpora and every configuration whose decision rests on a pack refinement, every frame the Rust gate admits SHALL also be admitted by the twin with the same entry (Rust admits are a subset of twin admits). The vendor corpus is covered by R9.19.

Tests: crates/rigpack-conformance/src/gate.rs, packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: A refined admit is a twin admit
- **WHEN** the gate of the `toyclone` or the `toypacket` pack admits a corpus frame whose decision rests on a pack refinement
- **THEN** the twin admits the same frame under the same configuration with the same entry

### Requirement: R9.15 Other decisions are exactly equal
For every other frame of the `toyclone` and `toypacket` corpora and every configuration, the decision and the admitting or deny entry SHALL be exactly equal. The vendor corpus is covered by R9.19.

Tests: crates/rigpack-conformance/src/gate.rs, packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/radio.rs, tools/tests/test_protocol_gate.py

#### Scenario: An unrefined decision is the twin's decision
- **WHEN** the gate of the `toyclone` or the `toypacket` pack checks a corpus frame whose decision does not rest on a pack refinement
- **THEN** its decision and its admitting or deny entry are exactly equal to the twin's

### Requirement: R9.16 Integration replay of the corpora
The integration tier of each pack SHALL replay the corpora of that pack against its Rust gate through the shared replay of `rigpack-conformance`: `toyclone` replays its corpus and its vendor corpus, and `toypacket` replays its corpus.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/radio.rs

#### Scenario: The toyclone tier replays its corpora
- **WHEN** the integration tier of the `toyclone` pack runs
- **THEN** it replays every case of `conformance/toyclone/gate/corpus.json` and of `conformance/toyclone/gate/vendor_corpus.json` against the Rust gate

#### Scenario: The toypacket tier replays its corpus
- **WHEN** the integration tier of the `toypacket` pack runs
- **THEN** it replays every case of `conformance/toypacket/gate/corpus.json` against the Rust gate

### Requirement: R9.17 Credential allowlist needs the per-run secret
The gate SHALL admit the compiled-in `credential_allowlist` (the unlock and re-lock frames) only when it is built with the per-run secret. A gate built without the secret SHALL admit none of these entries. See invariant 1 of [docs/SAFETY.md](../../../docs/SAFETY.md) and [ADR 0040](../../../docs/adr/0040-secret-unlock-registration-events-and-firmware-patch.md).

Tests: crates/rigpack-proto/src/tests/credential.rs, packs/toypacket/tests/integration/unlock.rs, tools/tests/test_protocol_gate.py

#### Scenario: A gate with the secret admits an unlock frame
- **WHEN** a gate of the `toypacket` pack is built with the per-run secret and checks a frame of its `credential_allowlist`
- **THEN** the gate admits the frame

#### Scenario: A gate without the secret refuses it
- **WHEN** a gate of the `toypacket` pack is built without the secret and checks the same frame
- **THEN** the gate refuses the frame

### Requirement: R9.18 A vendor control request comes from the vendor table
A USB vendor control request SHALL reach a device only as a gated vendor request from the compiled-in `vendor_control` table: an enabled entry whose paths hold the path SHALL match direction, request, value, index and length. See [SAFETY](../../../docs/SAFETY.md) invariant 1 and [ADR 0015](../../../docs/adr/0015-vendor-control-requests-and-packet-stream-adapter.md).

Tests: crates/rigpack-proto/src/tests/gate.rs, packs/toyclone/tests/integration/main.rs, tools/tests/test_protocol_gate.py

#### Scenario: A request that an entry matches is admitted
- **WHEN** a `toyclone` gate checks a vendor request whose direction, request, value, index and length match an enabled entry for the path
- **THEN** the gate creates the gated vendor request

#### Scenario: A request that no entry matches is refused
- **WHEN** a `toyclone` gate checks a vendor request that differs from every enabled entry for the path in one of these fields
- **THEN** the gate refuses it and nothing reaches the transport

### Requirement: R9.19 The vendor corpus is exactly equal
For every case of the `toyclone` vendor corpus, the decision of the Rust gate and its entry SHALL be exactly equal to the decision of the twin. The subset rule of R9.14 SHALL NOT apply to this corpus. See invariant 10 of [docs/SAFETY.md](../../../docs/SAFETY.md) and [ADR 0015](../../../docs/adr/0015-vendor-control-requests-and-packet-stream-adapter.md).

Tests: crates/rigpack-conformance/src/gate.rs, packs/toyclone/tests/integration/main.rs, tools/tests/test_protocol_gate.py

#### Scenario: A vendor decision is the twin's decision
- **WHEN** the Rust gate checks a case of `conformance/toyclone/gate/vendor_corpus.json`
- **THEN** its decision and its entry are exactly equal to those of the twin

### Requirement: R9.20 The checksum kind ones16
A binary layout with the checksum kind `ones16` SHALL match a frame only when the stored checksum is the 16-bit ones' complement of the sum of the 16-bit words of the span, read in the declared `byte_order`. A stored checksum byte inside the span counts as zero, an odd span gets one zero byte at its end, the carries are folded into 16 bits, and 0x0000 and 0xFFFF have no special case.

Tests: crates/rigpack-proto/src/tests/gate.rs, tools/tests/test_protocol_gate.py

#### Scenario: A ones16 checksum decides the match
- **WHEN** a made-up frame of a layout with a `ones16` checksum has a correct checksum, in big-endian or little-endian order, over a span of odd or even length
- **THEN** the frame matches the layout, and it does not match with one changed checksum byte, one changed span byte or the checksum stored in the other byte order

### Requirement: R9.21 The checksum kind inv_sum8_plus
A binary layout with the checksum kind `inv_sum8_plus` SHALL match a frame only when the stored byte is the 8-bit sum of the span, inverted, plus the declared `constant`, modulo 256. No byte of the span counts as zero. A frame SHALL NOT match a layout of either new kind when the span or the stored checksum (one byte, or two for `ones16`) does not lie inside the frame.

Tests: crates/rigpack-proto/src/tests/gate.rs, tools/tests/test_protocol_gate.py

#### Scenario: An inv_sum8_plus checksum decides the match
- **WHEN** a made-up frame of a layout with an `inv_sum8_plus` checksum has the byte (inverted sum plus the constant) modulo 256
- **THEN** the frame matches the layout, and it does not match with the plain sum8 byte, the byte of NOT(sum plus constant) or one changed span byte

#### Scenario: A span or checksum outside the frame does not match
- **WHEN** a frame is too short for the span or for the stored checksum of a layout of either new kind
- **THEN** the frame does not match and the gate refuses it

### Requirement: R9.22 Checksum kinds are loaded by schema version and admit nothing alone
The loader SHALL accept `ones16` and `inv_sum8_plus` only when the dictionary declares schema 1.2.0 or later, and SHALL refuse an unknown kind; both errors name the layout. A checksum kind only decides whether a frame matches a declared layout (G3): it admits no frame that no allowlist entry admits, and deny still wins.

Tests: crates/rigpack-proto/src/tests/gate.rs, crates/rigpack-proto/src/tests/request_write.rs

#### Scenario: A new kind needs schema 1.2.0 and an unknown kind is refused
- **WHEN** a dictionary declared at a schema version before 1.2.0 uses `ones16` or `inv_sum8_plus`, or a dictionary uses an unknown checksum kind
- **THEN** the dictionary does not load and the error names the layout

#### Scenario: A new kind admits nothing by itself
- **WHEN** a frame has a correct checksum of a new kind and no allowlist entry matches it, or a deny entry matches it too
- **THEN** the gate refuses the frame

### Requirement: R9.23 Other readers of a layout checksum
The request-write layout reader SHALL check the declared kind with the arithmetic of R9.20 and R9.21. The unlock fill and the operator values SHALL keep refusing a layout chain whose kind is not `sum8`, and the padded fixed framing SHALL keep `sum8` only.

Tests: crates/rigpack-proto/src/tests/request_write.rs, crates/rigpack-proto/src/tests/unlock.rs, crates/rigpack-proto/src/tests/operator_value.rs, crates/rigpack-proto/src/tests/fixed_padded.rs

#### Scenario: The request-write reader checks the declared kind
- **WHEN** a request-write layout has a new checksum kind and a frame has a correct checksum, or one wrong checksum byte
- **THEN** the reader reads the first frame and rejects the second

#### Scenario: The unlock fill and the padded framing keep sum8
- **WHEN** an unlock or operator-value layout chain has a checksum kind other than `sum8`, or a padded fixed framing names another kind
- **THEN** the dictionary does not load and the error names the kind

### Requirement: R9.24 The reference gate computes the checksum kinds
The reference gate SHALL compute the checksum kinds `sum8`, `ones16` and `inv_sum8_plus` with the arithmetic of R9.20 and R9.21 (`sum8` is the 8-bit sum of the span), and SHALL NOT check a new kind as `sum8`. It SHALL refuse a dictionary with an unknown kind or with a new kind under a schema version before 1.2.0.

Tests: tools/tests/test_protocol_gate.py

#### Scenario: The twin computes both new checksum kinds
- **WHEN** the reference gate checks made-up frames of a layout of kind `ones16` or `inv_sum8_plus`, good and with one wrong checksum byte, odd and even spans, both byte orders
- **THEN** it admits and refuses the same frames as the Rust gate

#### Scenario: The twin refuses a kind it does not know
- **WHEN** the reference gate loads a dictionary with an unknown checksum kind, or with a new kind declared at schema 1.1.0
- **THEN** it raises an error that names the layout
