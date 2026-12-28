# secret-fields Specification

## Purpose

Secret fields keep secret values out of every export, log, error and finding. A secret travels only in a separate secrets document that the owner controls.

## Requirements

### Requirement: R20.1 Secrets are redacted in every export
A field or region that the dictionary marks secret SHALL be redacted in every export.

Tests: crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-codec/src/dump_tests.rs, crates/rigpack-codec/src/doc_schema_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: A plain export
- **WHEN** a `toyclone` file with a lock code is exported plain
- **THEN** the lock code field holds only the redacted marker

#### Scenario: A dump
- **WHEN** a secret region is dumped
- **THEN** the dump does not show it

#### Scenario: A file built from a secret in clear
- **WHEN** a document with a secret in clear is imported and the built file is exported plain and lossless
- **THEN** both exports hold the redacted marker at the secret field and not the value

### Requirement: R20.2 Lossless export writes a secrets document
A lossless export SHALL write the secrets to a separate secrets document.

Tests: crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-codec/src/document.rs, crates/rigpack-codec/src/secrets.rs

#### Scenario: Secrets are split off
- **WHEN** a `toyclone` file with a lock code is exported lossless
- **THEN** the document holds the marker and a separate secrets document holds the value under `settings.lock_code`

#### Scenario: No secrets
- **WHEN** a file has no secret field
- **THEN** no secrets document is made

### Requirement: R20.3 Import merges a secrets document
Import SHALL merge a given secrets document into the document it imports.

Tests: crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-codec/src/secrets.rs

#### Scenario: Case 1, a secrets document
- **WHEN** a redacted document is imported with its secrets document
- **THEN** the built file equals the original file

### Requirement: R20.4 Import takes secrets from an original file
Import SHALL take the secrets from a given original file when it has no secrets document.

Tests: crates/rigpack-codec/src/pack_tests.rs

#### Scenario: Case 2, an original file
- **WHEN** a redacted document is imported with the original file as the source
- **THEN** the built file has the secret values of the original

### Requirement: R20.5 Import without a source refuses
Import SHALL refuse a redacted document when it has neither a secrets document nor an original file.

Tests: crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-codec/src/secrets.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: Case 3, no source
- **WHEN** a redacted document is imported without a source
- **THEN** the import is refused and the error names the missing paths but holds no value

#### Scenario: One secret in clear and one redacted
- **WHEN** a document with one secret in clear and one redacted secret is imported without a source
- **THEN** the import is refused, the error names the redacted path, and it holds no secret value, not the one in clear either
- **NOTE** The codec unit tier covers the mixed document (`crates/rigpack-codec/src/pack_tests.rs`). No `toyclone` layout has two secret fields, so the `toyclone` integration tier covers the refusal of a document with a redacted secret and no source.

### Requirement: R20.6 Secrets never appear in logs, errors or findings
A secret value SHALL NOT appear in a log, an error or a finding.

Tests: packs/toyclone/tests/integration/main.rs, crates/rigpack-codec/src/format/walker_tests.rs, crates/rigpack-codec/src/mask_tests.rs, crates/rigpack-codec/src/check/accounting_tests.rs, crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-cli/tests/integration/docs.rs, crates/rigpack-cli/tests/integration/secret_outputs.rs

#### Scenario: No output holds the lock code
- **WHEN** every export, error, finding and debug text of the `toyclone` secret fixtures is searched for the lock code
- **THEN** the search finds no secret value

#### Scenario: The commands of the kit CLI
- **WHEN** the output, the written document, the findings and the wire log of the plain export, the lossless export, the check, a read of the fake radio and a dry-run write over the `toyclone` secret fixtures are searched for each secret value as text
- **THEN** the search finds no value, apart from the read image, the backup image and the secrets document, which hold it by design

#### Scenario: A diff
- **WHEN** two files differ in a secret value
- **THEN** the diff lists the secret once, with markers and no value

### Requirement: R20.7 Import accepts a secret in clear
Import SHALL accept a document that holds a secret as a plain value, with no redacted marker, without a secrets document and without an original file. The built file SHALL hold the given value.

Tests: crates/rigpack-codec/src/pack_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: A lock code in clear
- **WHEN** a `toyclone` document with its lock code set to a plain value is imported without a secrets source
- **THEN** the import succeeds and the built file decodes to that value

### Requirement: R20.10 Errors of capture parsers quote no file content
An error of a capture text, transcript or pcapng parser SHALL name the place (event index, line number or byte offset) and the reason, and SHALL NOT quote content of the file.

Tests: crates/rigpack-io/src/tests/hex.rs, crates/rigpack-io/src/tests/capture.rs, crates/rigpack-io/src/tests/pcapng.rs, products/testkit/py/tests/unit/test_capture.py

#### Scenario: A binary file given to capture export
- **WHEN** a binary file with a planted marker and no line feed is given to `capture export`
- **THEN** the error names the line and the fault and holds no part of the file

### Requirement: R20.11 Refusals of import and build quote no document value
A refusal of import or build SHALL name the document key path with the entry index of each list (for example `channels[3].name`) and the reason. It SHALL NOT hold a value, a part of a value or an enum name of the document.

Tests: crates/rigpack-codec/src/format/quote_tests.rs, crates/rigpack-codec/src/format/select_tests.rs, crates/rigpack-codec/src/defaults_tests.rs, products/testkit/py/tests/unit/test_files.py, packages/rigpack-js/tests/unit/api.test.ts

#### Scenario: An import that refuses a field value
- **WHEN** a document with a channel name longer than its field, a bad enum name or a bad integer is imported or built
- **THEN** the error names the key path with the list entry, says what is wrong and gives the field size, and holds none of the planted values

### Requirement: R20.12 Refused secrets documents quote no value
An import with a secrets document that does not fit the document SHALL be refused, and no error, stdout, stderr or `--json` text SHALL hold a value from the secrets document or a part of it.

Tests: crates/rigpack-codec/src/format/quote_tests.rs, crates/rigpack-cli/tests/integration/quoted_content.rs, crates/rigpack-cli/tests/integration/mcp.rs

#### Scenario: An import with a secrets document
- **WHEN** a document with redacted markers is imported with a secrets document that holds a planted value that does not fit its field, also for a secret stored in parts (wrong part count or a part that is not a number) or for a marker at a field that is not secret
- **THEN** the import is refused and neither stdout, stderr, `--json` nor any error text of the kit holds the planted value or a part of it

### Requirement: R20.13 Errors of document parsers quote no file content
An error of a document parser (JSON or YAML radio document, secrets document, check of a document) SHALL name the place and the reason, and SHALL NOT quote content of the file. An error about an unsupported `schema_version` names the schema and the supported version, not the declared one.

Tests: crates/rigpack-spec/src/schema.rs, crates/rigpack-codec/src/yaml.rs

#### Scenario: A YAML document with an out-of-range integer
- **WHEN** a YAML secrets document holds an integer out of range written as a planted digit string
- **THEN** the error names the line and says the integer is out of range, without the digits

#### Scenario: An unsupported schema version
- **WHEN** a transcript declares a planted numeric `schema_version`
- **THEN** the refusal names the schema and the supported version and does not hold the planted number

### Requirement: R20.14 The template check quotes no document value
The template check of a build SHALL name what differs (model, image size or layout variant) and SHALL NOT hold a value of the document.

Tests: crates/rigpack-codec/src/template_tests.rs, crates/rigpack-cli/tests/integration/quoted_content.rs

#### Scenario: A template of another model
- **WHEN** a document of another model, image size or layout variant is built over a template
- **THEN** the error names what differs and holds no value of the document

### Requirement: R20.15 Errors about a name or a version quote no document or request value
An error or finding about a layout, a pack, a format, a directory table, a header firmware version or an entry of a table list SHALL name the key path (with the entry index of a list) and the reason, MAY list the supported values, and SHALL NOT hold the value of the document or of the request.

Tests: packs/toyclone/src/tests.rs, packs/toypacket/src/tests.rs, crates/rigpack-codec/src/doc_schema_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: A name or version that is not known
- **WHEN** a document or a request names a layout, a pack, a format or a directory table that does not exist, or a header firmware version that the pack does not know
- **THEN** the error or finding names the key path (with the entry index of a directory) and the reason, may list the supported values, and holds no part of the planted name

#### Scenario: A value of a table entry that does not fit
- **WHEN** a table entry of a list, or its residual bits, cannot be encoded
- **THEN** the error names the table, the entry index and the field, and holds no part of the value
