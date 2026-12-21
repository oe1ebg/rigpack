# tests-coverage Specification

## Purpose

The repository tests in two tiers in every language and enforces coverage floors. This capability states what the runbook enforces now.

## Requirements

### Requirement: R16.1 Two tiers in every language
The repository SHALL have two test tiers, unit and integration, in every language.

Tests: tools/tests/test_ci_sh.py, tools/tests/test_ci_steps.py

#### Scenario: Both tiers run
- **WHEN** `tools/ci.sh --integration` runs
- **THEN** the unit tier and the integration tier of each language run

### Requirement: R16.2 Both tiers for every radio path
Every read, write and radio path SHALL have tests in both tiers.

Tests: tools/tests/test_ci_steps.py

#### Scenario: A radio path is added
- **WHEN** a change adds a read, write or radio path to `toyclone` or `toypacket` support
- **THEN** the change carries a unit test and an integration test for it, or it is not merged

### Requirement: R16.3 Line-coverage floors
`tools/ci.sh --coverage` SHALL fail when line coverage of `rigpack-codec`, `rigpack-proto` or `rigpack-io` is below 90%.

Tests: tools/tests/test_check_coverage_rust.py, tools/tests/test_check_coverage_python.py, tools/tests/test_check_coverage_js.py

#### Scenario: A crate is below its floor
- **WHEN** line coverage of `rigpack-io` is 89% in the coverage run
- **THEN** `tools/ci.sh --coverage` fails

### Requirement: R16.4 Gate branches fully covered
`tools/ci.sh --coverage` SHALL fail when any gate branch is not covered (floor 100%).

Tests: tools/tests/test_check_coverage_rust.py, tools/tests/test_check_coverage_python.py

#### Scenario: A gate branch is missed
- **WHEN** one branch of the gate is not covered in the coverage run
- **THEN** `tools/ci.sh --coverage` fails

### Requirement: R16.5 Unit tier under five minutes
`tools/ci.sh` (unit tier) SHALL finish in under 5 minutes on a laptop.

Tests: no test

#### Scenario: Unit tier on a laptop
- **WHEN** `tools/ci.sh` runs on a laptop
- **THEN** it finishes in under 5 minutes
