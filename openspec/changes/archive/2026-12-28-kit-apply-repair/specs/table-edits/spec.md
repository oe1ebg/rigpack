## MODIFIED Requirements

### Requirement: R21.1 The edit kinds
The kit SHALL offer these edit kinds for a table that the dictionary describes: add, delete, move (reorder), duplicate, set and set-many. Set-many SHALL apply every item or none. A delete or a move SHALL keep each secret with its entry. See [ARCHITECTURE](../../../docs/ARCHITECTURE.md).

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-codec/src/apply_secret_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: Add
- **WHEN** an entry is added at position 0 of a table
- **THEN** the entry is first and the later entries move one place down

#### Scenario: Delete
- **WHEN** an entry is deleted
- **THEN** the table has one entry less and the file builds

#### Scenario: A delete keeps the secrets with their entries
- **WHEN** an entry is deleted from a table with a secret field and the later entries shift
- **THEN** each remaining entry keeps its own secret, and none gets the secret of another entry
- **NOTE** The engine tracks the origin of each entry. `channels_delete` of the tag v0.2.0 restored secrets by path, so a secret could go to another entry. The property test in `crates/rigpack-codec/src/apply_secret_tests.rs` covers tables by position.

#### Scenario: Move
- **WHEN** an entry is moved to another place
- **THEN** the entries are in the new order and the secrets stay with their entries

#### Scenario: Duplicate
- **WHEN** an entry is duplicated
- **THEN** the table has a new entry with the values of the source and the request is validated like an add

#### Scenario: Set-many applies all or none
- **WHEN** a set-many has one item that is refused
- **THEN** no item is applied and the input bytes stay unchanged

### Requirement: R21.6 A refused edit gives a finding
An edit SHALL be refused with a finding, and no bytes SHALL be built, when a set of a reference names no live entry (`dangling-reference`) or no eligible target (`ineligible-target`), or when a list limit fails (`table-full`, `min-live`, `min-members`) (ADR 0016, ADR 0046). An added entry SHALL be validated like a set.

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-codec/src/edit_limits_tests.rs, crates/rigpack-codec/src/apply_tests.rs

#### Scenario: A setting names no live entry
- **WHEN** a setting is set to the number of an entry that is not live
- **THEN** the edit is refused with the finding `dangling-reference` that has an offset and a region

#### Scenario: A delete below the minimum
- **WHEN** a delete would leave fewer live entries than the table needs
- **THEN** the edit is refused with the finding `min-live` and the input bytes stay unchanged

#### Scenario: An add at capacity
- **WHEN** an entry is added to a table that has no free slot
- **THEN** the edit is refused with the finding `table-full`

#### Scenario: An added entry is validated like a set
- **WHEN** an added entry has a field outside its range or choices (also a field of a member record), an unknown key, or a field that a condition locks and that holds another value than the default
- **THEN** the add is refused; conditions are judged on the result entry, and a locked value equal to the default is accepted

#### Scenario: A member list below its minimum
- **WHEN** an added entry has a member list below its minimum, or `index.slots` below its minimum
- **THEN** the add is refused; the kit never fills a member list with a fallback member

### Requirement: R21.7 A batch is checked against its result
The edit core SHALL accept a batch of edits and check reference validity, eligibility, delete policies and list limits (capacity, `min_live`) against the result of the whole batch, not after each edit. It SHALL judge each base entry at its result place (the origin map). A delete policy SHALL NOT change a reference value that the batch names.

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/apply_tests.rs, packs/toypacket/tests/integration/apply.rs

#### Scenario: A reference to an entry of the same batch
- **WHEN** a batch sets a reference to an entry that a later add in the same batch creates
- **THEN** the batch is accepted

#### Scenario: A delete whose referrer the batch changes
- **WHEN** a batch deletes an entry and points its only referrer elsewhere
- **THEN** the batch is accepted

#### Scenario: A delete together with its only referrer
- **WHEN** a batch deletes a target together with its only referrer
- **THEN** the batch is accepted

#### Scenario: A delete whose referrer the batch leaves
- **WHEN** a batch deletes an entry that a referrer names and the batch does not change the referrer
- **THEN** the delete follows the `on_delete` policy of the reference

#### Scenario: A named reference is never changed by a policy
- **WHEN** a batch names a reference value, and the entry that it names is missing from the result
- **THEN** the batch is refused with `dangling-reference` and no bytes are built; delete policies apply only to referrers that the batch does not name
- **NOTE** Conformance case `conformance/toypacket/apply/t07b_named_reference_to_a_deleted_entry`.

#### Scenario: References inside added entries
- **WHEN** a batch adds an entry whose reference names no entry of the result
- **THEN** the batch is refused with the finding of R21.6

#### Scenario: A bad result is refused
- **WHEN** the result of a batch has a dangling reference or a table below `min_live`
- **THEN** the batch is refused with the finding of R21.6 and no bytes are built
