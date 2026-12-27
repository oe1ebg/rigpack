## 1. Requirement

- [x] 1.1 Write the delta spec for R10.19
- [x] 1.2 Name the tests of both tiers on the Tests: line

## 2. Code and tests

- [x] 2.1 Send the declared leave frame once when an ending drops the machine's unsent leave frame
- [x] 2.2 Unit tests with scripted machines (interrupt at the progress, sent frame, re-lock, no leave frame in the batch)
- [x] 2.3 Integration test: interrupt at every progress of a read and of a backup read of a live write

## 3. Docs and log

- [x] 3.1 State the rule in `docs/SAFETY.md`, the module doc of the exchange and the doc of `Mode`
- [x] 3.2 Append the line for issue 489 to `openspec/notes.md`
- [x] 3.3 Validate and archive the change
