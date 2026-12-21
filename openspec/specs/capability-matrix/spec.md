# capability-matrix Specification

## Purpose

The capability matrix `docs/CAPABILITIES.md` lists every mechanism that the radios of either product need, in generic words. It is the checklist that tells whether the kit is complete.

## Requirements

### Requirement: R19.1 One row per mechanism
`docs/CAPABILITIES.md` SHALL have one row per mechanism that the radios of either product need, in generic words without radio names.

Tests: tools/tests/test_check_capability_matrix.py, tools/tests/test_docs_agree.py

#### Scenario: A row is read
- **WHEN** a person reads a row of `docs/CAPABILITIES.md`
- **THEN** the row names a mechanism in generic words and no radio

### Requirement: R19.2 Row shape
Each row SHALL name the layer, the requirement, the milestone and a toy test.

Tests: tools/tests/test_docs_agree.py, tools/tests/test_check_capability_matrix.py

#### Scenario: A row lacks a milestone
- **WHEN** a row has no milestone or names a requirement that does not exist
- **THEN** the shape check in `tools/tests/test_docs_agree.py` fails

### Requirement: R19.3 Rows derived and checked through the factory
The rows SHALL be derived through delivery runs and their oracle desk, and checked by the factory's oracle checks (plus analysis runs where needed), [ADR 0042](../../../docs/adr/0042-oracle-use-through-the-factory.md). The row-to-oracle mapping SHALL live in the oracle repositories, not in this repository.

Tests: tools/tests/test_docs_agree.py

#### Scenario: The matrix is read
- **WHEN** a person reads `docs/CAPABILITIES.md`
- **THEN** it names no oracle file, path or title

### Requirement: R19.4 Every row has a requirement and a milestone
Every row SHALL have a requirement and a milestone.

Tests: tools/tests/test_docs_agree.py

#### Scenario: A row is checked
- **WHEN** the shape check reads the rows
- **THEN** every requirement id exists in the requirements and every milestone is one of the known milestones

### Requirement: R19.5 Covered at 1.0
At 1.0, every row SHALL have the status **covered** and a passing toy test; `tools/check_capability_matrix.py` SHALL exit 1 for a needed row that is not covered.

Tests: tools/tests/test_check_capability_matrix.py

#### Scenario: A row is planned at 1.0
- **WHEN** `tools/check_capability_matrix.py` is given a row id whose status is planned
- **THEN** it lists the row as a failure and exits 1

### Requirement: R19.6 Milestone oracle check finds nothing missing
The milestone oracle check of [ADR 0042](../../../docs/adr/0042-oracle-use-through-the-factory.md) at each milestone SHALL find no mechanism that is missing from the matrix.

Tests: no test

#### Scenario: A milestone is closed
- **WHEN** the oracle check runs at a milestone
- **THEN** it finds no mechanism that is missing from the matrix
