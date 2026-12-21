# kit-schemas Specification

## Purpose

The kit schemas define the shape of every pack dictionary and every kit result. They are the one place where a pack author and the kit code agree on what a file may hold.

## Requirements

### Requirement: R3.1 Kit schemas in spec/schema
The kit SHALL keep its schemas in `spec/schema/`: the field dictionary, regions and undecoded ranges, the radio document base, the protocol (frames, commands, sequences, `read_allowlist`, `write_set`, `deny`, `opt_ins`), findings and the binding API. The schemas are generalised from jayt's schemas. See [ARCHITECTURE](../../../docs/ARCHITECTURE.md).

Tests: tools/tests/test_spec_check.py, crates/rigpack-spec/src/tests.rs

#### Scenario: Each kit schema exists
- **WHEN** a reader lists `spec/schema/`
- **THEN** it holds a schema for the field dictionary, the undecoded ranges, the radio document, the protocol, the findings and the binding API

#### Scenario: A pack dictionary is read against its schema
- **WHEN** the dictionaries of `toyclone` are checked
- **THEN** each one is validated against its kit schema and no problem is reported

### Requirement: R3.2 Extension point for pack field types
The field dictionary schema SHALL let a pack name a field type of its own, with free-form parameters that the kit does not read. The pack registers the code of that type; see [PACKS](../../../docs/PACKS.md).

Tests: crates/rigpack-codec/src/format/walker_tests.rs, crates/rigpack-codec/src/pack_tests.rs

#### Scenario: A pack field type is accepted
- **WHEN** a field has a type name `demo_tone` that its pack registers
- **THEN** the dictionary validates and the codec decodes the field with the pack's code

#### Scenario: An unregistered type is refused
- **WHEN** a field names a type that no pack registers
- **THEN** the kit refuses the dictionary when it validates

### Requirement: R3.3 Extension point for pack match kinds
The field dictionary schema SHALL let a pack name the kind of a detection rule in its own words. The pack's detect code reads the data of that kind.

Tests: crates/rigpack-codec/src/pack_tests.rs, crates/rigpack-conformance/tests/integration/main.rs

#### Scenario: A detection rule has a pack kind
- **WHEN** a format of `toyclone` declares a detection rule with a `kind` made of lower case words and `_`
- **THEN** the schema accepts the rule and the pack's detect code decides the match

### Requirement: R3.4 Every schema is versioned
Every kit schema SHALL carry an `x-schema-version` in the form `x.y.z`, and `spec/schema/versions.json` SHALL record the version and the sha256 of every schema.

Tests: tools/tests/test_spec_check.py, tools/tests/test_check_schema_freeze.py

#### Scenario: A schema without a recorded version
- **WHEN** a schema has a version that `versions.json` does not record
- **THEN** `tools/spec_check.py` reports a problem

#### Scenario: A dictionary follows the kit version
- **WHEN** a dictionary of `toyclone` has a `schema_version` that the kit does not support
- **THEN** the kit refuses the dictionary with the message "not supported"

### Requirement: R3.5 Synthetic-pack dictionaries validate
Every dictionary of the synthetic packs `toyclone` and `toypacket` SHALL validate against its kit schema.

Tests: tools/tests/test_spec_check.py, crates/rigpack-spec/src/tests.rs

#### Scenario: The repository passes the spec check
- **WHEN** `tools/spec_check.py` runs over the repository
- **THEN** it reports no problem for the two packs

#### Scenario: A broken dictionary fails
- **WHEN** a dictionary of `toyclone` breaks its schema
- **THEN** `tools/spec_check.py` reports a problem

### Requirement: R3.6 Schema change needs a version bump
A change to a kit schema without a version bump SHALL fail `tools/spec_check.py`.

Tests: tools/tests/test_spec_check.py, tools/tests/test_check_schema_freeze.py

#### Scenario: Changed text with the same version
- **WHEN** the text of `enums.schema.json` changes and its version stays the same
- **THEN** `tools/spec_check.py` reports "the schema changed without a version bump"

#### Scenario: A bump that is not recorded
- **WHEN** a schema version goes up and `versions.json` keeps the old row
- **THEN** `tools/spec_check.py` reports a problem
