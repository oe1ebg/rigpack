## MODIFIED Requirements

### Requirement: R16.3 Line-coverage floors
`tools/ci.sh --coverage` SHALL fail when a group is below its floor in [tools/coverage_floors.json](../../../tools/coverage_floors.json). The floor is 90% for the Rust crates, the packs, the transports, the Python test product, `rigpack-js` and `rigpack-ui`. The floor of the gate, the write policy and the driver is in R16.4.

Tests: tools/tests/test_check_coverage_rust.py, tools/tests/test_check_coverage_python.py, tools/tests/test_check_coverage_js.py

#### Scenario: A crate is below its floor
- **WHEN** line coverage of `rigpack-io` is 89% in the coverage run
- **THEN** `tools/ci.sh --coverage` fails

### Requirement: R16.4 Gate fully covered
`tools/ci.sh --coverage` SHALL fail when a line or a region of the Rust gate, the write policy or the driver is not covered (floor 100% of lines and of regions), or when a branch of the Python twin `tools/protocol_gate.py` is not covered (floor 100% branch). Rust has no per-branch measure here.

Tests: tools/tests/test_check_coverage_rust.py, tools/tests/test_check_coverage_python.py

#### Scenario: A gate line or branch is missed
- **WHEN** one line of the Rust gate or one branch of the Python twin is not covered in the coverage run
- **THEN** `tools/ci.sh --coverage` fails
