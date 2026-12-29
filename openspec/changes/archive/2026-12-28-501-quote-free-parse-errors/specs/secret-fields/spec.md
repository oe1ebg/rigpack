## ADDED Requirements

### Requirement: R20.8 Errors of file parsers quote no file content
An error of a file parser (capture text, transcript, pcapng, radio document in JSON or YAML, secrets document, check of a document) SHALL name the place (event index, line number, byte offset or document path) and the reason, and SHALL NOT quote content of the file.

Tests: crates/rigpack-io/src/tests/hex.rs, crates/rigpack-io/src/tests/capture.rs, crates/rigpack-cli/tests/integration/quoted_content.rs, products/testkit/py/tests/unit/test_capture.py, products/testkit/py/tests/unit/test_files.py

#### Scenario: A binary file given to capture export
- **WHEN** a binary file with a planted marker and no line feed is given to `capture export`
- **THEN** the error names the line and the fault and holds no part of the file

#### Scenario: A YAML document with an out-of-range integer
- **WHEN** a YAML secrets document holds an integer out of range written as a planted digit string
- **THEN** the error names the line and says the integer is out of range, without the digits
