# 0059. A list number that the format gives, and no list limit from a shared place

**Status:** proposed
**Date:** 2026-12-31

## Context

Issue 526. Two kinds of radio lists need rules that the kit lacks.

1. A radio file stores a list as fixed places, and the place gives the entry its number. No field of the entry holds the
   number. A reference to the list (a setting that names an entry) holds that number. The identity `id` of ADR 0016
   needs a field of the record that holds the id, so such a list had no identity.
2. ADR 0057 decided that a list takes its capacity from its own place. It says: "When the path selects none and several
   places are left, no place is the own one unless all of them have the same count." When two tables name one record,
   places of the same count then limit both tables, although neither place belongs to one of them.

## Decision drivers

- A format that numbers its places must add, duplicate and delete an entry by that number.
- The kit holds no radio facts: the number range comes from the pack's spec.
- A change after the 1.0 freeze (ADR 0041) is additive.

## Considered options

1. A field of the record that holds the number, with `id_field`. The file has no such field, so a format would invent a
   stored field. Rejected.
2. An `id_key` of the table: the document key that holds the number, and the range of the list. **Chosen.**
3. Keep the ADR 0057 sentence and let a pack declare `capacity`. A declared capacity does not remove the wrong limit
   when the places have the same count. Rejected.

## Decision

- The `id_key` (`key`, `min`, `max`, both inclusive; fields schema 1.5.0) extends the `id` identity of ADR 0016, where
  the number is a field of the record. A table with identity `id` declares exactly one of `id_field` and `id_key`. The
  size of the range is the capacity of the list. The format gives each entry its number under the key, and the import of
  the format takes the number from this key before any key that the format derives from it.
- A number is free when it is in the range and not in use. An explicit number needs only to be free. The number that the
  kit chooses is the smallest free number that is no `none` value of a reference. An entry whose number is outside the
  range is no used place. A move is a request error, because the format places an entry by its number. A delete keeps
  the numbers of the other entries.
- After an add, the returned document is the document of the returned file, so a value that the format derives from the
  number (a label) is in the result.
- This ADR replaces the sentence of ADR 0057 quoted above. When the table path selects no place of a record, a remaining
  place is the own place of the table only when no other table names the record. This also holds when several places
  with the same count remain. A place that the table path selects stays the own place. ADR 0057 stays unedited.

## Consequences

- A table that changes from `position` to `id` with `id_key` changes what `slot` and `at` mean: they are numbers.
- A list without an own place has no capacity from the file, and a declared `capacity` is its limit. A build that does
  not fit gives an error and no bytes.
- ADR 0058 (conversion) names the exception for the rounding and limit rule of conversion (R5.19).
