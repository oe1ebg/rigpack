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

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-codec/src/edit_limits_tests.rs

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
An edit SHALL be refused with a finding, and no bytes SHALL be built, when a set of a reference names no live entry (`dangling-reference`) or no eligible target (`ineligible-target`), or when a list limit fails (`table-full`, `min-live`, `min-members`) (ADR 0016, ADR 0046).

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-codec/src/edit_limits_tests.rs

#### Scenario: A setting names no live entry
- **WHEN** a setting is set to the number of an entry that is not live
- **THEN** the edit is refused with the finding `dangling-reference` that has an offset and a region

#### Scenario: A delete below the minimum
- **WHEN** a delete would leave fewer live entries than the table needs
- **THEN** the edit is refused with the finding `min-live` and the input bytes stay unchanged

#### Scenario: An add at capacity
- **WHEN** an entry is added to a table that has no free slot
- **THEN** the edit is refused with the finding `table-full`

### Requirement: R21.7 A batch is checked against its result
The edit core SHALL accept a batch of edits and check reference validity, eligibility, delete policies and list limits (capacity, `min_live`) against the result of the whole batch, not after each edit. A single edit SHALL behave as before.

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_limits_tests.rs, crates/rigpack-codec/src/apply_tests.rs, crates/rigpack-conformance/src/apply.rs

#### Scenario: A reference to an entry of the same batch
- **WHEN** a batch sets a reference to an entry that a later add in the same batch creates
- **THEN** the batch is accepted

#### Scenario: A delete whose referrer the batch changes
- **WHEN** a batch deletes an entry and points its only referrer elsewhere
- **THEN** the batch is accepted

#### Scenario: A delete whose referrer the batch leaves
- **WHEN** a batch deletes an entry that a referrer names and the batch does not change the referrer
- **THEN** the delete follows the `on_delete` policy of the reference

#### Scenario: A bad result is refused
- **WHEN** the result of a batch has a dangling reference or a table below `min_live`
- **THEN** the batch is refused with the finding of R21.6 and no bytes are built

### Requirement: R21.8 Apply changes tables only through add, delete and set
Apply SHALL change the entries of a table only through the edit kinds add, delete and set, and SHALL NOT use move, so that R21.2 and R21.3 hold for its result.

Tests: crates/rigpack-codec/src/apply_tests.rs, crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-conformance/src/apply.rs

#### Scenario: A delete follows the policy
- **WHEN** a configuration omits a live entry that a reference names
- **THEN** the entry is deleted and the reference follows its delete policy

#### Scenario: A set keeps undecoded bits
- **WHEN** a configuration changes a field of an entry that the base has
- **THEN** the undecoded bits of that entry stay byte-identical

#### Scenario: The set edit is not in a shell
- **WHEN** the binding dictionary and the shell entries are listed
- **THEN** none of them names the set edit kind of the edit core
