## 1. Requirement

- [x] 1.1 Write the delta spec: R10.16 modified, R10.17, R10.18, R10.20 and R10.21 added
- [x] 1.2 Name existing tests of both tiers on the Tests: lines

## 2. Code and tests

- [x] 2.1 Make the `Marker` parts private, with accessors, an unresolved constructor and `RadioOwned::is_resolved`
- [x] 2.2 Add `same_declaration` for `Readback`, `OperatorSlot` and `RequestWrite`, with a test for every part
- [x] 2.3 Replace the radio-owned check with one check of eleven sections in the write driver, the restore write step and the live set
- [x] 2.4 Run the check again for the radio's identity before the backup is saved
- [x] 2.5 Return the restore declaration in `toypacketble`
- [x] 2.6 Unit and integration tests with doubles whose hook differs, for each section

## 3. Docs and log

- [x] 3.1 State the rules in `docs/SAFETY.md` and `docs/PACKS.md`
- [x] 3.2 Append the line for issue 483 to `openspec/notes.md`
- [x] 3.3 Validate and archive the change
