## MODIFIED Requirements

### Requirement: R7.1 A pack is a Rust crate
A pack SHALL be a Rust crate that implements the rigpack pack traits. The file side of a pack (id, name, spec, formats, field types, check rules, options) SHALL come through the `Pack` trait of `rigpack-codec`. The traits and what a pack supplies are in [PACKS.md](../../../docs/PACKS.md).

Tests: crates/rigpack-codec/src/pack_tests.rs, packs/toyclone/src/tests.rs

#### Scenario: A pack describes itself
- **WHEN** the kit of `toyclone` is validated and described
- **THEN** the kit accepts the pack and returns its descriptor

### Requirement: R7.6 A pack supplies protocol machines and gate matchers
A pack SHALL supply the protocol machines and the gate matchers of its radio. They SHALL come through the hook and gate traits of `rigpack-proto` (`BlockHooks`, `ItemHooks`, `GatePack`, `DriverPack`). The id of a pack SHALL come only from `GatePack::ID` (ADR 0008, ADR 0014).

Tests: crates/rigpack-proto/src/tests/gate.rs, crates/rigpack-proto/src/tests/clone.rs

#### Scenario: The pack's gate admits its own frames
- **WHEN** a `toyclone` frame of its read allowlist passes the gate of its pack
- **THEN** the gate returns the frame as a gated value
