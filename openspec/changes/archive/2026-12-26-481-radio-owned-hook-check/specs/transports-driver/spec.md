## ADDED Requirements

### Requirement: R10.16 The radio-owned hook must match the dictionary
Before any line opens, also in a dry run, the write driver SHALL compare the radio-owned declaration that the pack's `DriverPack::radio_owned()` returns with the `radio_owned` section of the pack's `GatePack::PROTOCOL` dictionary, in both directions (sets, parts, masks, markers and write kinds), and leave out the resolved marker position. A difference SHALL end the run with a `pack` error that names `radio_owned`, with no line opened, no backup saved and no frame sent. A restore's write step SHALL go through the same check. No option, binding, client or environment variable SHALL turn the check off. See docs/SAFETY.md.

Tests: crates/rigpack-io/src/tests/owned_hook.rs, crates/rigpack-io/tests/integration/owned_hook.rs, crates/rigpack-io/src/driver/restore_tests.rs, crates/rigpack-cli/tests/integration/radio.rs, crates/rigpack-proto/src/tests/preserve.rs

#### Scenario: A hook that the pack leaves empty is refused
- **WHEN** a pack whose dictionary declares `radio_owned` does not implement `radio_owned()` and a write runs, live or as a dry run
- **THEN** the run ends with a `pack` error that names `radio_owned`, no line opens, no backup is saved and no frame is sent

#### Scenario: A hook that differs from the dictionary is refused
- **WHEN** the hook returns an extra set or part, a changed mask or marker, or leaves out a set or a write kind that the dictionary declares
- **THEN** the run is refused in the same way

#### Scenario: A hook with a declaration where the dictionary has none is refused
- **WHEN** the hook returns a declaration and the dictionary has no `radio_owned` section
- **THEN** the run is refused in the same way

#### Scenario: A restore with a differing hook is refused
- **WHEN** a restore, live or as a dry run, uses a pack whose hook differs from its dictionary
- **THEN** the write step ends with an error that names `radio_owned` and no write frame is sent

#### Scenario: A matching hook writes as before
- **WHEN** the hook equals the dictionary except for the resolved marker positions
- **THEN** the gate, the image policy, the merge, the dry-run plan and its digest, the report and the read-back are those of a pack without the check
