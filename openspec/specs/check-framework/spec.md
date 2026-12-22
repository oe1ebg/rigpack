# check-framework Specification

## Purpose

The check framework reports problems in a file or a document as findings. It gives every finding a code and a region, and an offset or a path, and lets a pack add its own rules and codes.

## Requirements

### Requirement: R6.1 Generic finding codes
The check framework SHALL provide the 13 generic finding codes, in this order: `structure`, `unknown-bytes`, `known-undecoded`, `value`, `unknown-version`, `round-trip`, `unverified-model`, `unknown-model`, `dangling-reference`, `ineligible-target`, `table-full`, `min-live`, `min-members`. `field-not-editable` SHALL be a code of the edit API, not a generic check code.

Tests: crates/rigpack-codec/src/check/tests.rs, crates/rigpack-codec/src/check/accounting_tests.rs

#### Scenario: A short file
- **WHEN** a file has missing or trailing bytes
- **THEN** the check reports `structure` findings

#### Scenario: A non-zero byte in a zero region
- **WHEN** a byte of a `zero` region is not zero
- **THEN** the check reports `unknown-bytes`

#### Scenario: A value outside its enum
- **WHEN** a field holds a number that its enum does not list
- **THEN** the check reports `value`

#### Scenario: An unknown version
- **WHEN** a file holds a version that the spec does not know
- **THEN** the check reports `unknown-version` at the byte of that version

#### Scenario: A gap in the spec
- **WHEN** parsing and building a file does not give the file back
- **THEN** the check reports `round-trip` with the first differing offset

#### Scenario: The list of generic codes
- **WHEN** the list of generic codes is read from the code
- **THEN** it equals the 13 codes of the requirement in order, and `field-not-editable` is not one of them

### Requirement: R6.2 Packs add rules and codes
A pack SHALL be able to add check rules with its own codes in its `check.json`. A rule SHALL use a generic code or a code that the pack defines.

Tests: crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-codec/src/check/tests.rs

#### Scenario: A rule with an undefined code
- **WHEN** a `check.json` rule names a code that is neither generic nor defined by the pack
- **THEN** the kit refuses the pack

#### Scenario: Rules run in order
- **WHEN** a pack's rules run over a file
- **THEN** the engine runs them by input and format and stops after a fatal finding

### Requirement: R6.3 Every finding has a code, a region and an offset or a path
Each finding SHALL have a code and a region, and an offset, or a JSON path for a finding about a document, which then has no offset.

Tests: crates/rigpack-codec/src/check/tests.rs

#### Scenario: A finding on a file
- **WHEN** a check finds a copy that differs
- **THEN** the finding names the code, the offset of the first differing byte and the region

#### Scenario: A finding on a document
- **WHEN** a document is checked
- **THEN** each finding names its JSON path and has no offset

### Requirement: R6.4 Mutants produce the expected findings
The synthetic check fixtures (mutants) SHALL produce the expected codes and offsets.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/main.rs

#### Scenario: Every mutant
- **WHEN** each mutant of `conformance/toyclone/check/` is checked
- **THEN** the findings equal the expected findings in code, severity, rule, offset, region and path
