# table-edits Specification

## Purpose

Table edits change the entries of a table in a document and keep the rest of the document consistent. The dictionary describes the tables, the references, the sort rules and the derived values; the kit code knows no radio.

## Requirements

### Requirement: R21.1 The edit kinds
The kit SHALL offer these edit kinds for a table that the dictionary describes: add, delete, move (reorder), duplicate, set and set-many. Set-many SHALL apply every item or none. See [ARCHITECTURE](../../../docs/ARCHITECTURE.md).

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: Add
- **WHEN** an entry is added at position 0 of a table
- **THEN** the entry is first and the later entries move one place down

#### Scenario: Delete
- **WHEN** an entry is deleted
- **THEN** the table has one entry less and the file builds

#### Scenario: Move
- **WHEN** an entry is moved to another place
- **THEN** the entries are in the new order and the secrets stay with their entries

#### Scenario: Duplicate
- **WHEN** an entry is duplicated
- **THEN** the table has a new entry with the values of the source and the request is validated like an add

#### Scenario: Set-many applies all or none
- **WHEN** a set-many has one item that is refused
- **THEN** no item is applied and the input bytes stay unchanged

### Requirement: R21.2 References are renumbered
Every reference to an entry of a table SHALL be renumbered, or SHALL follow the delete policy that the dictionary declares for it, when an edit changes that entry. The policies are `refuse`, `clear`, `drop`, `gap` and `fallback` (ADR 0016, ADR 0046). A delete that clears a reference by its policy SHALL NOT be refused.

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: Add renumbers a reference
- **WHEN** an entry is added before the entry that a setting names
- **THEN** the setting names the same entry at its new number

#### Scenario: Move follows
- **WHEN** an entry that a setting names is moved
- **THEN** the setting follows the entry

#### Scenario: Delete clears
- **WHEN** an entry that a setting names is deleted and the policy is `clear`
- **THEN** the setting takes the none value and the delete is not refused

#### Scenario: Delete is refused by policy
- **WHEN** an entry is deleted while a reference with the policy `refuse` names it
- **THEN** the delete is refused

#### Scenario: Delete takes the fallback
- **WHEN** an entry that a reference names is deleted and the policy is `fallback`
- **THEN** the reference takes the fallback member, renumbered

### Requirement: R21.3 Derived values are recomputed
Derived values SHALL be recomputed after an edit, as the derived-field rules of the dictionary describe.

Tests: crates/rigpack-codec/src/edit_tests.rs

#### Scenario: A derived count
- **WHEN** an entry is added to a table that has a derived count
- **THEN** the count grows by one

### Requirement: R21.4 Sort rules decide the place
An add to a table that has a sort rule SHALL put the entry in the place that the rule gives.

Tests: crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: An id list sorted by id
- **WHEN** an entry is added to an id list that is sorted by id
- **THEN** the entry takes the next free id and its sorted place

### Requirement: R21.5 Edits equal the expected fixture
For each edit kind, a toy fixture edited through the API SHALL equal the expected fixture byte for byte.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/main.rs, crates/rigpack-conformance/tests/integration/main.rs

#### Scenario: Replay of the edit cases
- **WHEN** each case of `conformance/toyclone/edits/` is applied to its input image
- **THEN** the result equals the expected image byte for byte

#### Scenario: An empty edit list
- **WHEN** an empty list of edits is applied to a fixture
- **THEN** the fixture comes back unchanged

### Requirement: R21.6 A refused edit gives a finding
An edit SHALL be refused with a finding, and no bytes SHALL be built, when a set of a reference names no live entry (`dangling-reference`) or no eligible target (`ineligible-target`), or when a list limit fails (`table-full`, `min-live`, `min-members`) (ADR 0016, ADR 0046, ADR 0057).

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: A setting names no live entry
- **WHEN** a setting is set to the number of an entry that is not live
- **THEN** the edit is refused with the finding `dangling-reference` that has an offset and a region

#### Scenario: A delete below the minimum
- **WHEN** a delete would leave fewer live entries than the table needs
- **THEN** the edit is refused with the finding `min-live` and the input bytes stay unchanged

#### Scenario: An add at capacity
- **WHEN** an entry is added to a table that has no free slot
- **THEN** the edit is refused with the finding `table-full`

#### Scenario: A list that does not fit
- **WHEN** an entry is added to a full list that has no known capacity
- **THEN** the edit returns an error and builds no bytes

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

### Requirement: R21.8 A grouped setting follows the rules of settings
A grouped setting (path `settings.<group>.<name>`) SHALL be read and set by `<group>.<name>` and follow the rules of other settings, with the prefix `settings.` once in a path. A prefixed setting SHALL follow the rules of the bare doc_key. The stale tail of a counted list SHALL be found by the last segment of the list path (ADR 0057).

Tests: crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-spec/src/tests.rs

#### Scenario: A grouped reference
- **WHEN** a grouped setting with a reference is set to an entry that is not live
- **THEN** the edit is refused with `dangling-reference` and the finding path is `settings.<group>.<name>`

#### Scenario: A grouped read-only setting
- **WHEN** a grouped setting that a derived rule fills is set
- **THEN** the call is refused as read-only

#### Scenario: A prefixed member list
- **WHEN** `settings.refs` is a list of member records with the reference path `settings.refs.*.to`, and a set gives a member whose target is not live
- **THEN** the edit is refused with `dangling-reference`, as with the doc_key `refs`

#### Scenario: The stale tail of a counted list
- **WHEN** a counted list with `count_from`, two live elements and one stale byte is set, or an element is dropped by a delete, for the doc_keys `refs`, `settings.refs`, `audio.refs` and `settings.audio.refs`
- **THEN** the edit gives the same bytes for each doc_key and is not refused because the edited document does not build

#### Scenario: A delete clears a prefixed setting reference
- **WHEN** a delete clears the prefixed setting `level` (`on_delete: clear`) and the effect "level 9 sets mode b" is declared
- **THEN** the document has level 9 and mode b below `settings`, and the applied effects name the target as with bare doc_keys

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

### Requirement: R21.13 An add fills the defaults of inline sub-records
When an entry is added to a list whose record holds inline sub-records (at any depth), the add SHALL give each doc_key field of those sub-records its default if the entry holds no value at that key, and a dotted key SHALL be read as a nested key. A field without a default SHALL be refused with the request error that the entry needs a value, and no bytes SHALL be built. A duplicate SHALL keep the values of its source entry.

Tests: crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: An add to a list with an inline sub-record
- **WHEN** `channels_add` gives a value for one field of the record and the record holds an inline sub-record, with another one inside it, whose fields have defaults
- **THEN** the bytes hold the given value and the defaults of the sub-record fields, and `changed` names the defaulted keys

#### Scenario: A sub-record field without a default
- **WHEN** a sub-record field has no default and the entry holds no value for it
- **THEN** the call is a request error "<doc_key>: the entry needs a value" and no bytes are built

#### Scenario: A duplicate
- **WHEN** an entry holds non-default values in a sub-record and is duplicated
- **THEN** the copy holds the values of the source
