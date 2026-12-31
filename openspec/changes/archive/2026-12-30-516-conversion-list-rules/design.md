## Decisions

See ADR 0058 (`docs/adr/0058-conversion-between-different-channel-lists.md`, proposed).

- A number map runs before the checks. A check drops an entry once, with its own note. Positions in the target list
  are given after the checks, so the target list has no empty entries.
- Over a template, a mapped list replaces the template's list as a whole. A key of a mapped entry without a mapped value,
  constant or fallback takes the default of its target field with a defaulted note. Without a default the conversion is
  refused and names the field. No value of a template entry is used by position.
- No new note codes: the drops use `entry-dropped`, the enum fallback `enum-unmapped`, the text rule `text-charset` and a
  calculated value without a source `field-missing`.
- Options reach the conversion through the new `Kit::convert_with_options`. The existing entry points keep their
  signatures.
