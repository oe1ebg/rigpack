## MODIFIED Requirements

### Requirement: R5.10 A conversion maps list numbers
A rule SHALL hold one number map per source list. The map SHALL run before the acceptance checks and number each kept entry. The target list SHALL hold the mapped entries in ascending order, with no empty entries. Over a template, a mapped list SHALL replace the template's list, and a key without a value SHALL take the default of the target list's own record.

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

#### Scenario: A default of a mapped entry
- **WHEN** a mapped entry lacks a value for a key
- **THEN** the key takes the default of the field of the record of the target list itself, never of a same-named field of another list. That record is the counted region of the target format whose record, with its sub-records, holds the fields that the rule writes into the list; when no such region, or more than one, holds them, the records of those fields stand for it

#### Scenario: A mapped list over a template
- **WHEN** a mapped list is converted over a template whose list has more entries
- **THEN** the target list holds only the mapped entries (a list of a fixed count is filled up with default entries), no value of a template entry appears in them, and a key without a mapped value takes the default of its target field with a defaulted note

#### Scenario: A source without the list
- **WHEN** the source has no list that a map names
- **THEN** the template's list stays

### Requirement: R5.12 A conversion gives fixed values and fixed entries
A rule SHALL give fixed values for keys of every converted entry of a target list or for single paths, and fixed entries for a target list. A mapped value SHALL replace a constant, and a mapped entry SHALL replace a fixed entry with its number. A constant SHALL win over the defaults and the template, and fill only converted entries. A fixed entry beyond the capacity SHALL be dropped with one note.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: A constant and a mapped value
- **WHEN** a mapping and a constant name the same key
- **THEN** the result holds the mapped source value

#### Scenario: A constant fills only converted entries
- **WHEN** a filter or a map drops a source entry and a constant names a key of the list
- **THEN** the place of that entry takes no constant, and the only note for it is the entry-dropped note

#### Scenario: A fixed entry beyond the capacity
- **WHEN** a fixed entry has a position beyond the capacity of the target list
- **THEN** the result holds the capacity and the conversion gives one entry-dropped note that names the list and the capacity
