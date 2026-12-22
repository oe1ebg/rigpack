## MODIFIED Requirements

### Requirement: R14.1 Tool groups
The read-only tier SHALL have the file, lookup, doc (`doc_channel_lists` to `doc_settings_set`) and radio read tools. The write tier SHALL have `radio_write_plan`, `radio_write`, `radio_restore_plan` and `radio_restore`. See [ADR 0021](../../../docs/adr/0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md).

Tests: crates/rigpack-cli/tests/integration/mcp.rs, crates/rigpack-cli/src/mcp_tests.rs

#### Scenario: A file tool equals its command
- **WHEN** a file tool runs on a fixture of either pack
- **THEN** it gives the same result as the matching CLI command

#### Scenario: A lookup tool equals its subcommand
- **WHEN** a lookup tool is called
- **THEN** it returns what the lookup subcommand prints and opens nothing

### Requirement: R14.4 Write tools need --allow-write
The write tools SHALL be listed only when the server starts with `--allow-write`. A bad flag set SHALL exit with 2 and serve nothing. The bad flag sets are `--backup-dir` without `--allow-write`, `--read-only` together with `--allow-write` or with `--backup-dir`, and an unknown flag such as `--allow-operate`.

Tests: crates/rigpack-cli/tests/integration/mcp.rs, crates/rigpack-cli/src/mcp_tests.rs, products/testkit/cli/tests/integration/mcp.rs

#### Scenario: The flags decide the tools
- **WHEN** the server starts with `--allow-write`
- **THEN** it lists the read-only tools plus `radio_write_plan`, `radio_write`, `radio_restore_plan` and `radio_restore`

#### Scenario: A bad flag set is refused
- **WHEN** the server starts with `--backup-dir` and no `--allow-write`, with `--read-only` and `--allow-write`, with `--read-only` and `--backup-dir`, or with an unknown flag such as `--allow-operate`
- **THEN** the exit code is 2, the reason is on stderr and no port is opened
