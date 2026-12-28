## RENAMED Requirements

- FROM: `### Requirement: R20.8 Errors of file parsers quote no file content`
- TO: `### Requirement: R20.10 Errors of capture parsers quote no file content`

## MODIFIED Requirements

### Requirement: R20.6 Secrets never appear in logs, errors or findings
A secret value SHALL NOT appear in a log, an error or a finding.

Tests: packs/toyclone/tests/integration/main.rs, crates/rigpack-codec/src/format/walker_tests.rs, crates/rigpack-codec/src/mask_tests.rs, crates/rigpack-codec/src/check/accounting_tests.rs, crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-cli/tests/integration/docs.rs, crates/rigpack-cli/tests/integration/secret_outputs.rs, crates/rigpack-codec/src/format/quote_tests.rs, crates/rigpack-cli/tests/integration/quoted_content.rs

#### Scenario: No output holds the lock code
- **WHEN** every export, error, finding and debug text of the `toyclone` secret fixtures is searched for the lock code
- **THEN** the search finds no secret value

#### Scenario: The commands of the kit CLI
- **WHEN** the output, the written document, the findings and the wire log of the plain export, the lossless export, the check, a read of the fake radio and a dry-run write over the `toyclone` secret fixtures are searched for each secret value as text
- **THEN** the search finds no value, apart from the read image, the backup image and the secrets document, which hold it by design

#### Scenario: A diff
- **WHEN** two files differ in a secret value
- **THEN** the diff lists the secret once, with markers and no value

#### Scenario: An import with a secrets document that is refused
- **WHEN** a document is imported with a secrets document whose value does not fit the field (a secret stored in parts with a wrong part count or a part that is not a number, or a redacted marker at a field that is not secret)
- **THEN** the import is refused and no error, stdout, stderr or `--json` text holds the value or a part of it

### Requirement: R20.10 Errors of capture parsers quote no file content
An error of a capture text, transcript or pcapng parser SHALL name the place (event index, line number or byte offset) and the reason, and SHALL NOT quote content of the file.

Tests: crates/rigpack-io/src/tests/hex.rs, crates/rigpack-io/src/tests/capture.rs, crates/rigpack-io/src/tests/pcapng.rs, products/testkit/py/tests/unit/test_capture.py

#### Scenario: A binary file given to capture export
- **WHEN** a binary file with a planted marker and no line feed is given to `capture export`
- **THEN** the error names the line and the fault and holds no part of the file

## ADDED Requirements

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
