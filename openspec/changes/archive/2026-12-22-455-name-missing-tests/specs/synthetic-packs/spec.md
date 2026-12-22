## MODIFIED Requirements

### Requirement: R11.12 The packs test every row of the capability matrix
Between them, the two packs SHALL have a test for every row of the capability matrix. The matrix is [CAPABILITIES.md](../../../docs/CAPABILITIES.md).

Tests: tools/tests/test_check_capability_matrix.py, tools/tests/test_matrix_toy_tests.py

#### Scenario: Every needed row is covered
- **WHEN** the matrix check gets the row IDs F1, F2, P1 and P2
- **THEN** it reports all of them covered

#### Scenario: A covered row names a test that does not exist
- **WHEN** the Toy test cell of a covered row names a test that no Rust, Python, JS or TS test of the repository has
- **THEN** the check fails and names the row and the missing test
