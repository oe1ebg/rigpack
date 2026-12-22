## RENAMED Requirements

- FROM: `### Requirement: R21.1 Add, delete and reorder entries`
- TO: `### Requirement: R21.1 The edit kinds`
- FROM: `### Requirement: R21.6 A dangling reference is refused`
- TO: `### Requirement: R21.6 A refused edit gives a finding`

## MODIFIED Requirements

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
