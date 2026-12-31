## ADDED Requirements

### Requirement: R5.19 A converted number is a step of the target field and inside its range
A number that a mapping or a calculated value writes to a number field SHALL be a step of the target scale, counted from its bias, and inside its range, whatever the schema version of the rule file. A value between two steps SHALL take the nearest step at or below it, else the lowest step at or above the minimum. A change SHALL give one out-of-range note with the source value and the result.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: A value between two steps
- **WHEN** a source value of 10.5 goes to a target field of whole steps
- **THEN** the result is 10 and the conversion gives one out-of-range note with 10.5 and 10 whose text does not say that the value is outside the range

#### Scenario: A minimum that is not a step
- **WHEN** a field has steps of 10 and the minimum 5, and the source value is 7
- **THEN** the result is 10 and the conversion gives one note

#### Scenario: A maximum that is not a step
- **WHEN** a field has steps of 10 and the maximum 25, and the source value is 30
- **THEN** the result is 20 and the one note holds 30

#### Scenario: A bias
- **WHEN** a field has the scale 5 and the bias 2, and the source value is 14
- **THEN** the result is 12 and the conversion gives one note

#### Scenario: Other values and the unset value
- **WHEN** a source value is not set, a number is for a field of a pack type, or a value is a constant, a fixed entry, a default, a template value or an enum value
- **THEN** the unset source gives the `unset_value` of the target with no note, the pack type is not rounded, and the other values are not changed by this rule

#### Scenario: The note of a secret field and the whole number
- **WHEN** a value of a secret field is limited, or a result is a whole number
- **THEN** the note holds no value, and the number is an integer in the result and the note (11, not 11.0)

#### Scenario: Any schema version
- **WHEN** a rule file declares schema 1.0.0 and maps 10.5 between two fields with the scale 0.5
- **THEN** the result is 10.5 and no note is given

## MODIFIED Requirements

### Requirement: R5.10 A conversion maps list numbers
A rule SHALL be able to hold one number map per source list. The map SHALL run before the acceptance checks and number each kept entry. The target list SHALL hold the mapped entries in ascending order, with no empty entries. Over a template, a mapped list SHALL replace the template's list, and a key without a value SHALL take the default of the target record.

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
A rule SHALL be able to give fixed values for keys of converted entries or for single paths, and fixed entries for a target list. A mapped value SHALL replace a constant, and a mapped entry a fixed entry with its number. A constant SHALL win over the defaults and the template and fill only converted entries. A fixed entry beyond the capacity SHALL be dropped with one note.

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

### Requirement: R5.15 A target integer can be calculated
A target integer SHALL be able to come from the first applicable source of an ordered list: a field, or a field plus or minus a second field or a constant, with an optional selector field for the sign. Operands SHALL come from one list: a field of the source, a whole number and a path outside a source list. The result SHALL go through the rule of R5.19.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: A sum by a selector
- **WHEN** a selector value maps to plus, another to minus and a third to nothing
- **THEN** the third entry takes the value of the next source in the list

#### Scenario: No source applies
- **WHEN** no source of a calculated value applies
- **THEN** the target keeps its default or the template's value and the conversion gives one field-missing note

### Requirement: R5.18 The loader checks the new conversion parts
The loader SHALL refuse a conversion rule whose new parts are inconsistent, with an error that names the rule key, and a new property of conversion schema 1.1.0 in a file that declares schema 1.0.x. A rule that is valid under 1.0.0 SHALL convert as before, except for the rounding and limit rule of R5.19.

Tests: crates/rigpack-spec/src/tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: An inconsistent rule
- **WHEN** two number map ranges overlap, a constant is outside its target field, a target field key is unknown, or a character set is empty
- **THEN** the rule does not load and the error names the rule key

#### Scenario: An old file
- **WHEN** a file that declares schema 1.0.0 holds a property of schema 1.1.0
- **THEN** it does not load and the error names the rule and the property
