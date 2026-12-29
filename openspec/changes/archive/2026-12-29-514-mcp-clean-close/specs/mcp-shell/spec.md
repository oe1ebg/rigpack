## ADDED Requirements

### Requirement: R14.10 The session ends cleanly when the input closes
When the client closes the input, the MCP server SHALL end without a panic and with exit code 0, and SHALL answer the requests it accepted before. A panic of the protocol thread or task SHALL give the failure exit code and an error line on stderr.

Tests: products/testkit/cli/tests/mcp_close.rs, crates/rigpack-cli/src/mcp_tests.rs

#### Scenario: The input closes after the requests
- **WHEN** a client writes the initialize request, the initialized notification and a `tools/list` request, and closes the input at once
- **THEN** the answer to `tools/list` is written, stderr holds no panic and the exit code is 0

#### Scenario: The input closes before the greeting
- **WHEN** the client closes the input before it writes anything
- **THEN** the process ends with exit code 0 and no panic on stderr

#### Scenario: A panicked protocol task is a failure
- **WHEN** the protocol task panics
- **THEN** the result of the session is an error, stderr gets a line and the exit code is the failure code
