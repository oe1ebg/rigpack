## ADDED Requirements

### Requirement: R13.14 Ctrl-C in commands that open a radio
The CLI binary SHALL install the interrupt handle and Ctrl-C signal thread for `identify`, `read`, `write`, `restore`, `report` and a product subcommand that declares `Extension::opens_radio`, and for no other command. The MCP server SHALL install no handle.

Tests: crates/rigpack-cli/src/tests.rs, crates/rigpack-cli/src/mcp_tests.rs, crates/rigpack-cli/tests/integration/interrupt.rs, crates/rigpack-cli/tests/integration/extension.rs

#### Scenario: A command that opens a radio gets the handle
- **WHEN** the command is a built-in radio command or an extension that declares `opens_radio`, and Ctrl-C is raised at a progress point of an interruptible driver entry
- **THEN** the run ends with `interrupted` and the leave frame is sent once

#### Scenario: A command that does not open a radio keeps the default
- **WHEN** the command is `mcp`, a file command, a side-read command, an undeclared extension, an unknown command or none
- **THEN** no handle and no signal thread are installed and Ctrl-C ends the process at once

#### Scenario: The json flag before the subcommand
- **WHEN** `--json` stands before the subcommand
- **THEN** the subcommand is the first argument that does not start with a hyphen, and the same commands get the handle as without the flag; a declared extension runs through `Extension::run_radio` with the `RadioIo` of the run
