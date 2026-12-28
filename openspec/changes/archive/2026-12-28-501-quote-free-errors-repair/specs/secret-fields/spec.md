## MODIFIED Requirements

### Requirement: R20.12 Refused secrets documents quote no value
An import with a secrets document that does not fit the document SHALL be refused, and no error, stdout, stderr or `--json` text SHALL hold a value from the secrets document or a part of it.

Tests: crates/rigpack-codec/src/format/quote_tests.rs, crates/rigpack-cli/tests/integration/quoted_content.rs, crates/rigpack-cli/tests/integration/mcp.rs, packs/toyclone/src/tests.rs, packs/toypacket/src/tests.rs, crates/rigpack-codec/src/doc_schema_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: An import with a secrets document
- **WHEN** a document with redacted markers is imported with a secrets document that holds a planted value that does not fit its field, also for a secret stored in parts (wrong part count or a part that is not a number) or for a marker at a field that is not secret
- **THEN** the import is refused and neither stdout, stderr, `--json` nor any error text of the kit holds the planted value or a part of it

#### Scenario: A name or version that is not known
- **WHEN** a document or request names a layout, pack, format, directory table or header firmware version that does not exist
- **THEN** the error names the key path (with the entry index of a list) and the reason, may list the supported values, and holds no part of the planted name

#### Scenario: A value of a table entry that does not fit
- **WHEN** a table entry of a list, or its residual bits, cannot be encoded
- **THEN** the error names the table, the entry index and the field, and holds no part of the value
