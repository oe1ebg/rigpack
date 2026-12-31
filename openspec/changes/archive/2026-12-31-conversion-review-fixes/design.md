## Decisions

See ADR 0058 (`docs/adr/0058-conversion-between-different-channel-lists.md`, proposed).

- The record of a target list is the counted region of the target format that holds the fields the rule writes into
  `list[]`, with its sub-records. When no counted region names it, the records of those fields stand for it.
- The converted entries of a target list are the places of source entries that no filter, map or capacity check dropped,
  and the places of mapped entries. Fixed entries are not converted entries.
- A fixed entry beyond the capacity gives the same entry-dropped note as a mapped entry beyond it, with the list and the
  capacity in its text.
