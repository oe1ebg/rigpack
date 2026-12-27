## MODIFIED Requirements

### Requirement: R10.16 Every declaration hook must match the dictionary
Before any line opens, also in a dry run, the driver SHALL compare each declaration hook of the pack with its section of `GatePack::PROTOCOL`, in both directions, for the identity of the run, with one check. The sections are `radio_owned`, `minimum_firmware`, `readback`, `generated`, `request_write`, `operator_values`, `live_set`, `variant_set`, `model_compatibility` and `restore`. The compare SHALL cover every part of a declaration, except what the pack adds from its own spec: the layout of `Readback` and the resolved marker position. A difference, or a dictionary that does not load, SHALL end the run with a `pack` error that names the section, with no line opened, no backup saved and no frame sent. The check SHALL run for a write, for a restore's write step and for a live set, and again before the backup is saved when the radio's identity differs from the image's. See docs/SAFETY.md.

Tests: crates/rigpack-io/src/tests/declaration_hooks.rs, crates/rigpack-io/src/tests/declaration_hooks_packets.rs, crates/rigpack-io/src/tests/owned_hook.rs, crates/rigpack-io/tests/integration/owned_hook.rs, crates/rigpack-io/src/driver/restore_tests.rs, crates/rigpack-cli/tests/integration/radio.rs, crates/rigpack-proto/src/tests/preserve.rs, crates/rigpack-proto/src/tests/readback.rs, crates/rigpack-proto/src/tests/operator_value.rs, crates/rigpack-proto/src/tests/request_write.rs, packs/toypacket/src/radio_tests.rs

#### Scenario: A hook that the pack leaves at its default is refused
- **WHEN** a pack whose dictionary declares a section does not implement the hook of that section and a write runs, live or as a dry run
- **THEN** the run ends with a `pack` error that names the section, no line opens, no backup is saved and no frame is sent

#### Scenario: A hook that differs from the dictionary is refused
- **WHEN** a hook returns an extra entry, a changed part, or leaves out an entry that the dictionary declares
- **THEN** the run is refused in the same way

#### Scenario: A hook with a declaration where the dictionary has none is refused
- **WHEN** a hook returns a declaration and the dictionary has no such section
- **THEN** the run is refused in the same way

#### Scenario: A restore or a live set with a differing hook is refused
- **WHEN** a restore, or a live set, live or as a dry run, uses a pack whose hook differs from its dictionary
- **THEN** the restore's write step, or the live set, ends with a `pack` error that names the section, and no frame is sent

#### Scenario: A protocol text that does not load is refused
- **WHEN** the protocol text of a pack does not load and a write, a restore or a live set runs
- **THEN** the run ends with a `pack` error before any line opens

#### Scenario: The radio's identity differs from the image's
- **WHEN** the hooks match the dictionary for the image's identity and differ for the radio's identity
- **THEN** the run ends with a `pack` error after the backup read and before the backup is saved

#### Scenario: A matching pack runs as before
- **WHEN** every hook equals its section of the dictionary
- **THEN** the gate, the image policy, the merge, the dry-run plan and its digest, the report and the read-back are those of a pack without the check

## ADDED Requirements

### Requirement: R10.17 Nothing turns the declaration check off
No option, binding, client or environment variable SHALL turn the declaration check of R10.16 off, and no test-only switch SHALL turn it off in a product build. A test double SHALL pass the check because its protocol text matches its hooks.

Tests: crates/rigpack-io/src/tests/declaration_hooks.rs, crates/rigpack-io/src/tests/owned_hook.rs

#### Scenario: The check has no switch
- **WHEN** the driver options, the CLI, the MCP server and the Python and wasm bindings are searched for an option that skips the check
- **THEN** none exists, and a double whose hook differs from its protocol text is refused in a dry run and in a live run

### Requirement: R10.18 A radio-owned marker position is set only by resolve
The resolved position of a radio-owned marker SHALL be private to rigpack-proto. Only `RadioOwned::resolve(spec)` SHALL set it, from the pack's spec. Code outside the crate SHALL be able to read a marker but not to set its position or to change a resolved marker's parts, and a marker built outside the crate SHALL have no position. The driver check SHALL refuse a `radio_owned` hook that returns a marker without a resolved position, with a `pack` error that names `radio_owned`, before any line opens, in a dry run and in a live run. See docs/SAFETY.md.

Tests: crates/rigpack-proto/src/tests/preserve.rs, crates/rigpack-io/src/tests/owned_hook.rs

#### Scenario: Resolve sets the position from the spec
- **WHEN** `RadioOwned::resolve` runs against the pack's spec
- **THEN** each marker's position is the region offset plus the field offset, with the field's size, and an undeclared field, a field that is not placed exactly once, a counted region or a value of the wrong size is refused

#### Scenario: An unresolved marker is refused
- **WHEN** a `radio_owned` hook returns markers that were built in code without `resolve`
- **THEN** the run ends with a `pack` error that names `radio_owned`, with no line opened, no backup saved and no frame sent
