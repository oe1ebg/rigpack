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
A document SHALL be a JSON value that follows the document schema. See [document schema](../../../spec/schema/document.schema.json).

Tests: crates/rigpack-codec/src/document.rs, crates/rigpack-codec/src/doc_schema_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: Exports follow the schema
- **WHEN** every `toyclone` fixture is exported, plain and lossless
- **THEN** each export validates against the generated document schema of its format

#### Scenario: Lossless keys on request
- **WHEN** an export is made without the lossless option
- **THEN** the document has no lossless keys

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
