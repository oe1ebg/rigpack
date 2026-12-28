# secret-fields Specification

## Purpose

Secret fields keep secret values out of every export, log, error and finding. A secret travels only in a separate secrets document that the owner controls.

## Requirements

### Requirement: R20.1 Secrets are redacted in every export
A field or region that the dictionary marks secret SHALL be redacted in every export.

Tests: crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-codec/src/dump_tests.rs, crates/rigpack-codec/src/doc_schema_tests.rs, packs/toyclone/tests/integration/main.rs, crates/rigpack-codec/src/apply_tests.rs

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
A secret value SHALL NOT appear in a log, an error, a note or a finding, nor in a Debug text of apply. Apply SHALL refuse an odd marker form, and a marker where the base holds no secret.

Tests: packs/toyclone/tests/integration/main.rs, crates/rigpack-codec/src/apply_secret_tests.rs, crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-cli/tests/integration/secret_outputs.rs

#### Scenario: No output holds the lock code
- **WHEN** every export, error, finding and debug text of the `toyclone` secret fixtures is searched for the lock code
- **THEN** the search finds no secret value
- **NOTE** More tests: `crates/rigpack-codec/src/mask_tests.rs`, `crates/rigpack-codec/src/pack_tests.rs`, `crates/rigpack-codec/src/format/walker_tests.rs`, `crates/rigpack-codec/src/check/accounting_tests.rs`, `crates/rigpack-cli/tests/integration/docs.rs` and `crates/rigpack-codec/src/apply_tests.rs`.

#### Scenario: The commands of the kit CLI
- **WHEN** the output, the written document, the findings and the wire log of the plain export, the lossless export, the check, a read of the fake radio and a dry-run write over the `toyclone` secret fixtures are searched for each secret value as text
- **THEN** the search finds no value, apart from the read image, the backup image and the secrets document, which hold it by design

#### Scenario: A diff
- **WHEN** two files differ in a secret value
- **THEN** the diff lists the secret once, with markers and no value

#### Scenario: The odd marker form
- **WHEN** a configuration holds an object with the key `redacted` that is not exactly the marker, in any field, or a marker where the base holds no secret
- **THEN** apply is refused and the error names the key and no value

#### Scenario: Debug and build errors
- **WHEN** an error, a note, or the Debug text of `ApplyOutcome` or `Applied` is searched for a secret or a personal value, and a text field is too long to build
- **THEN** the search finds nothing; Debug shows the size of the bytes, not the bytes, and the too-long error names the field and the length

#### Scenario: A property test
- **WHEN** a seeded generator inside the test builds tables by position with planted secrets and applies random edits through apply and through `channels_delete`
- **THEN** no entry gets the secret of an entry with other values, and no output holds a secret
- **NOTE** The generator adds no dependency. Tables by id and slot are covered by the rules and the unit tests of the toyclone and toypacket cases.

### Requirement: R20.7 Import accepts a secret in clear
Import SHALL accept a document that holds a secret as a plain value, with no redacted marker, without a secrets document and without an original file. The built file SHALL hold the given value. In apply, a secret in clear that equals the base secret SHALL be no change.

Tests: crates/rigpack-codec/src/pack_tests.rs, packs/toyclone/tests/integration/main.rs, crates/rigpack-codec/src/apply_tests.rs, crates/rigpack-codec/src/apply_secret_tests.rs

#### Scenario: A lock code in clear
- **WHEN** a `toyclone` document with its lock code set to a plain value is imported without a secrets source
- **THEN** the import succeeds and the built file decodes to that value

#### Scenario: A secret in clear that equals the base
- **WHEN** apply gets a secret in clear that equals the base secret, also in a structure header
- **THEN** there is no set, no note and no error; a different value in a structure header is still refused

### Requirement: R20.8 A table secret goes only to a certain entry
Apply SHALL give a redacted or absent secret of a table entry to that entry only when it is certain which base entry the entry came from, and SHALL refuse in every other case. It SHALL NOT give an entry the secret of another entry. See [ADR 0053](../../../docs/adr/0053-configuration-over-a-base-image.md).

Tests: crates/rigpack-codec/src/apply_secret_tests.rs, packs/toyclone/tests/integration/apply.rs, packs/toypacket/tests/integration/apply.rs

#### Scenario: The rules of a table by position
- **WHEN** an entry of a table by position has a redacted or absent secret
- **THEN** it takes the secret of (a) the base entry with the same identity that holds equal non-secret values (references compared in the numbering of the result), else (b) the one unclaimed base entry that holds equal non-secret values, else (c) its place when it is the only changed entry of the table and the table has no add or delete; case (c) gives the note `secret-kept` that names the path (text: check the secret; if this is another entry, give its secret in clear; no value)

#### Scenario: A case that is not certain
- **WHEN** an entry matches more than one base entry, or a base secret would be claimed twice
- **THEN** apply is refused and the error names the path and no value

#### Scenario: Equal entries with different secrets
- **WHEN** two or more base entries of a table by position have equal non-secret values but different secrets, and the change adds, deletes or moves an entry of that table
- **THEN** apply is refused; an unchanged list of such entries is accepted and keeps every secret

#### Scenario: Slot and id tables
- **WHEN** an entry of a slot table or an id table has a redacted or absent secret
- **THEN** the secret follows the identity; apply is refused when the values of the entry equal another base entry and differ from its own base entry, and a changed entry with no match keeps the secret of its identity with the note `secret-kept`

### Requirement: R20.9 A member list keeps a secret only when it is certain
Apply SHALL keep the secret of a redacted member of a member list, where the member records hold a secret, only when exactly one base member of that list holds equal non-secret values and no base secret is claimed twice, and SHALL refuse any other changed member list with redacted members. An unchanged list SHALL keep its secrets.

Tests: crates/rigpack-codec/src/apply_secret_tests.rs, packs/toypacket/tests/integration/apply.rs

#### Scenario: One equal base member
- **WHEN** a changed member list has a redacted member and exactly one base member of the list holds equal non-secret values
- **THEN** the member keeps the secret of that base member

#### Scenario: A member that is not certain
- **WHEN** a changed member list has a redacted member that matches no base member or more than one, or two members claim one base secret
- **THEN** apply is refused and the error names the path and no value

#### Scenario: An unchanged list
- **WHEN** a member list is unchanged
- **THEN** every member keeps its secret
