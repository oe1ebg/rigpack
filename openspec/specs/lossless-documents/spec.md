# lossless-documents Specification

## Purpose

A lossless document holds everything a file holds, so the kit can rebuild the exact bytes from it. This capability also covers the tools that work on documents: YAML, diff, dump and normalisation.

## Requirements

### Requirement: R5.1 A file is a gap-free tiling of regions
A file SHALL be a gap-free tiling of regions of the kinds `structure`, `decoded`, `unused`, `zero` and `unknown`. See [ARCHITECTURE](../../../docs/ARCHITECTURE.md).

Tests: crates/rigpack-spec/src/tests.rs, crates/rigpack-codec/src/check/accounting_tests.rs, packs/toypacket/tests/integration/main.rs

#### Scenario: Regions tile every image
- **WHEN** the regions of every `toypacket` image fixture are listed
- **THEN** they cover the file with no gap and no overlap

#### Scenario: A gap in the regions
- **WHEN** a layout has a gap before one of its regions
- **THEN** the spec is refused, and the check reports a structure finding at run time

### Requirement: R5.2 Undecoded bits are kept as unknown_hex
Undecoded bits SHALL be kept as `unknown_hex`.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: Unknown bytes survive
- **WHEN** a file with non-zero bytes in an `unknown` range is exported and built again
- **THEN** the document holds those bytes as `unknown_hex` and the built file has them back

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

### Requirement: R5.4 YAML conversion
The kit SHALL convert a document to YAML and back, with a deterministic layout.

Tests: crates/rigpack-codec/src/yaml.rs, crates/rigpack-cli/tests/integration/schema.rs

#### Scenario: A document survives YAML
- **WHEN** a document is written as YAML and read again
- **THEN** the value equals the original, including text that could be misread as a number

### Requirement: R5.5 Diff by meaning
The kit SHALL diff two documents by meaning: it names each difference by path and matches list elements by slot or name, not by position.

Tests: crates/rigpack-codec/src/diff.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: One known edit
- **WHEN** two `toyclone` fixtures differ in one channel name
- **THEN** the diff lists exactly that edit, with its path and the old and new value

#### Scenario: Identical documents
- **WHEN** a document is compared with itself
- **THEN** the diff has no difference

### Requirement: R5.6 Dump
The kit SHALL dump a file as a hex dump, as a list of its regions and as the decoded fields of one region.

Tests: crates/rigpack-codec/src/dump_tests.rs

#### Scenario: Regions are listed
- **WHEN** a `toyclone` image is dumped by region
- **THEN** each region is listed with its offset and size

### Requirement: R5.7 Normalisation
The kit SHALL normalise a document by the rules of the pack, and report a note for each value it changes.

Tests: crates/rigpack-codec/src/normalise.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: A value moves to the grid
- **WHEN** a value lies between two steps of a normalisation rule
- **THEN** it becomes the nearest step and the report holds a note

### Requirement: R5.8 Parse then build is byte-identical
For every synthetic fixture, `parse -> build` SHALL give the same bytes.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/main.rs, crates/rigpack-codec/src/pack_tests.rs

#### Scenario: Every fixture rebuilds
- **WHEN** each file of `conformance/toyclone/files/` is parsed and built
- **THEN** the built bytes equal the file

### Requirement: R5.9 Lossless export then import is byte-identical
For every synthetic fixture, `export(lossless) -> import -> build` SHALL give the same bytes.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/main.rs, crates/rigpack-codec/src/pack_tests.rs

#### Scenario: Every fixture survives the document
- **WHEN** each file of `conformance/toypacket/files/` is exported lossless, imported and built
- **THEN** the built bytes equal the file

#### Scenario: An edit in the document
- **WHEN** one value of the lossless document changes and the document is imported and built
- **THEN** the built file differs from the original only in that value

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
