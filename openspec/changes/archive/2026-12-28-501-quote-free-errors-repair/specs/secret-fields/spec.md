## ADDED Requirements

### Requirement: R20.15 Errors about a name or a version quote no document or request value
An error or finding about a layout, a pack, a format, a directory table, a header firmware version or an entry of a table list SHALL name the key path (with the entry index of a list) and the reason, MAY list the supported values, and SHALL NOT hold the value of the document or of the request.

Tests: packs/toyclone/src/tests.rs, packs/toypacket/src/tests.rs, crates/rigpack-codec/src/doc_schema_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: A name or version that is not known
- **WHEN** a document or a request names a layout, a pack, a format or a directory table that does not exist, or a header firmware version that the pack does not know
- **THEN** the error or finding names the key path (with the entry index of a directory) and the reason, may list the supported values, and holds no part of the planted name

#### Scenario: A value of a table entry that does not fit
- **WHEN** a table entry of a list, or its residual bits, cannot be encoded
- **THEN** the error names the table, the entry index and the field, and holds no part of the value
