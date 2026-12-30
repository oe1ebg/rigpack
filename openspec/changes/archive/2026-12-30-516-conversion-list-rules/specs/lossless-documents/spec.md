## ADDED Requirements

### Requirement: R5.10 A conversion maps list numbers
A conversion rule SHALL be able to hold one number map for each source list. The map SHALL run before the acceptance checks and give each kept source entry its target number. The target list SHALL hold the mapped entries in ascending order of target number, with no empty entries. Over a template, a mapped list SHALL replace the template's list as a whole.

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

### Requirement: R5.11 A conversion accepts entries by range or by list
A rule filter SHALL also accept an entry by an inclusive integer range or by a list of values at a path of a source list. An entry whose value is outside the range, is not in the list, or is missing SHALL be dropped. The checks SHALL run in the order of the rule, and only the first check that fails SHALL drop the entry and give its one note.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: An entry fails two checks
- **WHEN** an entry fails a range check and a list check
- **THEN** the conversion gives one entry-dropped note, from the first check in rule order

### Requirement: R5.12 A conversion gives fixed values and fixed entries
A rule SHALL be able to give fixed values for keys of every converted entry of a target list or for single target paths, and fixed entries for a target list. A value mapped from the source SHALL replace a constant at the same key. A mapped entry SHALL replace a fixed entry with the same number. A constant SHALL win over the target's defaults and the template's value.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: A constant and a mapped value
- **WHEN** a mapping and a constant name the same key
- **THEN** the result holds the mapped source value

### Requirement: R5.13 An enum map has a fallback
An enum map SHALL be able to name one fallback target value for every source value without a partner. The conversion SHALL use the fallback and give an enum-unmapped note. Without a fallback, the target keeps its default or the template's value.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: An unmapped enum value
- **WHEN** a source value has no partner and the mapping has a fallback
- **THEN** the result holds the fallback and the conversion gives one enum-unmapped note

### Requirement: R5.14 A text mapping has a text rule
A text mapping SHALL be able to change the text to upper case and to limit it to a declared set of characters, before the length cut. A character outside the set is removed. A text that the rule changes SHALL give one text-charset note, and the length cut SHALL keep its text-truncated note.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: A name that the rule changes and the cut shortens
- **WHEN** a name is changed by the text rule and is also too long
- **THEN** the conversion gives one text-charset note and one text-truncated note

### Requirement: R5.15 A target integer can be calculated
A target integer SHALL be able to come from the first applicable source in an ordered list of sources. A source is a field, or a field plus or minus a second field or a constant, with an optional selector field for the sign. The result SHALL go through the target range.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: A sum by a selector
- **WHEN** a selector value maps to plus, another to minus and a third to nothing
- **THEN** the third entry takes the value of the next source in the list

#### Scenario: No source applies
- **WHEN** no source of a calculated value applies
- **THEN** the target keeps its default or the template's value and the conversion gives one field-missing note

### Requirement: R5.16 A rule gives note texts
A rule SHALL be able to give the note text of a number map drop, an acceptance check, an enum fallback, a text rule and a calculated value that does not apply, with a placeholder `{value}`. Without a rule text the conversion SHALL use its own text. A note of a secret field SHALL have null from and to values, and no text SHALL hold its value.

Tests: crates/rigpack-codec/src/convert_tests.rs, crates/rigpack-codec/src/notes_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: Three equal drops
- **WHEN** three entries are dropped for the same reason with a rule text that has no entry index
- **THEN** the summary holds that text once, ending in ' (3 entries)'

#### Scenario: A secret value
- **WHEN** a rule text has the placeholder and the source field is secret
- **THEN** the note has null from and to values and its text does not show the value

### Requirement: R5.17 A conversion takes the options of the target pack
A conversion SHALL take the options of the target pack, check them as export and import do, and pass them to the build from defaults and to the merge into a template. The library, the CLI, the MCP convert tool, Python and JS SHALL take them, and `Kit::convert` and `Kit::convert_by_key` SHALL keep their signatures and use the defaults.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: A region option
- **WHEN** a conversion runs with the pack option region b
- **THEN** its result differs from the result with the default region

#### Scenario: An unknown option
- **WHEN** a conversion names an option that the target pack does not declare
- **THEN** it is a request error that names the option

### Requirement: R5.18 The loader checks the new conversion parts
The loader SHALL refuse a conversion rule whose new parts are inconsistent, with an error that names the rule key, and a new property of conversion schema 1.1.0 in a file that declares schema 1.0.x. A rule that is valid under 1.0.0 SHALL convert as before.

Tests: crates/rigpack-spec/src/tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: An inconsistent rule
- **WHEN** two number map ranges overlap, a constant is outside its target field, a target field key is unknown, or a character set is empty
- **THEN** the rule does not load and the error names the rule key

#### Scenario: An old file
- **WHEN** a file that declares schema 1.0.0 holds a property of schema 1.1.0
- **THEN** it does not load and the error names the rule and the property
