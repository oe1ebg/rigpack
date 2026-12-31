## ADDED Requirements

### Requirement: R21.10 A format that gives an entry its number
A table with identity `id` SHALL declare exactly one of `id_field` and `id_key` (`key`, `min`, `max`), and the loader SHALL refuse an inconsistent `id_key` with an error that names the table and the property. For an `id_key` list the number of a new entry SHALL come from one source: `at` or `slot`, else the value under the key, else the number that the kit chooses (ADR 0059).

Tests: crates/rigpack-spec/src/tests.rs, packs/toypacket/src/tests.rs

#### Scenario: An add by its number
- **WHEN** a file holds the numbers 1, 2 and 5 and `channels_add` is called with `at` 4, or with the number 4 in the values
- **THEN** the bytes equal the expected file with the numbers 1, 2, 4 and 5, and the returned document holds the label that the format derives for 4

#### Scenario: An inconsistent id_key
- **WHEN** a table declares both `id_field` and `id_key`, neither, `id_key` with another identity, a `min` above `max`, a negative `min`, an empty key, a key with a dot, the key `index`, the doc_key of a field of the record, a `capacity`, or a fields file below schema 1.5.0
- **THEN** the loader refuses the spec with an error that names the table and the property

### Requirement: R21.11 A number is free in the range
A number SHALL be free when it is in the range and not in use. An explicit number SHALL need only this, else the call SHALL be a request error that names the list, the number and the range. The kit SHALL choose the smallest free number that is no `none` value of a reference, else the add gives `table-full`. A value under the key that is no integer, or differs from `at` or `slot`, SHALL be a request error.

Tests: crates/rigpack-codec/src/edit_limits_tests.rs, packs/toypacket/src/tests.rs

#### Scenario: A number that is not free
- **WHEN** the number is 0, 7 or 5 (in use), is a text, null or 4.5, or differs from the number of `at`
- **THEN** the call is a request error and no bytes are built

#### Scenario: A full list
- **WHEN** a list holds all numbers of its range and an add has no number
- **THEN** the add gives `table-full`, and an add with a number in use is a request error

#### Scenario: A none value of a reference
- **WHEN** the range is 0 to 2, a reference has the `none` value 0, and 1 and 2 are in use
- **THEN** an add without a number gives `table-full` and an add of 0 is applied

### Requirement: R21.12 An id_key list keeps its numbers
A move SHALL be a request error on an `id_key` list, a delete SHALL keep the other numbers, and an entry with a number outside the range SHALL be no used place. After an add, a duplicate or a `channels_set` that creates an entry, the returned document SHALL equal the document of the returned file. `slot` SHALL be the number and the capacity the size of the range.

Tests: packs/toypacket/src/tests.rs, packs/toypacket/tests/integration/main.rs

#### Scenario: Move and delete
- **WHEN** `channels_move` or `Edit::Move` is called, and a delete of 2 is made on the numbers 1, 2 and 5
- **THEN** the move is a request error, and the delete leaves 1 and 5 and a setting that names 5 still holds 5

## MODIFIED Requirements

### Requirement: R21.9 The capacity of a list comes from its own place
The capacity of a position or id list SHALL come from its own place only. When the table path selects no place, a remaining place SHALL be the own place only when no other table names the record, also when the places have the same count. A table without an own place SHALL have no capacity from the file, and a declared `capacity` SHALL be its limit (ADR 0059, which replaces a sentence of ADR 0057).

Tests: crates/rigpack-codec/src/edit_limits_tests.rs

#### Scenario: A second region does not limit the list
- **WHEN** a second region of the layout stores the record of a list with a count of 1 and the table path selects neither region
- **THEN** the list has no capacity from the file, `channels_get` reports none and an add to a list with room is applied

#### Scenario: A declared capacity on such a list
- **WHEN** the pack declares `capacity` on a list whose own place is not known, and an entry is added to a full list
- **THEN** the spec loads and the add is refused with the finding `table-full`

#### Scenario: A declared capacity on a list with its own place
- **WHEN** the pack declares `capacity` on a list with one counted place, or on a list whose path selects its counted place
- **THEN** the loader refuses the spec

#### Scenario: Two tables name one record
- **WHEN** two tables name the record `mini.row`, the table path selects no place, and the places have the counts 4 and 1 or the same count
- **THEN** neither table has a capacity from the file, `channels_get` reports none, an add to three rows is applied, and an add that does not fit gives an error and no bytes

#### Scenario: A path selects the place
- **WHEN** a counted field of the record at the path of the second table selects the place with the count 1
- **THEN** the second table keeps its limit of 1 and the first table has no capacity from the file

### Requirement: R21.7 A setting is named by its path below settings
A setting SHALL be named by its path below `settings`: `settings.<path>` and `<path>` of a field of a settings record name one setting. A record SHALL be a settings record unless a table, a counted region or a field with a doc_key holds it, or it is inline in one of these; the loader SHALL compute this once (ADR 0057).

Tests: crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-codec/src/edit_limits_tests.rs, crates/rigpack-spec/src/tests.rs

#### Scenario: Both spellings
- **WHEN** a setting has the doc_key `settings.level` and the document holds it below `settings`
- **THEN** `settings_get` lists it as `level` and `settings_set` of `level` gives the same bytes as for the doc_key `level`

#### Scenario: A tagged reference with a prefixed tag field
- **WHEN** a reference of the setting `level` is tagged by a field with the doc_key `settings.mode`, and `level` is set to an entry that is not live
- **THEN** the edit is refused with `dangling-reference` and no bytes are built, as with the doc_keys `level` and `mode`

#### Scenario: A tag field named by its setting name
- **WHEN** the tag field of a reference of a setting has the doc_key `settings.mode` or `mode`
- **THEN** `settings_get` gives the same references and a change of the tag alone gives the same refusal text

#### Scenario: A field of a settings record wins a name
- **WHEN** two fields give one setting name
- **THEN** the field of a record named settings wins, else the first field

#### Scenario: A table row with prefixed doc_keys
- **WHEN** the doc_keys of a table record start with `settings.` and a condition locks one of its fields
- **THEN** `channels_set` of the locked field is refused with `field-not-editable`, a declared side effect of a row field fires, and the loader refuses a reference at `rows.*.settings.freq` whose field has the doc_key `settings.freq`, as before

#### Scenario: A record that a field with a doc_key holds
- **WHEN** a table row holds a list of member records, each with a reference field `to` and a tag field with the doc_key `settings.kind` (or `kind`), a set of `to` to an entry that is not live is made, and an entry that a member names is deleted
- **THEN** both are refused with `dangling-reference`, because the member record is not a settings record
