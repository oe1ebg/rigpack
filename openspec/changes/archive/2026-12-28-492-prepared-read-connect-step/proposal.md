## Why

Protocol schema 1.3.0 admits `connect_step` and `discard_ms` in `prepared_read`, but the loader refuses them (issue 492). A radio that needs a first exchange or old bytes dropped before the read cannot be declared.

## What changes

- The prepared read sends the connect frame first, once, with the connect step's own timeout. A failed connect step ends the run before the enter frame, with no enter and no leave frame; the mode is never entering during it.
- `discard_ms` is the longest time of a window before the first frame, by the drain that `block_retry` uses. The session core does not change. No purge control is used, so it works on serial and USB packet links.
- `PreparedHooks` gets `connect_frame` and `connect_answer`, with defaults. The machine compares hooks and declaration in both directions.
- R8.10 is modified, R8.12 is added. R10.16, R10.20 and R10.23 stay as they are. No gate rule, allowlist or schema changes. No ADR.

## Impact

Safety path (R10, G3): the owner approved the specification on 2026-12-28.
