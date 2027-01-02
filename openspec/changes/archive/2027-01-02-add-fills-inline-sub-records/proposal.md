# An add fills the defaults of inline sub-records

Kit finding K20. `add_core` filled missing values only from the record's own fields, so `channels_add` on a list
whose record holds an inline sub-record failed with "the edited document does not build". The owner approved the
change without an issue.

## What changes

- table-edits: R21.13 (added): an add gives each doc_key field of the inline sub-records, at any depth, its default.
- Code: `add_core` walks the record and its inline sub-records. The skip rules and the "needs a value" error stay.
  A duplicate keeps the values of the source.
- Tests: the new behaviour, and three branches that had no test (the none value of a sorted add, the shared record
  through `channel_lists`, a negative number in `channels_set`).
- ADR 0056 is accepted by the owner (2026-12-30).
