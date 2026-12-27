# Design

The decision is [ADR 0053](../../../../docs/adr/0053-configuration-over-a-base-image.md). This change does not restate it.

- One kit function filters the plain export, driven by the `tables` of the pack. Pack code holds no filter.
- The batch check lives once in the edit core. Apply and the single edits use it.
- The refusal of a short slot table runs before the merge. `merge_value` and the merge rules do not change.
- Owner decision of 2026-12-27: over a template, a short slot table is refused only when any entry carries the identity key `index`. A short table with no key in any entry keeps the positional merge. `Kit::import` without a template refuses every short slot table.
