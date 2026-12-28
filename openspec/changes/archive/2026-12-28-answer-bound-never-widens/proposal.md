## Why

Review of the change for R10.22 found a fault. Identify and the restart probe of a restore run use the gate of the empty session. When their machine reports an answer bound, the session core rebuilt the pack's normal read gate, and that gate can admit a block read. A report must only narrow a gate.

## What changes

- A rebuilt gate of an identify session or a restart probe is the empty-session read gate again.
- A rebuilt read gate keeps the target, the opt-ins (including the extra read-only opt-in), the subscriptions and the per-run secret marker. The rate-search probe and the write path ignore the report.
- Two reports of one bound before the take keep the smaller value (`Core::report_answer_bound`).
- R10.22 states that the narrowed bound gates the rest of the batch, with scenarios for the three rules above.
- `docs/PACKS.md` states that the size is the highest end address. A changelog entry and a note in `openspec/notes.md`.
- ADR 0054 stays proposed.

## Impact

Safety path (R10, G3). The owner approved this order on 2026-12-28.
