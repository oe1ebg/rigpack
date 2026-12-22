## MODIFIED Requirements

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
