## Decisions (owner, 2026-12-26)

- Way (a): schema 1.1.0 and its pins arrived with PR #482. This change builds on it.
- `block_retry` reuses the `block_read` retry form and its retryable reasons (`timeout`, `short-answer`, `checksum`). A `nak` or an unexpected answer is never repeated.
- `enter_step` and `leave_step` are a pair. The schema enforces it.
- No ADR of its own: this design is enough.

## Machine

Phases: enter, prepare, blocks, leave. `Machine::mode` is `None` without an enter step, then `NotEntered`, `Entered` after the enter answer, `Leaving` once the leave frame is sent and `Left` after its answer. `Machine::leave_frame` returns the pack's leave frame for the declared leave step. Because the mode is `Entered` until the machine sends its own leave frame, the session core's existing leave rule covers a failure, an interrupt and a disconnect, and sends no second frame after a normal run. The machine emits the progress of the last block after its leave frame: an interrupt at a progress drops the rest of the batch, and the core sends no leave frame while the mode is `Leaving`.

## Loader

The loader checks what the schema does not: retry limit 1 to 8, `window_ms` above 0, step names that exist, and `schema_version` 1.1.0 or higher when any member is used. A machine whose hooks supply no enter or leave frame for a declared step is refused when it is built.
