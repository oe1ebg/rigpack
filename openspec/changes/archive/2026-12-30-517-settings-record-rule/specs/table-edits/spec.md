## MODIFIED Requirements

### Requirement: R21.7 A setting is named by its path below settings
A setting SHALL be named by its path below `settings`: `settings.<path>` and `<path>` of a field of a settings record name one setting. A record SHALL be a settings record unless a table, a counted region or a field with a doc_key holds it, or it is inline in one of these; the loader SHALL compute this once (ADR 0057).

Tests: crates/rigpack-codec/src/edit_api_tests.rs, crates/rigpack-spec/src/tests.rs

#### Scenario: Both spellings
- **WHEN** a setting has the doc_key `settings.level` and the document holds it below `settings`
- **THEN** `settings_get` lists it as `level` and `settings_set` of `level` gives the same bytes as for the doc_key `level`

#### Scenario: A tagged reference with a prefixed tag field
- **WHEN** a reference of the setting `level` is tagged by a field with the doc_key `settings.mode`, and `level` is set to an entry that is not live
- **THEN** the edit is refused with `dangling-reference` and no bytes are built, as with the doc_keys `level` and `mode`

#### Scenario: A tag field named by its setting name
- **WHEN** the tag field of a reference of a setting has the doc_key `settings.mode` or `mode`
- **THEN** `settings_get` gives the same references and a change of the tag alone gives the same refusal text

#### Scenario: A field of a settings record wins a name
- **WHEN** two fields give one setting name
- **THEN** the field of a record named settings wins, else the first field

#### Scenario: A table row with prefixed doc_keys
- **WHEN** the doc_keys of a table record start with `settings.` and a condition locks one of its fields
- **THEN** `channels_set` of the locked field is refused with `field-not-editable`, a declared side effect of a row field fires, and the loader refuses a reference at `rows.*.settings.freq` whose field has the doc_key `settings.freq`, as before

### Requirement: R21.8 A grouped setting follows the rules of settings
A grouped setting (path `settings.<group>.<name>`) SHALL be read and set by `<group>.<name>` and follow the rules of other settings, with the prefix `settings.` once in a path. A prefixed setting SHALL follow the rules of the bare doc_key. The stale tail of a counted list SHALL be found by the last segment of the list path (ADR 0057).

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

#### Scenario: The stale tail of a counted list
- **WHEN** a counted list with `count_from`, two live elements and one stale byte is set, or an element is dropped by a delete, for the doc_keys `refs`, `settings.refs`, `audio.refs` and `settings.audio.refs`
- **THEN** the edit gives the same bytes for each doc_key and is not refused because the edited document does not build

#### Scenario: A delete clears a prefixed setting reference
- **WHEN** a delete clears the prefixed setting `level` (`on_delete: clear`) and the effect "level 9 sets mode b" is declared
- **THEN** the document has level 9 and mode b below `settings`, and the applied effects name the target as with bare doc_keys

