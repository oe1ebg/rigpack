## MODIFIED Requirements

### Requirement: R5.10 A conversion maps list numbers
A conversion rule SHALL be able to hold one number map for each source list. The map SHALL run before the acceptance checks and give each kept source entry its target number. The target list SHALL hold the mapped entries in ascending order of target number, with no empty entries. Over a template, a mapped list SHALL replace the template's list as a whole, and a key of a mapped entry without a value SHALL take its default from the field of the record of the target list itself (the counted region that the list path names, and its sub-records), never from a field with the same document key in another counted list.

Tests: crates/rigpack-codec/src/convert_tests.rs, crates/rigpack-spec/src/tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: Two ranges of a list with gaps
- **WHEN** a source list whose numbers have gaps is converted with a map of two ranges
- **THEN** the target entries hold the mapped numbers in ascending order, with no empty entries, and an entry above the last range gives one entry-dropped note

#### Scenario: Entries without a place
- **WHEN** a source entry is outside every range, has no number, or has a target number that an earlier entry has
- **THEN** it is dropped with one entry-dropped note, and the first entry with a number stays

#### Scenario: The capacity uses the mapped list
- **WHEN** a source list is longer than the target capacity and its mapped list fits
- **THEN** the conversion gives no capacity note

#### Scenario: A mapped list over a template
- **WHEN** a mapped list is converted over a template whose list has more entries
- **THEN** the target list holds only the mapped entries (a list of a fixed count is filled up with default entries), no value of a template entry appears in them, and a key without a mapped value takes the default of its target field with a defaulted note

#### Scenario: A source without the list
- **WHEN** the source has no list that a map names
- **THEN** the template's list stays

### Requirement: R5.12 A conversion gives fixed values and fixed entries
A rule SHALL be able to give fixed values for keys of every converted entry of a target list or for single target paths, and fixed entries for a target list. A value mapped from the source SHALL replace a constant at the same key. A mapped entry SHALL replace a fixed entry with the same number. A constant SHALL win over the target's defaults and the template's value, and it SHALL fill only converted entries: the place of a source entry that a filter or a map dropped takes no constant. A fixed entry beyond the capacity of the target list SHALL be dropped with one entry-dropped note that names the list and the capacity.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: A constant and a mapped value
- **WHEN** a mapping and a constant name the same key
- **THEN** the result holds the mapped source value

#### Scenario: A constant and a dropped entry
- **WHEN** a filter drops a source entry and a constant names a key of the list
- **THEN** the place of that entry takes no constant, and the only note for it is the entry-dropped note

#### Scenario: A fixed entry beyond the capacity
- **WHEN** a fixed entry has a position beyond the capacity of the target list
- **THEN** the result holds the capacity and the conversion gives one entry-dropped note that names the list and the capacity
