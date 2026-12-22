## 1. Tests

- [x] 1.1 Tool test of the public API and of the environment reads of every kit crate (R7.8)
- [x] 1.2 Tool test that every toy test of a covered matrix row exists, and the five corrected matrix entries (R11.12)
- [x] 1.3 Codec unit tests: a mixed document and the export of a file built from a secret in clear (R20.1, R20.5, R20.7)
- [x] 1.4 Toyclone integration tests of the same two cases over the secret fixtures (R20.1, R20.5, R20.7)
- [x] 1.5 Kit CLI integration test of the outputs of export, check, read with the wire log and a dry-run write (R20.6)

## 2. Requirements

- [x] 2.1 Write the delta specs for pack-interface, synthetic-packs, tests-coverage and secret-fields
- [x] 2.2 Apply the deltas to the capability specs
- [x] 2.3 Append the owner decision on secrets in clear to `openspec/notes.md`
- [x] 2.4 Run `just reqs-validate` and `tools/ci.sh`, then archive the change
