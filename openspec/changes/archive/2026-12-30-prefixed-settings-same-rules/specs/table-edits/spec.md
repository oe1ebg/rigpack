## MODIFIED Requirements

### Requirement: R21.6 A refused edit gives a finding
An edit SHALL be refused with a finding, and no bytes SHALL be built, when a set of a reference names no live entry (`dangling-reference`) or no eligible target (`ineligible-target`), or when a list limit fails (`table-full`, `min-live`, `min-members`) (ADR 0016, ADR 0046, ADR 0057).

Tests: crates/rigpack-codec/src/edit_tests.rs, crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-codec/src/edit_limits_tests.rs, crates/rigpack-spec/src/list_rule_tests.rs

#### Scenario: A setting names no live entry
- **WHEN** a setting is set to the number of an entry that is not live
- **THEN** the edit is refused with the finding `dangling-reference` that has an offset and a region

#### Scenario: A delete below the minimum
- **WHEN** a delete would leave fewer live entries than the table needs
- **THEN** the edit is refused with the finding `min-live` and the input bytes stay unchanged

#### Scenario: An add at capacity
- **WHEN** an entry is added to a table that has no free slot
- **THEN** the edit is refused with the finding `table-full`

#### Scenario: A list that does not fit
- **WHEN** an entry is added to a full list that has no known capacity
- **THEN** the edit returns an error and builds no bytes

### Requirement: R21.7 A setting is named by its path below settings
The settings edit functions SHALL name a setting by its path below `settings`: a field with the doc_key `settings.<path>` and a field with the doc_key `<path>` SHALL name the same setting `<path>`. The prefix SHALL be stripped only for a field of a settings record, never for a field of a table record (ADR 0057).

Tests: crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-spec/src/tests.rs

#### Scenario: Both spellings
- **WHEN** a setting has the doc_key `settings.level` and the document holds it below `settings`
- **THEN** `settings_get` lists it as `level` and `settings_set` of `level` gives the same bytes as for the doc_key `level`

#### Scenario: A tagged reference with a prefixed tag field
- **WHEN** a reference of the setting `level` is tagged by a field with the doc_key `settings.mode`, and `level` is set to an entry that is not live
- **THEN** the edit is refused with `dangling-reference` and no bytes are built, as with the doc_keys `level` and `mode`

#### Scenario: A field of a settings record wins a name
- **WHEN** two fields give one setting name
- **THEN** the field of a record named settings wins, else the first field

#### Scenario: A table row with prefixed doc_keys
- **WHEN** the doc_keys of a table record start with `settings.` and a condition locks one of its fields
- **THEN** `channels_set` of the locked field is refused with `field-not-editable`, a declared side effect of a row field fires, and the loader refuses a reference at `rows.*.settings.freq` whose field has the doc_key `settings.freq`, as before

### Requirement: R21.8 A grouped setting follows the rules of settings
A setting in a group (document path `settings.<group>.<name>`) SHALL be read and set by the name `<group>.<name>`. References, side effects, conditions, read-only and derived rules SHALL apply to it as to other settings, and a path in a result or a finding SHALL carry the prefix `settings.` once. A prefixed setting SHALL follow the same rules as with the bare doc_key (ADR 0057).
Tests: crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-spec/src/tests.rs

#### Scenario: A grouped reference
- **WHEN** a grouped setting with a reference is set to an entry that is not live
- **THEN** the edit is refused with `dangling-reference` and the finding path is `settings.<group>.<name>`

#### Scenario: A grouped read-only setting
- **WHEN** a grouped setting that a derived rule fills is set
- **THEN** the call is refused as read-only

#### Scenario: A prefixed member list
- **WHEN** `settings.refs` is a list of member records with the reference path `settings.refs.*.to`, and a set gives a member whose target is not live
- **THEN** the edit is refused with `dangling-reference`, as with the doc_key `refs`

#### Scenario: A delete clears a prefixed setting reference
- **WHEN** a delete clears the prefixed setting `level` (`on_delete: clear`) and the effect "level 9 sets mode b" is declared
- **THEN** the document has level 9 and mode b below `settings`, and the applied effects name the target as with bare doc_keys

### Requirement: R21.9 The capacity of a list comes from its own place
The capacity of a position or id list SHALL come from the list's own place only. When several places of a layout store its record and the table path selects none of them, the list has no capacity from the file and a declared `capacity` is its limit (ADR 0057).

Tests: crates/rigpack-codec/src/edit_limits_tests.rs, crates/rigpack-spec/src/list_rule_tests.rs

#### Scenario: A second region does not limit the list
- **WHEN** a second region of the layout stores the record of a list with a count of 1 and the table path selects neither region
- **THEN** the list has no capacity from the file, `channels_get` reports none and an add to a list with room is applied

#### Scenario: A declared capacity on such a list
- **WHEN** the pack declares `capacity` on a list whose own place is not known, and an entry is added to a full list
- **THEN** the spec loads and the add is refused with the finding `table-full`

#### Scenario: A declared capacity on a list with its own place
- **WHEN** the pack declares `capacity` on a list with one counted place, or on a list whose path selects its counted place
- **THEN** the loader refuses the spec
