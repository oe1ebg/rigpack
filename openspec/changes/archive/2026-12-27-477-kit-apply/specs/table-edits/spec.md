## ADDED Requirements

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
