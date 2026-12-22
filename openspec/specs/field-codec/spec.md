# field-codec Specification

## Purpose

The field codec decodes and encodes records from a field dictionary. It turns bytes into document values and back, with no copy of any radio table in its code.

## Requirements

### Requirement: R4.1 Decode and encode records
The `rigpack-codec` crate SHALL decode and encode records from a field dictionary, in both directions.

Tests: crates/rigpack-codec/src/format/walker_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: A header decodes and encodes by document key
- **WHEN** a record with a header is decoded and then encoded
- **THEN** the values appear under the document keys of the dictionary and the encoded bytes equal the input

#### Scenario: A short record is a parse error
- **WHEN** a record has fewer bytes than its fields need
- **THEN** the codec returns an error with an offset and a region name

### Requirement: R4.2 Integer types
The codec SHALL decode and encode integers of 8 to 64 bits, signed and unsigned, in both byte orders.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: Both orders
- **WHEN** the bytes `01 02` are decoded as `u16be` and the bytes `02 01` as `u16le`
- **THEN** both give 258 and both encode back to their bytes

#### Scenario: A signed value
- **WHEN** the bytes `FF FE` are decoded as `s16be`
- **THEN** the value is -2 and it encodes back to `FF FE`

#### Scenario: A value out of range
- **WHEN** a value that does not fit the width of a `u8` field is encoded
- **THEN** the codec refuses it

### Requirement: R4.3 Bits, flags, enums and bitmaps
The codec SHALL decode and encode bits and flags, enums with a raw-number fallback, and bitmaps.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: A known enum value
- **WHEN** the byte `02` is decoded with an enum that names 2 as "USB"
- **THEN** the value is "USB" and "USB" encodes back to `02`

#### Scenario: An unknown enum value
- **WHEN** the byte `09` is decoded with an enum that has no entry for 9
- **THEN** the value is the raw number 9 and 9 encodes back to `09`

#### Scenario: A bitmap
- **WHEN** a bitmap byte has bits 0 and 3 set
- **THEN** the value lists those bits and encodes back to the same byte

### Requirement: R4.4 BCD
The codec SHALL decode and encode BCD in both byte orders.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: BCD in both orders
- **WHEN** the bytes `12 34` are decoded as `bcd_be`
- **THEN** the value is 1234 and it encodes back to `12 34`

#### Scenario: A nibble above 9
- **WHEN** a BCD field holds a nibble above 9
- **THEN** the codec keeps the bytes as a raw hex value

### Requirement: R4.5 Scale and offset
The codec SHALL apply a scale and an offset to a numeric field on decode and remove them on encode. The offset is the `bias` key of the dictionary.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: Scale and offset
- **WHEN** a `u16be` field with scale 10 and offset 5 is decoded from `00 96`
- **THEN** the value is 1505 and 1505 encodes back to `00 96`

#### Scenario: A value that is not a multiple of the scale
- **WHEN** the value 1500 is encoded in that field
- **THEN** the codec refuses it and says it is not a multiple of 10

### Requirement: R4.6 Fixed-width text
The codec SHALL decode and encode fixed-width text in ASCII, UTF-8, UTF-16LE and UTF-16BE, with a configured padding byte.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: Padded ASCII
- **WHEN** a 6-byte `ascii` field with padding `0x20` is decoded from the bytes of "A B" and three spaces
- **THEN** the value is "A B" and it encodes back to the same 6 bytes

#### Scenario: Text longer than the field
- **WHEN** a text is longer than its field
- **THEN** the codec refuses it and never cuts it

### Requirement: R4.7 Structs, counted arrays, unions and layout variants
The codec SHALL decode and encode structs, counted arrays, unions and layout variants per model.

Tests: crates/rigpack-codec/src/format/walker_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: A counted array
- **WHEN** a field with count 2 is decoded from two elements
- **THEN** the value is an array of two values

#### Scenario: A union follows its tag
- **WHEN** a union record is decoded
- **THEN** the codec decodes the record that the tag selects, and an unknown tag round-trips

#### Scenario: A layout variant
- **WHEN** a `toyclone` file uses layout B
- **THEN** the document has the extra fields of layout B and the file builds back byte for byte

### Requirement: R4.8 Pack-registered field types
Packs SHALL register extra field types through a trait, and a pack-registered type SHALL round-trip. See [PACKS](../../../docs/PACKS.md).

Tests: crates/rigpack-codec/src/format/walker_tests.rs, crates/rigpack-codec/src/pack_tests.rs

#### Scenario: A registered type round-trips
- **WHEN** a field of the registered type `demo_tone` is decoded from the byte `07`
- **THEN** the value is "T07" and it encodes back to `07`

#### Scenario: An unregistered type
- **WHEN** a field names a type that no pack registers
- **THEN** the codec returns a spec error

### Requirement: R4.9 Record sizes fixed or supplied at run time
Record sizes and regions SHALL be either fixed in the spec or supplied by the pack at run time. A record with a run-time size SHALL decode only the fields that fit.

Tests: crates/rigpack-codec/src/format/walker_tests.rs, crates/rigpack-codec/src/check/accounting_tests.rs

#### Scenario: A run-time record size
- **WHEN** a pack supplies a record size that is smaller than the spec record
- **THEN** the codec decodes only the fields that fit in that size

#### Scenario: Encoding a run-time record
- **WHEN** a record with a run-time size is encoded
- **THEN** the codec writes only the fields that fit

### Requirement: R4.10 Encode after decode is identity
For every field type, `encode(decode(x))` SHALL equal `x`.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: Random bytes for every type
- **WHEN** pseudo-random bytes are decoded and encoded again for each field type
- **THEN** the encoded bytes equal the input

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
