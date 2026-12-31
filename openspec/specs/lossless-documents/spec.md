# lossless-documents Specification

## Purpose

A lossless document holds everything a file holds, so the kit can rebuild the exact bytes from it. This capability also covers the tools that work on documents: YAML, diff, dump and normalisation.

## Requirements

### Requirement: R5.1 A file is a gap-free tiling of regions
A file SHALL be a gap-free tiling of regions of the kinds `structure`, `decoded`, `unused`, `zero` and `unknown`. See [ARCHITECTURE](../../../docs/ARCHITECTURE.md).

Tests: crates/rigpack-spec/src/tests.rs, crates/rigpack-codec/src/check/accounting_tests.rs, packs/toypacket/tests/integration/main.rs

#### Scenario: Regions tile every image
- **WHEN** the regions of every `toypacket` image fixture are listed
- **THEN** they cover the file with no gap and no overlap

#### Scenario: A gap in the regions
- **WHEN** a layout has a gap before one of its regions
- **THEN** the spec is refused, and the check reports a structure finding at run time

### Requirement: R5.2 Undecoded bits are kept as unknown_hex
Undecoded bits SHALL be kept as `unknown_hex`.

Tests: crates/rigpack-codec/src/format/walker_tests.rs

#### Scenario: Unknown bytes survive
- **WHEN** a file with non-zero bytes in an `unknown` range is exported and built again
- **THEN** the document holds those bytes as `unknown_hex` and the built file has them back

### Requirement: R5.3 Documents are JSON values
A document SHALL be a JSON value that follows the document schema. See [document schema](../../../spec/schema/document.schema.json).

Tests: crates/rigpack-codec/src/document.rs, crates/rigpack-codec/src/doc_schema_tests.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: Exports follow the schema
- **WHEN** every `toyclone` fixture is exported, plain and lossless
- **THEN** each export validates against the generated document schema of its format

#### Scenario: Lossless keys on request
- **WHEN** an export is made without the lossless option
- **THEN** the document has no lossless keys

### Requirement: R5.4 YAML conversion
The kit SHALL convert a document to YAML and back, with a deterministic layout.

Tests: crates/rigpack-codec/src/yaml.rs, crates/rigpack-cli/tests/integration/schema.rs

#### Scenario: A document survives YAML
- **WHEN** a document is written as YAML and read again
- **THEN** the value equals the original, including text that could be misread as a number

### Requirement: R5.5 Diff by meaning
The kit SHALL diff two documents by meaning: it names each difference by path and matches list elements by slot or name, not by position.

Tests: crates/rigpack-codec/src/diff.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: One known edit
- **WHEN** two `toyclone` fixtures differ in one channel name
- **THEN** the diff lists exactly that edit, with its path and the old and new value

#### Scenario: Identical documents
- **WHEN** a document is compared with itself
- **THEN** the diff has no difference

### Requirement: R5.6 Dump
The kit SHALL dump a file as a hex dump, as a list of its regions and as the decoded fields of one region.

Tests: crates/rigpack-codec/src/dump_tests.rs

#### Scenario: Regions are listed
- **WHEN** a `toyclone` image is dumped by region
- **THEN** each region is listed with its offset and size

### Requirement: R5.7 Normalisation
The kit SHALL normalise a document by the rules of the pack, and report a note for each value it changes.

Tests: crates/rigpack-codec/src/normalise.rs, packs/toyclone/tests/integration/main.rs

#### Scenario: A value moves to the grid
- **WHEN** a value lies between two steps of a normalisation rule
- **THEN** it becomes the nearest step and the report holds a note

### Requirement: R5.8 Parse then build is byte-identical
For every synthetic fixture, `parse -> build` SHALL give the same bytes.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/main.rs, crates/rigpack-codec/src/pack_tests.rs

#### Scenario: Every fixture rebuilds
- **WHEN** each file of `conformance/toyclone/files/` is parsed and built
- **THEN** the built bytes equal the file

### Requirement: R5.9 Lossless export then import is byte-identical
For every synthetic fixture, `export(lossless) -> import -> build` SHALL give the same bytes.

Tests: packs/toyclone/tests/integration/main.rs, packs/toypacket/tests/integration/main.rs, crates/rigpack-codec/src/pack_tests.rs

#### Scenario: Every fixture survives the document
- **WHEN** each file of `conformance/toypacket/files/` is exported lossless, imported and built
- **THEN** the built bytes equal the file

#### Scenario: An edit in the document
- **WHEN** one value of the lossless document changes and the document is imported and built
- **THEN** the built file differs from the original only in that value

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

### Requirement: R5.11 A conversion accepts entries by range or by list
A rule filter SHALL also accept an entry by an inclusive integer range or by a list of values at a path of a source list. An entry whose value is outside the range, is not in the list, or is missing SHALL be dropped. The checks SHALL run in the order of the rule, and only the first check that fails SHALL drop the entry and give its one note.

Tests: crates/rigpack-codec/src/convert_tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: An entry fails two checks
- **WHEN** an entry fails a range check and a list check
- **THEN** the conversion gives one entry-dropped note, from the first check in rule order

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
A target integer SHALL be able to come from the first applicable source of an ordered list: a field, or a field plus or minus a second field or a constant, with an optional selector field for the sign. Operands SHALL come from one list: a field of the source, a whole number and a path outside a source list. The result SHALL go through the rule of R5.19.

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
The loader SHALL refuse a conversion rule whose new parts are inconsistent, with an error that names the rule key, and a new property of conversion schema 1.1.0 in a file that declares schema 1.0.x. A rule that is valid under 1.0.0 SHALL convert as before, except for the rounding and limit rule of R5.19.

Tests: crates/rigpack-spec/src/tests.rs, packs/toyclone/tests/integration/convert.rs

#### Scenario: An inconsistent rule
- **WHEN** two number map ranges overlap, a constant is outside its target field, a target field key is unknown, or a character set is empty
- **THEN** the rule does not load and the error names the rule key

#### Scenario: An old file
- **WHEN** a file that declares schema 1.0.0 holds a property of schema 1.1.0
- **THEN** it does not load and the error names the rule and the property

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

