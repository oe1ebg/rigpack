## MODIFIED Requirements

### Requirement: R9.5 Literal, portable regex and structured match
The match kinds SHALL be: literal, portable regex, and a structured matcher (fields of a frame layout: command, address range, length bounds). See [ADR 0012](../../../docs/adr/0012-gate-matcher-model-and-image-write-policy.md).

A binary layout's checksum SHALL be checked by its declared kind. `sum8` is the 8-bit sum of the span. `ones16` is the 16-bit ones' complement of the sum of the 16-bit words of the span, read in the declared `byte_order`: a stored checksum byte that lies inside the span counts as zero, an odd span gets one zero byte at its end, the carries are folded into 16 bits, and 0x0000 and 0xFFFF have no special case. `inv_sum8_plus` is the 8-bit sum of the span, inverted, plus the declared `constant`, modulo 256: no byte of the span counts as zero. A frame SHALL NOT match a layout when the span or the stored checksum (one byte, or two for `ones16`) does not lie inside the frame. The loader SHALL accept `ones16` and `inv_sum8_plus` only when the dictionary declares schema 1.2.0 or later, and SHALL refuse an unknown kind; both errors name the layout. The checksum kinds only decide whether a frame matches a declared layout (G3): they admit no frame that no allowlist entry admits, and deny still wins. The request-write layout reader checks the declared kind with the same arithmetic. The unlock fill and the operator values keep refusing a layout chain whose kind is not `sum8`, and the padded fixed framing keeps `sum8` only.

Tests: crates/rigpack-proto/src/tests/gate.rs, crates/rigpack-proto/src/tests/request_write.rs, crates/rigpack-proto/src/tests/unlock.rs, crates/rigpack-proto/src/tests/operator_value.rs, crates/rigpack-proto/src/tests/fixed_padded.rs, tools/tests/test_protocol_gate.py

#### Scenario: Each match kind admits
- **WHEN** the `toyclone` gate checks a frame that an entry of each match kind (literal, portable regex, structured) matches
- **THEN** the gate admits the frame with that entry

#### Scenario: A regex outside the portable subset is refused
- **WHEN** a protocol dictionary has an entry with a regex outside the portable subset
- **THEN** the dictionary does not load and the error names the entry

#### Scenario: A ones16 checksum decides the match
- **WHEN** a made-up frame of a layout with a `ones16` checksum has a correct checksum, in big-endian or little-endian order, over a span of odd or even length
- **THEN** the frame matches the layout, and it does not match with one changed checksum byte, one changed span byte or the checksum stored in the other byte order

#### Scenario: An inv_sum8_plus checksum decides the match
- **WHEN** a made-up frame of a layout with an `inv_sum8_plus` checksum has the byte (inverted sum plus the constant) modulo 256
- **THEN** the frame matches the layout, and it does not match with the plain sum8 byte, the byte of NOT(sum plus constant) or one changed span byte

#### Scenario: A span or checksum outside the frame does not match
- **WHEN** a frame is too short for the span or for the stored checksum of a layout of either new kind
- **THEN** the frame does not match and the gate refuses it

#### Scenario: A new kind needs schema 1.2.0 and an unknown kind is refused
- **WHEN** a dictionary declared at a schema version before 1.2.0 uses `ones16` or `inv_sum8_plus`, or a dictionary uses an unknown checksum kind
- **THEN** the dictionary does not load and the error names the layout

#### Scenario: A new kind admits nothing by itself
- **WHEN** a frame has a correct checksum of a new kind and no allowlist entry matches it, or a deny entry matches it too
- **THEN** the gate refuses the frame

#### Scenario: The request-write reader checks the declared kind
- **WHEN** a request-write layout has a new checksum kind and a frame has a correct checksum, or one wrong checksum byte
- **THEN** the reader reads the first frame and rejects the second

#### Scenario: The unlock fill and the padded framing keep sum8
- **WHEN** an unlock or operator-value layout chain has a checksum kind other than `sum8`, or a padded fixed framing names another kind
- **THEN** the dictionary does not load and the error names the kind

### Requirement: R9.10 Reference gate driven only by the dictionary
A repo-internal Python reference gate in `tools/` SHALL be driven only by the protocol dictionary of a synthetic pack: its allow, write, deny and opt-in lists, its layouts, its image policy, its `vendor_control` table, its `request_framing` and its credential section. It SHALL implement no pack refinement. It SHALL compute the checksum kinds `sum8`, `ones16` and `inv_sum8_plus` with the arithmetic of R9.5, SHALL NOT check a new kind as `sum8`, and SHALL refuse a dictionary with an unknown kind or with a new kind under a schema version before 1.2.0.

Tests: tools/tests/test_protocol_gate.py

#### Scenario: The twin decides from the toyclone dictionary
- **WHEN** the reference gate `tools/protocol_gate.py` loads the protocol dictionary of the `toyclone` pack and checks a frame
- **THEN** it decides from that dictionary alone

#### Scenario: The twin computes both new checksum kinds
- **WHEN** the reference gate checks made-up frames of a layout of kind `ones16` or `inv_sum8_plus`, good and with one wrong checksum byte, odd and even spans, both byte orders
- **THEN** it admits and refuses the same frames as the Rust gate

#### Scenario: The twin refuses a kind it does not know
- **WHEN** the reference gate loads a dictionary with an unknown checksum kind, or with a new kind declared at schema 1.1.0
- **THEN** it raises an error that names the layout
