# 0058. Conversion between radios whose channel lists differ

**Status:** proposed
**Date:** 2026-12-30

## Context

A conversion rule (ADR 0018) maps a source list to a target list by position and a field by field. Two radios can
number their channels differently, have fixed entries, accept other values, name enum values differently, hold other
characters in a name or store a frequency as a sum of two fields. Conversion schema 1.1.0 declares optional parts for
this. The kit has to run them, and a conversion has to take the options of the target pack (ADR 0047).

## Decision drivers

- A conversion never refuses without a reason and never drops an entry without a note.
- A value of a source never reaches a note of a secret field.
- The mapped list is the truth of the target: no value of a template entry may appear in it by position.
- A rule that is valid under schema 1.0.0 converts as before, except for the rounding and limit rule of R5.19: a number
  that a mapping or a calculated value writes is a step of the target field and inside its range, under every schema
  version.
- The kit holds no radio facts: rules are pack data.

## Considered options

1. **Run the parts in a fixed order, drop after the number map, place after the checks. Chosen.**
2. **Place the entries first and let a check leave an empty entry.** Rejected: the target list would have gaps.
3. **Fill the keys of a mapped entry from the template entry at the same position.** Rejected: a value of another
   channel would appear in a mapped entry.

## Decision

Option 1.

- The number map runs first. A source entry outside every range or without a number, and a second entry with a target
  number that an earlier one has, is dropped with one `entry-dropped` note.
- The checks of `filters` run in the order of the rule. The first check that fails drops the entry and gives its one
  note.
- The positions in the target list are the ranks of the target numbers among the entries that stay and the fixed
  entries that no mapped entry replaces. The capacity check uses these positions.
- Over a template, a mapped list replaces the template's list as a whole. A key without a value takes the default of its
  target field (the field of the record of the target list, never of another counted list) with a `defaulted` note, or the conversion is refused and names the field. Without a source list, the
  template's list stays. The import refuses a list that is shorter than the region count, so the mapped list is padded
  with default-only entries up to the region count. No entry of the template's list is kept.
- A constant gives a key of a converted entry that the source does not map. A value from the source replaces it. The place
  of a dropped entry takes no constant. A fixed entry beyond the capacity gives one `entry-dropped` note.
- A calculated integer takes the first source that applies and goes through the target range. No source: a
  `field-missing` note.
- The loader accepts for a constant and a fixed entry every value form that a document can hold (a number in the
  range, an array for a counted field, the zero and unset values, text as a string, hex or null, an enum name or code,
  the enum names of a `value_select`); it refuses a wrong type, and a `bytes` field takes a hex string only. A fixed entry
  key without a spec field loads and goes to the pack.
- A calculated integer may take operands from one list and from paths outside a list. The loader refuses operands from
  different lists, a first source outside the list of another operand, and a list operand with a target outside a list.
- The text rule changes the case and removes the characters outside the declared set, before the length cut. It gives
  one `text-charset` note. `replacement` keeps its meaning.
- No new note code is added. A note text from the rule may hold `{value}`; for a secret field the placeholder is
  replaced by a fixed text.
- `Kit::convert_with_options` takes the options. `Kit::convert` and `Kit::convert_by_key` keep their signatures.

## Consequences

- Rules for lists that differ are pack data; the kit holds no list facts.
- A file that declares schema 1.0.x and uses a new property is refused at load.
- A conversion over a template with a mapped list may give a shorter list than the template had.
