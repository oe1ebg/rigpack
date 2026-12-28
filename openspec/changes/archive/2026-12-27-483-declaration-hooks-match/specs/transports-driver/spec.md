## MODIFIED Requirements

### Requirement: R10.16 Every declaration hook must match the dictionary
Before any line opens, also in a dry run, the driver SHALL compare each declaration hook of the pack with its section of `GatePack::PROTOCOL`, in both directions, for the identity of the run. A difference, or a dictionary that does not load, SHALL end the run with a `pack` error that names the section, with no line opened, no backup saved and no frame sent.

Tests: crates/rigpack-io/src/tests/declaration_hooks.rs, crates/rigpack-io/src/tests/declaration_hooks_packets.rs

#### Scenario: Every declaration section is compared in full
- **WHEN** the driver checks a pack
- **THEN** it compares the sections `radio_owned`, `minimum_firmware`, `readback`, `generated`, `request_write`, `operator_values`, `live_set`, `variant_set`, `model_compatibility`, `restore` and `model_access`, with one check

#### Scenario: A hook that the pack leaves at its default is refused
- **WHEN** a pack whose dictionary declares a section, for example `radio_owned`, does not implement the hook of that section and a write runs, live or as a dry run
- **THEN** the run ends with a `pack` error that names the section, no line opens, no backup is saved and no frame is sent

#### Scenario: A hook that differs from the dictionary is refused
- **WHEN** a hook returns an extra entry, a changed part, or leaves out an entry that the dictionary declares
- **THEN** the run is refused in the same way

#### Scenario: A hook with a declaration where the dictionary has none is refused
- **WHEN** a hook returns a declaration and the dictionary has no such section
- **THEN** the run is refused in the same way

#### Scenario: A hook that allows more or less than the dictionary is refused
- **WHEN** the dictionary forbids the write to a model and the `model_access` hook allows it, or the hook forbids a read or a write that the dictionary allows, and a write runs, live or as a dry run
- **THEN** the run ends with a `pack` error that names `model_access`, no line opens, the backup folder is not touched and no frame is sent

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
Only `RadioOwned::resolve(spec)` SHALL set the resolved position of a radio-owned marker, from the spec that the pack passes; the driver does not check which spec that is. The position SHALL be private to rigpack-proto: code outside the crate can read a marker but not set its position or change a resolved marker's parts, and a marker built outside the crate has no position. See docs/SAFETY.md.

Tests: crates/rigpack-proto/src/tests/preserve.rs, crates/rigpack-io/src/tests/owned_hook.rs

#### Scenario: Resolve sets the position from the spec
- **WHEN** `RadioOwned::resolve` runs against a spec
- **THEN** each marker's position is the region offset plus the field offset, with the field's size, and an undeclared field, a field that is not placed exactly once, a counted region or a value of the wrong size is refused

#### Scenario: Code outside the crate cannot set a position
- **WHEN** code outside rigpack-proto builds or changes a marker
- **THEN** it can read the marker, but it cannot set its position or change a resolved marker's parts, and a marker it builds has no position

#### Scenario: An unresolved marker is refused
- **WHEN** a `radio_owned` hook returns markers that were built in code without `resolve`
- **THEN** the driver check ends the run with a `pack` error that names `radio_owned`, before any line opens, in a dry run and in a live run, with no backup saved and no frame sent

### Requirement: R10.20 The declaration check runs at every entry of a write
The declaration check of R10.16 SHALL run for a write, a restore's write step and a live set of the driver, and again before the backup is saved when the radio's identity differs from the image's.

Tests: crates/rigpack-io/src/tests/owned_hook.rs, crates/rigpack-io/tests/integration/owned_hook.rs, crates/rigpack-io/tests/integration/model_access.rs, crates/rigpack-io/src/driver/restore_tests.rs, crates/rigpack-cli/tests/integration/radio.rs

#### Scenario: The check runs at every entry of a write
- **WHEN** a write, a restore's write step or a live set runs
- **THEN** the check runs before any line opens
- **AND** it runs again before the backup is saved when the radio's identity differs from the image's

#### Scenario: Other sessions are not checked
- **WHEN** a read in any mode, an identify, a live get or a subscription runs, or a caller runs a session with the public `run_session`
- **THEN** the declaration check does not run

### Requirement: R10.21 The declaration check covers every part of a declaration
The declaration check of R10.16 SHALL cover every part of every declaration section, except the layout of `Readback`, the resolved marker position and the frame layouts that an operator slot and a `request_write` declaration resolve their fields against.

Tests: crates/rigpack-proto/src/tests/preserve.rs, crates/rigpack-proto/src/tests/readback.rs, crates/rigpack-proto/src/tests/operator_value.rs, crates/rigpack-proto/src/tests/request_write.rs, packs/toypacket/src/radio_tests.rs

#### Scenario: The compare covers every part
- **WHEN** a hook differs from its section of the dictionary in any part of a declaration, other than the parts that this requirement excepts
- **THEN** the run is refused with a `pack` error that names the section

#### Scenario: The excepted parts are not compared
- **WHEN** a hook differs from the dictionary only in the layout of `Readback`, in the resolved marker position or in the frame layouts of an operator slot or of a `request_write` declaration, or its `model_access` hook returns another model status
- **THEN** the check does not refuse the run for that difference
