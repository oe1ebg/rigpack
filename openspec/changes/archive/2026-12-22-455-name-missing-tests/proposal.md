# Add the tests that R7, R11, R16 and R20 name, and state the import of a secret in clear

## Why

The baseline proposal lists requirements whose `Tests:` line names no test that proves the rule (R7.8, R11.12, R16.5, R20.6), and an import rule that the code has and no requirement states (a secret held as a plain value). The code does not change. The tests and the requirement text do.

## What changes

- R7.8: a tool test scans the public API of every kit crate and binding for a spec, a dictionary, a pack object or an allowlist, and every kit crate source for an environment-variable read. A new scenario states the scan.
- R11.12: a tool test checks that every test that a covered row of the capability matrix names exists. Five matrix entries named renamed tests and are corrected in `docs/CAPABILITIES.md`.
- R16.5: removed (owner decision 2026-12-22). No check measures the limit, and wall time depends on the machine and on a cold build.
- R20.1, R20.5, R20.6: tests in the codec unit tier, the toyclone integration tier and the kit CLI integration tier. R20.5 gets a scenario for a document with one secret in clear and one redacted. R20.6 searches the outputs of export, check, read with the wire log and a dry-run write.
- R20.7 (new): import accepts a secret held as a plain value, with no secrets source (owner decision 2026-12-22, logged in `openspec/notes.md`).

## Impact

Tests, one tool test, the matrix doc and the requirements. No code of the kit changes. The wire log of a clone read records raw block bytes, so it holds the lock code in its encoded form, as the image does. R20.6 searches it for the value as text only; masking it would change rigpack-io and is a separate change.
