## MODIFIED Requirements

### Requirement: R5.10 Apply a configuration over a base image
`Kit::apply(base, config, options)` SHALL return the built bytes with notes, or a refusal with no bytes, changing the base only through the edit kinds add, delete and set in one transaction (ADR 0053). Apply SHALL NOT run declared effects and SHALL refuse every edit it would drop. See [PACKS](../../../docs/PACKS.md).

Tests: crates/rigpack-codec/src/apply_tests.rs, crates/rigpack-codec/src/apply_secret_tests.rs, packs/toyclone/tests/integration/apply.rs

#### Scenario: The envelope must match the base
- **WHEN** a configuration lacks the pack, the model or the layout, or names another one than the base
- **THEN** apply is refused with no bytes
- **NOTE** More tests: `crates/rigpack-codec/src/edit_tests.rs` and `packs/toypacket/tests/integration/apply.rs`.

#### Scenario: The model is named wherever the base names it
- **WHEN** the base names the model in a header record and the configuration leaves that field out
- **THEN** apply is refused and the error names the key

#### Scenario: A firmware difference is a note
- **WHEN** the firmware of the configuration differs from that of the base
- **THEN** apply gives a note and no refusal

#### Scenario: A field that is not set
- **WHEN** a configuration changes a header magic, a record size of a directory entry, an image header magic, a link, or a secret in clear in a structure header
- **THEN** apply is refused, the error names the key, and no bytes are built

#### Scenario: A field that holds the base value
- **WHEN** such a field holds the base value or its key is absent
- **THEN** it has no effect

#### Scenario: A decoded region outside a table
- **WHEN** a configuration changes a settings value, a banner value, or a zone value in a sealed or container file
- **THEN** the value is set and an absent key keeps the base value

#### Scenario: A table is complete
- **WHEN** a configuration lists the entries of a table
- **THEN** an entry that the base has is set in place, an entry that the base lacks is added, and a base entry that the configuration does not name is deleted

#### Scenario: A new entry lacks a field key
- **WHEN** an entry that the base lacks has no key for a field
- **THEN** apply is refused and the error names the key

#### Scenario: A stale slot stays
- **WHEN** apply deletes a slot of a slot table
- **THEN** the slot is no longer live and its record bytes stay

#### Scenario: A liveness list is refused
- **WHEN** a configuration holds the liveness list of a table (the form of an older export)
- **THEN** apply is refused and the error asks for a fresh export
- **NOTE** Conformance case `conformance/toyclone/apply/07f2_liveness_list_refused`.

#### Scenario: A list outside a table
- **WHEN** a counted list outside a table has another length, or a list of records that is not a table has another length
- **THEN** the counted list is replaced and its tail is refitted, and the list of records is refused

#### Scenario: A derived field
- **WHEN** a derived field holds a value that differs from the derived value of the result
- **THEN** it is not set and apply gives a note; the comparison is with the result, not with the base

#### Scenario: An unknown key
- **WHEN** a configuration holds a key that no rule knows, also in a member record
- **THEN** apply is refused and the error names the key

#### Scenario: No edit is dropped
- **WHEN** a configuration changes a group name with the same index, names a field that the layout of the base lacks, holds a `model` or `firmware` key where the base has no such field, or holds a redacted marker at a path outside tables that holds no secret
- **THEN** apply is refused and the error names the key and no value

#### Scenario: A secret
- **WHEN** a settable secret is redacted or absent, and when it is in clear
- **THEN** the secret rules of R20.8 and R20.9 decide the first, the second is set with a note, and no note or error holds a secret value

#### Scenario: A declared effect is not run
- **WHEN** a set value would fire a declared effect on a target that the configuration does not name, and the effect would change the target
- **THEN** the target keeps the base value and apply gives a note with a code and the path of the target, never a value; the set edit shares the value validation with `channels_set` and `settings_set`, not their side effects

#### Scenario: No note for a named target or an effect that changes nothing
- **WHEN** the configuration names the target of the effect, or the effect would leave the target as it is
- **THEN** apply gives no note for that effect

#### Scenario: A value that means not set
- **WHEN** an unset_value field is absent, and when it holds the not-set value
- **THEN** the first keeps the base bytes and the second builds as the set edit builds it

#### Scenario: One transaction
- **WHEN** a configuration adds an entry and names it in a reference, or deletes an entry and points its only referrer elsewhere
- **THEN** apply is accepted; a change that leaves a reference without a target, or a table below `min_live`, is refused with no bytes

#### Scenario: References count in the numbering of the result
- **WHEN** a configuration deletes entries and names a reference by the number that the entry has after the deletes
- **THEN** apply compares and checks that value in the numbering of the result
- **NOTE** Conformance case `conformance/toypacket/apply/t07b_named_reference_to_a_deleted_entry` covers the refused case.

#### Scenario: An unchanged configuration
- **WHEN** a configuration changes nothing over a base with stale derived values
- **THEN** apply returns the base bytes

#### Scenario: The plain export applies over its file
- **WHEN** the plain export of a fixture is applied over that fixture
- **THEN** the bytes equal the fixture, and the export of one image also applies over another image with other counts
