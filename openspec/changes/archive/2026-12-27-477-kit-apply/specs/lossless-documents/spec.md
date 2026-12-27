## MODIFIED Requirements

### Requirement: R5.3 Documents are JSON values
A document SHALL be a JSON value that follows the [document schema](../../../spec/schema/document.schema.json). `Kit::export` SHALL write the plain mode as the configuration form; `Parsed::export` SHALL stay the full plain form.

Tests: crates/rigpack-codec/src/apply_tests.rs, crates/rigpack-codec/src/doc_schema_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: Exports follow the schema
- **WHEN** every `toyclone` fixture is exported, plain and lossless
- **THEN** each export validates against the generated document schema of its format

#### Scenario: Lossless keys on request
- **WHEN** an export is made without the lossless option
- **THEN** the document has no lossless keys

#### Scenario: The plain export is a configuration
- **WHEN** a `toyclone` image is exported plain
- **THEN** the document has no key that ends in `_tail_hex`, no `source.file` object and no liveness list, and its channel table lists exactly the live slots, each with its `index`

#### Scenario: The lossless export does not change
- **WHEN** a fixture is exported lossless
- **THEN** the document is byte-identical to the export before this change

## ADDED Requirements

### Requirement: R5.10 Apply a configuration over a base image
`Kit::apply(base, config, options)` SHALL return the built bytes with notes, or a refusal with no bytes, changing the base only through the edit kinds add, delete and set in one transaction (ADR 0053). See [PACKS](../../../docs/PACKS.md).

Tests: crates/rigpack-codec/src/apply_tests.rs, crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-conformance/src/apply.rs, packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/main.rs

#### Scenario: The envelope must match the base
- **WHEN** a configuration lacks the pack, the model or the layout, or names another one than the base
- **THEN** apply is refused with no bytes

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

#### Scenario: A list outside a table
- **WHEN** a counted list outside a table has another length, or a list of records that is not a table has another length
- **THEN** the counted list is replaced and its tail is refitted, and the list of records is refused

#### Scenario: A derived field
- **WHEN** a derived field holds a value that differs from the result
- **THEN** it is not set and apply gives a note

#### Scenario: An unknown key
- **WHEN** a configuration holds a key that no rule knows
- **THEN** apply is refused and the error names the key

#### Scenario: A secret
- **WHEN** a settable secret is redacted or absent, and when it is in clear
- **THEN** the first keeps the base secret, the second is set with a note, and no note or error holds a secret value

#### Scenario: A value that means not set
- **WHEN** an unset_value field is absent, and when it holds the not-set value
- **THEN** the first keeps the base bytes and the second builds as the set edit builds it

#### Scenario: One transaction
- **WHEN** a configuration adds an entry and names it in a reference, or deletes an entry and points its only referrer elsewhere
- **THEN** apply is accepted; a change that leaves a reference without a target, or a table below `min_live`, is refused with no bytes

#### Scenario: An unchanged configuration
- **WHEN** a configuration changes nothing over a base with stale derived values
- **THEN** apply returns the base bytes

#### Scenario: The plain export applies over its file
- **WHEN** the plain export of a fixture is applied over that fixture
- **THEN** the bytes equal the fixture, and the export of one image also applies over another image with other counts

### Requirement: R5.11 A short plain import of a slot table is refused
A plain import SHALL refuse a document whose table with slot identity lists fewer entries than the table holds, with a message that names apply (see the scenarios for the template rules).

Tests: crates/rigpack-cli/tests/integration/import_short.rs, packs/toyclone/tests/integration/convert.rs, packs/toyclone/src/tests.rs, crates/rigpack-wasm/src/tests.rs

#### Scenario: No template
- **WHEN** the plain export of a `toyclone` image, with its live entries only, is imported without a template
- **THEN** the import is refused with no bytes and the message contains the word apply

#### Scenario: A template and the identity key
- **WHEN** a plain document with 8 live entries that carry `index` is imported over a `toyclone` template
- **THEN** the import is refused before the merge, with no bytes, and the message contains the word apply; the same holds when only one entry carries `index`

#### Scenario: A template and no identity key
- **WHEN** a short slot table with no `index` in any entry is imported over a template
- **THEN** the positional merge runs as before and the bytes and notes do not change

#### Scenario: A full table
- **WHEN** a plain document lists every slot
- **THEN** it builds the same bytes as before, with and without a template
