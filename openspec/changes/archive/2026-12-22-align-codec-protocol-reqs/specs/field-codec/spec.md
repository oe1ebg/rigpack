## ADDED Requirements

### Requirement: R4.11 The half step
A numeric field with scale 0.5 SHALL decode to raw/2 and SHALL encode only multiples of one half. A scale that is neither an integer nor 0.5 SHALL not load.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: A half step
- **WHEN** the raw value -3 of an `s8` field with scale 0.5 is decoded
- **THEN** the value is -1.5 and it encodes back to the same byte

#### Scenario: Not a multiple of one half
- **WHEN** the value 1.25 is encoded in that field
- **THEN** the codec refuses it

### Requirement: R4.12 A zero-special value
A numeric field with a `zero_value` text SHALL decode raw 0 as that text and any other raw value as raw times scale, and SHALL encode the text back to 0. It SHALL refuse the number 0, another text and a value that is not a multiple of the scale.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: Raw zero is the text
- **WHEN** raw 0 is decoded in a field with `zero_value` "Off"
- **THEN** the value is "Off" and "Off" encodes back to 0

#### Scenario: The number 0 is refused
- **WHEN** the number 0 is encoded in that field
- **THEN** the codec refuses it

### Requirement: R4.13 An ASCII char map
An `ascii` field with a `char_map` SHALL decode each mapped byte as its character and encode that character back to the byte. A map entry whose value is not one character SHALL be a spec error.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: A mapped byte
- **WHEN** an `ascii` field with a `char_map` is decoded from a mapped byte
- **THEN** the value holds the mapped character and it encodes back to the byte

#### Scenario: A map value of two characters
- **WHEN** a `char_map` entry has a value of two characters
- **THEN** the codec returns a spec error

### Requirement: R4.14 Text that is not text stays hex
A text field whose bytes are not valid text of its encoding (ASCII, UTF-8 or UTF-16) SHALL decode to a `{"hex": ...}` value that encodes back to the same bytes. A hex value of the wrong length or with a non-hex character SHALL be refused.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: Invalid text round-trips
- **WHEN** a text field holds bytes that are not valid in its encoding
- **THEN** the value is a `hex` value and it encodes back to the same bytes

#### Scenario: A bad hex value
- **WHEN** a hex value of the wrong length or with a non-hex character is encoded
- **THEN** the codec refuses it
