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

### Requirement: R6.5 One value outside the range that means not set
When a field declares an `unset_value` (ADR 0052), the check, the edit functions, defaults, dependency rules and the generated document schema SHALL accept exactly this value besides the range, and the document SHALL keep the number. A conversion SHALL carry "not set" to the `unset_value` of the target field; a target field without one SHALL keep its default or the template's value, with a note.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/unset.rs

#### Scenario: The check accepts the unset value
- **WHEN** a field with the range 1 to 9 and the `unset_value` 0 holds 0, and another holds 10
- **THEN** the check reports no finding for 0 and one `field_range` finding for 10

#### Scenario: Each element of a counted field
- **WHEN** a counted field with the range 1 to 9 and the `unset_value` 0 holds 0, 5 and 10
- **THEN** the check reports one `field_range` finding, at the third element

#### Scenario: An edit accepts the unset value
- **WHEN** an edit sets such a field to 0 and another edit sets it to 10
- **THEN** the first is applied and the second is refused as for a field without `unset_value`

#### Scenario: A default or a rule value is the unset value
- **WHEN** a default, or a value in a dependency rule, is the `unset_value` or another value outside the range
- **THEN** the loader accepts the `unset_value` and refuses the other value

#### Scenario: The document schema accepts the unset value
- **WHEN** a document holds 0, 5 or 10 in such a field
- **THEN** the generated document schema accepts 0 and 5 and rejects 10

#### Scenario: A conversion carries not set to a target with an unset value
- **WHEN** a source value equals the `unset_value` of its source field and the target field has an `unset_value`
- **THEN** the target holds its `unset_value` and the conversion gives no out-of-range note

#### Scenario: A conversion into a target without an unset value
- **WHEN** a source value equals the `unset_value` of its source field and the target field has none
- **THEN** the target keeps its default or the value of the template and the conversion gives one out-of-range note

#### Scenario: Another record has the same key
- **WHEN** a source value is 0, its field has no `unset_value`, and a record that the layout of the file does not place has a field with the same key and the `unset_value` 0
- **THEN** the conversion treats the 0 as any other value

#### Scenario: No single source field
- **WHEN** no field, or more than one, of the records that the layout of the source file places fits the path of a source value
- **THEN** the value converts as any other value, never as "not set"

#### Scenario: A wrong declaration is refused
- **WHEN** a field declares an `unset_value` inside its range, without a range, on a type that is not an integer type, or together with `enum`, `zero_value` or `value_select`
- **THEN** the loader refuses the dictionary and names the field
