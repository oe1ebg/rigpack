## Why

Repair of the prepared read (issues 492 and 506). When the run is interrupted while the connect answer is awaited and the answer then arrives, the machine still sent the enter, prepare and leave frames. A hook that gave a connect frame at the build and none at the start made the machine skip the declared connect step.

## What changes

- After an accepted connect answer the machine reports a progress point before its next frame. The session core finds the interrupt there, and only the connect frame goes out.
- A declared connect step is never skipped: a hook mismatch at the start of the run ends the run with a pack error at `prepared_read` before any frame (the driver maps the machine's failure at that region).
- R8.10 states every rule of its scenarios again in its main sentence. R8.12 gets scenarios for the late answer, the vanishing hook and the window limit, and states the order of unlock and connect steps and the timing of the hook check.
- `docs/SAFETY.md` and `docs/PACKS.md` state the limits of the window.
- The gate and the session core pump do not change.

## Impact

Safety path (R10, G3): the owner approved the specification on 2026-12-28.
