# table-edits Specification

## Purpose

Table edits change the entries of a table in a document and keep the rest of the document consistent. The dictionary describes the tables, the references, the sort rules and the derived values; the kit code knows no radio.

## Requirements

### Requirement: R21.1 Add, delete and reorder entries
The kit SHALL add, delete and reorder (move) entries of a table that the dictionary describes. See [ARCHITECTURE](../../../docs/ARCHITECTURE.md).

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

### Requirement: R21.2 References are renumbered
Every reference to an entry of a table SHALL be renumbered, or follow the delete policy of the dictionary, when an edit changes that entry.

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: Add renumbers a reference
- **WHEN** an entry is added before the entry that a setting names
- **THEN** the setting names the same entry at its new number

#### Scenario: Move follows
- **WHEN** an entry that a setting names is moved
- **THEN** the setting follows the entry

#### Scenario: Delete clears
- **WHEN** an entry that a setting names is deleted
- **THEN** the setting takes the value that the delete policy of the dictionary gives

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

### Requirement: R21.6 A dangling reference is refused
An edit that would leave a reference that dangles SHALL be refused with a finding, and no bytes are built.

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: A setting names no live entry
- **WHEN** a setting is set to the number of an entry that is not live
- **THEN** the edit is refused with the finding `dangling-reference` that has an offset and a region

#### Scenario: A delete below the minimum
- **WHEN** a delete would leave fewer live entries than the table needs
- **THEN** the edit is refused with the finding `min-live` and the input bytes stay unchanged
