## ADDED Requirements

### Requirement: R6.5 One value outside the range that means not set
A field of an integer type with a `range` SHALL be able to declare one `unset_value` outside that range (fields schema 1.4.0, ADR 0052). The check, the edit functions, the defaults, the dependency rules and the generated document schema SHALL accept exactly this value besides the range, for each element of a counted field. A conversion SHALL carry a source value that equals the `unset_value` of its source field to the `unset_value` of the target field; a target field without one SHALL keep its default or the value of the template and get one out-of-range note. Decode, encode and the document do not change. See [docs/PACKS.md](../../../docs/PACKS.md).

Tests: crates/rigpack-spec/src/tests/unset.rs, crates/rigpack-codec/src/check/accounting_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-codec/src/doc_schema_tests.rs, crates/rigpack-codec/src/convert_tests.rs, crates/rigpack-codec/src/pack_tests.rs, packs/toyclone/tests/integration/main.rs, packs/toyclone/tests/integration/unset.rs

#### Scenario: The check accepts the unset value
- **WHEN** a field with the range 1 to 9 and the `unset_value` 0 holds 0, and another holds 10
- **THEN** the check reports no finding for 0 and one `field_range` finding for 10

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

#### Scenario: A wrong declaration is refused
- **WHEN** a field declares an `unset_value` inside its range, without a range, on a type that is not an integer type, or together with `enum`, `zero_value` or `value_select`
- **THEN** the loader refuses the dictionary and names the field
