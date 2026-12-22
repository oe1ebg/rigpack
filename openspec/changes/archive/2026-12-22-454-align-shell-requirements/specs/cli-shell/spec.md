## MODIFIED Requirements

### Requirement: R13.5 Edit subcommands
The CLI SHALL have the edit subcommands `channels` (list, get, set, delete, add, duplicate, move and set-many) and `settings` (get, set).

Tests: crates/rigpack-cli/tests/integration/shells.rs, crates/rigpack-cli/src/edit_tests.rs

#### Scenario: An edit gives the recorded bytes
- **WHEN** an edit subcommand runs a case of the conformance harness on a fixture
- **THEN** it writes the recorded bytes, or it is refused with the recorded refusal and writes nothing
