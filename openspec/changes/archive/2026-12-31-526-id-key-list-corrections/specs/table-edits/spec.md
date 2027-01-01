## MODIFIED Requirements

### Requirement: R21.10 A format that gives an entry its number
A table with identity `id` SHALL declare exactly one of `id_field` and `id_key` (`key`, `min`, `max`), and the loader SHALL refuse an inconsistent `id_key` with an error that names the table and the property. For an `id_key` list the number of a new entry SHALL come from one source: `at` or `slot`, else the value under the key, else the number that the kit chooses (ADR 0059).

Tests: crates/rigpack-spec/src/tests.rs, packs/toypacket/src/tests.rs

#### Scenario: An add by its number
- **WHEN** a file holds the numbers 1, 2 and 5 and `channels_add` is called with `at` 4, or with the number 4 in the values
- **THEN** the bytes equal the expected file with the numbers 1, 2, 4 and 5, and the returned document holds the label that the format derives for 4

#### Scenario: An inconsistent id_key
- **WHEN** a table declares both `id_field` and `id_key`, neither, `id_key` with another identity, a `min` above `max`, a negative `min`, an empty key, a key with a dot, the key `index`, the doc_key of a field of the record, a `capacity`, or a fields file below schema 1.5.0
- **THEN** the loader refuses the spec with an error that names the table and the property

#### Scenario: An id_key equal to a key of an inline sub-record
- **WHEN** the record of an `id_key` table holds a sub-record without a doc_key of its own, at any depth of such inlining, and a field of it has the doc_key that the `id_key` names
- **THEN** the loader refuses the spec with an error that names the table, the key and the field, and a sub-record with its own doc_key that holds such a field still loads
