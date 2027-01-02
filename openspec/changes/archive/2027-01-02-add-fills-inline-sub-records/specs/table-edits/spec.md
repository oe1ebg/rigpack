## ADDED Requirements

### Requirement: R21.13 An add fills the defaults of inline sub-records
When an entry is added to a list whose record holds inline sub-records (at any depth), the add SHALL give each doc_key field of those sub-records its default if the entry holds no value at that key, and a dotted key SHALL be read as a nested key. A field without a default SHALL be refused with the request error that the entry needs a value, and no bytes SHALL be built. A duplicate SHALL keep the values of its source entry.

Tests: crates/rigpack-codec/src/edit_api_tests.rs

#### Scenario: An add to a list with an inline sub-record
- **WHEN** `channels_add` gives a value for one field of the record and the record holds an inline sub-record, with another one inside it, whose fields have defaults
- **THEN** the bytes hold the given value and the defaults of the sub-record fields, and `changed` names the defaulted keys

#### Scenario: A sub-record field without a default
- **WHEN** a sub-record field has no default and the entry holds no value for it
- **THEN** the call is a request error "<doc_key>: the entry needs a value" and no bytes are built

#### Scenario: A duplicate
- **WHEN** an entry holds non-default values in a sub-record and is duplicated
- **THEN** the copy holds the values of the source
