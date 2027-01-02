## MODIFIED Requirements

### Requirement: R14.7 Pack tools in a declared tier
A pack MAY add tools to the MCP shell, and each added tool SHALL declare its tier. A read-only tool SHALL be a read-only command, and a write-tier tool SHALL be a dry run that issues a plan token and a live run with that token. An extension MAY fix arguments of its command that its tool leaves out, and a call SHALL run the command with the fixed values (ADR 0060).

Tests: crates/rigpack-cli/src/mcp_tests.rs, crates/rigpack-cli/src/mcp_write_tests.rs, crates/rigpack-cli/tests/integration/mcp.rs

#### Scenario: Extension tools are listed by their tier
- **WHEN** a test product adds one read-only tool and one write-tier tool
- **THEN** the read-only tool is listed in every tier and the write-tier tool only with `--allow-write`

#### Scenario: A fixed argument is left out and used
The declaration is a provided method of `Extension` whose default is an empty list; each fixed value is a flag value, one text, or a list of texts for a repeatable argument. An extension without it keeps its schema and its call behaviour.
- **WHEN** a test extension fixes a flag to true and a required option to a text
- **THEN** the listed schema has no property for either, keeps `additionalProperties: false` and has no `required` entry for the option, a call without them runs the extension with the fixed values, and a call that names one is refused as an unknown argument while the run count stays the same

#### Scenario: A write-tier tool uses the fixed value in the dry run and the live run
- **WHEN** a write-tier extension fixes an argument, and its plan token is used with `radio_write`
- **THEN** the dry run and the live run both run the extension with the fixed value

#### Scenario: The command line is unchanged
The declaration does not change the command line.
- **WHEN** the same extension runs as a subcommand, with and without the fixed flag
- **THEN** the flag has the value the user gave and the help text still lists it

#### Scenario: A refused fixed `live` or `backup-dir`
The server refuses a declaration that names an argument the command does not have, fixes a name twice, gives a value of the wrong form, or fixes `live` or `backup-dir` on a write-tier tool.
- **WHEN** a write-tier extension fixes `live` or `backup-dir`, or a declaration fixes an unknown name, a name twice or a value of the wrong form
- **THEN** the server serves no tool and the message names the tool and the argument
