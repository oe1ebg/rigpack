# pack-interface Specification

## Purpose

A pack adds one radio family to a product as a Rust crate that is linked at compile time. This capability states what a pack supplies and that the kit never takes a spec, a pack or an allowlist at run time.

## Requirements

### Requirement: R7.1 A pack is a Rust crate
A pack SHALL be a Rust crate that implements the rigpack pack traits. The file side of a pack (id, name, spec, formats, field types, check rules, options) SHALL come through the `Pack` trait of `rigpack-codec`. The traits and what a pack supplies are in [PACKS.md](../../../docs/PACKS.md).

Tests: crates/rigpack-codec/src/pack_tests.rs, packs/toyclone/src/tests.rs

#### Scenario: A pack describes itself
- **WHEN** the kit of `toyclone` is validated and described
- **THEN** the kit accepts the pack and returns its descriptor

### Requirement: R7.2 A pack supplies an id and a display name
A pack SHALL supply an id and a display name.

Tests: crates/rigpack-codec/src/pack_tests.rs

#### Scenario: The descriptor names the pack
- **WHEN** the descriptors of the kit that holds `toyclone` are listed
- **THEN** the descriptor of `toyclone` holds its id and its display name

### Requirement: R7.3 A pack embeds its spec at compile time
A pack SHALL supply its spec embedded with `include_str!` at compile time. Every `DriverPack` SHALL give the driver that embedded spec through the required method `spec() -> &'static Spec`, which has no default. The driver SHALL take the declared model status only from it. No caller, file or environment variable SHALL supply the spec at run time.

Tests: crates/rigpack-cli/src/tests.rs, packs/toyclone/src/tests.rs, packs/toypacket/src/radio_tests.rs

#### Scenario: The spec is part of the binary
- **WHEN** `toyclone` builds its spec
- **THEN** the dictionaries come from files embedded in the crate and from no file at run time

#### Scenario: A driver pack gives its embedded spec
- **WHEN** `toyclone`, `toypacket` or its Bluetooth-only variant is used as a `DriverPack`
- **THEN** `spec()` returns the same spec that its codec uses
- **AND** a `DriverPack` that does not implement `spec()` does not compile

### Requirement: R7.4 A pack supplies detection, parse and build hooks
A pack SHALL supply content detection and container parse and build hooks for each file format it handles.

Tests: crates/rigpack-codec/src/pack_tests.rs, packs/toypacket/src/tests.rs

#### Scenario: Detection decides by content
- **WHEN** a sealed `toypacket` file is given to the kit
- **THEN** only the sealed format of `toypacket` detects it, and parse followed by build gives the same bytes

### Requirement: R7.5 A pack supplies field types and check rules
A pack SHALL supply the extra field types and the check rules that its radio needs.

Tests: crates/rigpack-codec/src/pack_tests.rs, packs/toyclone/src/tests.rs

#### Scenario: A rule needs a defined code
- **WHEN** a check rule of a pack names a code that is neither generic nor defined by the pack
- **THEN** the kit refuses the pack

### Requirement: R7.6 A pack supplies protocol machines and gate matchers
A pack SHALL supply the protocol machines and the gate matchers of its radio. They SHALL come through the hook and gate traits of `rigpack-proto` (`BlockHooks`, `ItemHooks`, `GatePack`, `DriverPack`). The id of a pack SHALL come only from `GatePack::ID` (ADR 0008, ADR 0014).

Tests: crates/rigpack-proto/src/tests/gate.rs, crates/rigpack-proto/src/tests/clone.rs

#### Scenario: The pack's gate admits its own frames
- **WHEN** a `toyclone` frame of its read allowlist passes the gate of its pack
- **THEN** the gate returns the frame as a gated value

### Requirement: R7.7 A product builds from a static list of packs
A product SHALL build its binaries and bindings from a static list of packs.

Tests: crates/rigpack-codec/src/pack_tests.rs, products/testkit/cli/tests/integration/files.rs

#### Scenario: A bad list is refused
- **WHEN** a kit is built from a list that holds an invalid pack
- **THEN** the kit validation fails

### Requirement: R7.8 No public API takes a spec at run time
No public API of the kit SHALL accept a spec, a pack or an allowlist at run time.

Tests: crates/rigpack-cli/src/tests.rs, products/testkit/cli/tests/no_test_hook.rs, tools/tests/test_no_run_time_spec.py

#### Scenario: Nothing is loaded at run time
- **WHEN** the source of `rigpack-cli` is scanned for a read of an environment variable or an `include_str!`
- **THEN** the scan finds none, apart from the two files that the tests name

#### Scenario: No option selects a fake
- **WHEN** the test CLI gets an option that names a transcript or a fake radio
- **THEN** the CLI ends with a usage error

#### Scenario: Every kit crate and binding is scanned
- **WHEN** the CLI options, the MCP tool input properties, the binding dictionary and the exported functions of the Python, wasm and JS bindings are scanned, and every source of the kit crates is scanned for an environment-variable read
- **THEN** no function or option takes a spec, a dictionary, a pack object or an allowlist, selecting a compiled-in pack by its id is the only pack argument, and the only environment reads are the backup folder, the variable that a run names with `--secret-env`, and the extra data signatures hook

### Requirement: R7.9 The synthetic packs build into a test CLI unchanged
The two synthetic packs `toyclone` and `toypacket` SHALL build into a test CLI without any change in rigpack.

Tests: products/testkit/cli/tests/integration/files.rs, products/testkit/cli/tests/integration/main.rs

#### Scenario: The test CLI knows both packs
- **WHEN** the test CLI runs over a fixture of `toyclone` and a fixture of `toypacket`
- **THEN** it handles both with the one static pack list

### Requirement: R7.10 A worked example of a pack and a product outside the kit
The repository SHALL hold a worked example of a pack and a product as they sit in a repository of their own. The example SHALL depend on the kit only through git dependencies at one URL and one tag, and an integration test SHALL build and test it from a clean directory.

Tests: tools/tests/test_example_product.py, examples/product/product/src/lib.rs, examples/product/product/tests/conformance.rs

#### Scenario: The example builds from a clean directory
- **WHEN** the integration test snapshots the kit working tree into a temporary git repository, tags it, copies the example into an empty folder and rewrites only the URL and tag placeholders
- **THEN** the kit crates resolve only from that repository at the tag, and the formatting check and the tests of the example pass

#### Scenario: The manifests name the kit once
- **WHEN** the manifests of the example are read
- **THEN** every kit crate appears once with the same URL and the same tag, no path dependency leaves the example folder, and the conformance runner is a dev-dependency only

### Requirement: R7.11 A product generates its fixtures without its own Rust code
A product SHALL generate its conformance fixtures with its own generator, with no Rust code of its own built or run. The generator SHALL take the gate corpus decisions from the reference gate twin of the kit checkout at the pinned tag.

Tests: tools/tests/test_example_product.py

#### Scenario: The generator runs before any build
- **WHEN** the generator of the example runs in a clean directory before any `cargo build` of the example
- **THEN** it finds the kit checkout of the pinned tag with `cargo metadata`, writes the same bytes on every run, and decides every corpus case with the twin of that checkout

#### Scenario: A changed file is found
- **WHEN** a generated file is changed and the generator runs with `--check`
- **THEN** it exits with a failure
