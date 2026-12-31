# Finish the id_key list: error texts, loader check, tests

Issue 526, corrections of the pull request that added the `id_key` list. The behaviour of that change stays. This
change makes the request errors of a refused number name the list, the number and the range, and the loader refuses an
`id_key` that an inline sub-record also uses as a document key. It adds the tests that the review asked for.

## What changes

- table-edits: R21.10 (modified): the loader also refuses an `id_key` equal to the doc_key of a field of an inline
  sub-record.
- Code: one function makes the error text of a refused number; `IdKey::size` saturates; the doc comment of
  `stored_count_of_table` states the rule of ADR 0059.
- Tests: the shared record with equal counts, an add to the second table, a declared capacity on a shared record, the
  `none` values of a reference in add and duplicate, conversion with fixed entries in the new forms, and an entry
  outside the range.
