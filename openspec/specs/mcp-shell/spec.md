# mcp-shell Specification

## Purpose

The MCP shell serves the kit's functions as tools to an MCP client. It groups the tools by tier, so that a client can read files and radios by default and can write only with an explicit opt-in.

## Requirements

### Requirement: R14.1 Tool groups
The read-only tier SHALL have the file, lookup, doc (`doc_channel_lists` to `doc_settings_set`) and radio read tools. The write tier SHALL have `radio_write_plan`, `radio_write`, `radio_restore_plan` and `radio_restore`. See [ADR 0021](../../../docs/adr/0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md).

Tests: crates/rigpack-cli/tests/integration/mcp.rs, crates/rigpack-cli/src/mcp_tests.rs

#### Scenario: A file tool equals its command
- **WHEN** a file tool runs on a fixture of either pack
- **THEN** it gives the same result as the matching CLI command

#### Scenario: A lookup tool equals its subcommand
- **WHEN** a lookup tool is called
- **THEN** it returns what the lookup subcommand prints and opens nothing

### Requirement: R14.2 Tiers
Every tool SHALL sit in one tier, and its description SHALL start with its tier. The tables of tools SHALL hold exactly the tools of their tier.

Tests: crates/rigpack-cli/src/mcp_tests.rs, crates/rigpack-cli/tests/integration/mcp.rs

#### Scenario: Descriptions name the tier
- **WHEN** the tools are listed
- **THEN** every description starts with its tier and every schema is closed

### Requirement: R14.3 Read-only is the default
The MCP server SHALL run in the read-only tier by default, with or without `--read-only`.

Tests: crates/rigpack-cli/tests/integration/mcp.rs, products/testkit/cli/tests/integration/mcp.rs

#### Scenario: A read-only server hides the write tools
- **WHEN** the server starts with no flag, or with `--read-only`
- **THEN** it lists the read-only tools only, and a call to `radio_write_plan` or `radio_write` is an unknown-tool error and opens nothing

### Requirement: R14.4 Write tools need --allow-write
The write tools SHALL be listed only when the server starts with `--allow-write`. A bad flag set SHALL exit with 2 and serve nothing. The bad flag sets are `--backup-dir` without `--allow-write`, `--read-only` together with `--allow-write` or with `--backup-dir`, and an unknown flag such as `--allow-operate`.

Tests: crates/rigpack-cli/tests/integration/mcp.rs, crates/rigpack-cli/src/mcp_tests.rs, products/testkit/cli/tests/integration/mcp.rs

#### Scenario: The flags decide the tools
- **WHEN** the server starts with `--allow-write`
- **THEN** it lists the read-only tools plus `radio_write_plan`, `radio_write`, `radio_restore_plan` and `radio_restore`

#### Scenario: A bad flag set is refused
- **WHEN** the server starts with `--backup-dir` and no `--allow-write`, with `--read-only` and `--allow-write`, with `--read-only` and `--backup-dir`, or with an unknown flag such as `--allow-operate`
- **THEN** the exit code is 2, the reason is on stderr and no port is opened

### Requirement: R14.5 Write tools need a plan token
The write tools SHALL need a plan token. A plan token SHALL come from the dry run of `radio_write_plan` or `radio_restore_plan`, SHALL be used once, and SHALL expire.

Tests: crates/rigpack-cli/src/mcp_write_tests.rs, crates/rigpack-cli/tests/integration/mcp.rs

#### Scenario: A token is used once
- **WHEN** `radio_write` runs with a token that a plan issued and the token is then used again
- **THEN** the second call is refused with an unknown plan token

#### Scenario: A changed file voids the token
- **WHEN** the image file changes after its plan
- **THEN** `radio_write` is refused because the file has changed since the plan, and the token is gone

### Requirement: R14.6 Backup folder override
The write tier SHALL store its backup in the default backup folder, and `--backup-dir` SHALL be an optional override of the default backup folder. [SAFETY.md](../../../docs/SAFETY.md) holds the rule for the default folder.

Tests: crates/rigpack-cli/tests/integration/mcp.rs, crates/rigpack-cli/src/mcp_tests.rs, products/testkit/cli/tests/integration/mcp.rs

#### Scenario: Allow-write alone uses the default folder
- **WHEN** the server starts with `--allow-write` and no `--backup-dir`
- **THEN** it lists the write tools and backs up into the default folder

#### Scenario: A named folder overrides the default
- **WHEN** the server starts with `--allow-write --backup-dir DIR`
- **THEN** the backup goes to DIR and not to the default folder

#### Scenario: An unusable folder is refused
- **WHEN** the backup folder is a file or cannot accept files
- **THEN** the server exits with 4 and serves nothing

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

### Requirement: R14.8 The stdio test lists the tools per flag
A stdio test SHALL list the tools for each flag set. The test starts the server in-process over the fake radios.

Tests: crates/rigpack-cli/tests/integration/mcp.rs, products/testkit/cli/tests/integration/mcp.rs, products/testkit/cli/tests/stdout_lock.rs

#### Scenario: The tools per flags
- **WHEN** the stdio test starts the server with no flag, with `--read-only` and with `--allow-write`
- **THEN** the tool lists are the read-only list, the read-only list, and the read-only list plus the four write tools

### Requirement: R14.9 Write tools refuse before any frame
Every write tool SHALL be refused before any frame reaches the transport when its preconditions are missing. The server SHALL NOT open a port or make a backup in that case.

Tests: crates/rigpack-cli/tests/integration/mcp.rs, crates/rigpack-cli/src/mcp_write_tests.rs

#### Scenario: Missing preconditions send nothing
- **WHEN** `radio_write` is called with an unknown token, or `radio_write_plan` is called with a junk file, a missing file, an unknown radio or an empty port
- **THEN** the call is a tool error, no opener is called, no backup is made and the fake radio sees no frame

#### Scenario: A required unlock slot refuses the tool
- **WHEN** a write, restore or read tool meets an identity with a required unlock slot
- **THEN** the call is refused before any port opens and the error says that the CLI, Python or JS can run the unlock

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
