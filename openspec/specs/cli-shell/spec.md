# cli-shell Specification

## Purpose

The CLI shell is the command line that every product gets from `rigpack-cli`. It lets a user work with files and radios, and lets a product add its own subcommands without a second CLI.

## Requirements

### Requirement: R13.1 The CLI shell is a library
The CLI shell (`rigpack-cli`) SHALL be a library, and a product SHALL set the binary name and the packs. The product's `main` calls `rigpack_cli::main` with its product description.

Tests: crates/rigpack-cli/src/tests.rs, crates/rigpack-cli/tests/integration/extension.rs, products/testkit/cli/tests/integration/files.rs

#### Scenario: The test product names itself
- **WHEN** the test CLI runs with `--version` and with `--help`
- **THEN** both outputs name the test product and `--help` lists the subcommands

### Requirement: R13.2 A pack may add subcommands
A pack SHALL be able to add subcommands to the CLI through an extension, and a subcommand that clashes with a built-in name SHALL be refused before any argument is parsed.

Tests: crates/rigpack-cli/src/tests.rs, crates/rigpack-cli/tests/integration/extension.rs

#### Scenario: An extension gets its values
- **WHEN** a test extension runs with an argument and the `--json` flag
- **THEN** the extension gets its parsed argument and the flag

#### Scenario: A clashing extension is refused
- **WHEN** a product adds an extension with the name of a built-in subcommand
- **THEN** the run is refused before any argument is parsed

### Requirement: R13.3 File, radio and mcp subcommands
The CLI SHALL have the file subcommands, the radio subcommands and the `mcp` subcommand. [AGENTS.md](../../../AGENTS.md) and [ADR 0031](../../../docs/adr/0031-binding-api-completion.md) list them.

Tests: crates/rigpack-cli/src/tests.rs, crates/rigpack-cli/tests/integration/radio.rs, crates/rigpack-cli/tests/integration/mcp.rs, products/testkit/cli/tests/integration/files.rs

#### Scenario: The file subcommands work on the fixtures
- **WHEN** the test CLI runs `detect`, `check`, `info`, `dump` and `diff` on the synthetic fixtures
- **THEN** each prints one result per file, and a failure prints `null`

#### Scenario: The radio subcommands work on the fake radios
- **WHEN** the test CLI runs `identify` and `read` against the fake radios of `toyclone` and `toypacket`
- **THEN** each run ends as the recorded transcript says

### Requirement: R13.4 Lookup subcommands
The CLI SHALL have the lookup subcommands `lookup`, `search`, `describe`, `version` and `link`. A lookup error SHALL name its kind and be a usage error.

Tests: crates/rigpack-cli/tests/integration/shells.rs, crates/rigpack-cli/src/edit_tests.rs

#### Scenario: A lookup case gives the recorded result
- **WHEN** a lookup subcommand runs a case of the conformance harness
- **THEN** it prints the recorded result, or names the recorded error kind

### Requirement: R13.5 Edit subcommands
The CLI SHALL have the edit subcommands `channels` (list, get, set, delete) and `settings` (get, set). The code has more `channels` actions than this list: add, duplicate, move and set-many.

Tests: crates/rigpack-cli/tests/integration/shells.rs, crates/rigpack-cli/src/edit_tests.rs

#### Scenario: An edit gives the recorded bytes
- **WHEN** an edit subcommand runs a case of the conformance harness on a fixture
- **THEN** it writes the recorded bytes, or it is refused with the recorded refusal and writes nothing

### Requirement: R13.6 Edits never change their input
Edit subcommands SHALL write to a named file or to stdout and SHALL NOT change their input. An output that is the input or the template SHALL be refused before anything is written.

Tests: crates/rigpack-cli/tests/integration/shells.rs, crates/rigpack-cli/src/edit_tests.rs

#### Scenario: The input stays as it was
- **WHEN** `channels set` or `settings set` runs on a fixture with an output file
- **THEN** the output holds the edited document and the input file is byte-identical to before

#### Scenario: An output that is the input is refused
- **WHEN** an edit subcommand names the input file as its output
- **THEN** the run is refused and nothing is written

### Requirement: R13.7 Ports show the port class
The `ports` subcommand SHALL show the port class of each port it lists. A port class is a hint and never a permission, as [SAFETY.md](../../../docs/SAFETY.md) states.

Tests: crates/rigpack-cli/tests/integration/radio.rs, crates/rigpack-cli/src/tests.rs

#### Scenario: Ports lists the offered ports
- **WHEN** `ports` runs with a fake lister that offers several ports
- **THEN** it lists the offered ports with their class, and with `--all` it lists every port, and it opens no port

### Requirement: R13.8 Exit codes
The subcommands SHALL use jayt's exit codes: 0 for success, 1 for a failure, 2 for a usage error, 3 for a write that differs, and 4 for a refusal. A driver error code SHALL map to one of these exit codes.

Tests: crates/rigpack-cli/src/tests.rs, crates/rigpack-cli/tests/integration/radio.rs

#### Scenario: A usage error exits with 2
- **WHEN** a subcommand is called with a bad argument
- **THEN** the exit code is 2 and the message is on stderr

#### Scenario: A refused read exits with 4
- **WHEN** `read` meets a radio of the wrong model or size
- **THEN** the exit code is 4

### Requirement: R13.9 JSON output
The subcommands SHALL have `--json`, and each `--json` value SHALL follow its kit schema.

Tests: crates/rigpack-cli/tests/integration/radio.rs, products/testkit/cli/tests/integration/files.rs, crates/rigpack-cli/src/tests.rs

#### Scenario: A JSON result follows its schema
- **WHEN** a subcommand runs with `--json` on every synthetic fixture
- **THEN** the output is one JSON value that validates against its kit schema

### Requirement: R13.10 The test CLI runs every subcommand
The test CLI SHALL run every subcommand against the synthetic fixtures and fake radios. CI never talks to a real radio.

Tests: crates/rigpack-cli/tests/integration/main.rs, products/testkit/cli/tests/integration/files.rs, products/testkit/cli/tests/integration/radio.rs, crates/rigpack-cli/src/tests.rs

#### Scenario: Every fixture follows its kit schemas
- **WHEN** the test CLI runs the file subcommands on every fixture of both packs
- **THEN** every output follows the kit schemas

#### Scenario: A missing input file fails cleanly
- **WHEN** the test CLI runs a file subcommand on a file that does not exist
- **THEN** the run fails and stdout stays empty

### Requirement: R13.11 Write without the live flag sends nothing
The `write` subcommand without the live flag SHALL be a dry run and SHALL send nothing to the radio. A live write needs the explicit live flag.

Tests: crates/rigpack-cli/tests/integration/radio.rs, crates/rigpack-cli/src/tests.rs

#### Scenario: A dry run prints the plan and sends nothing
- **WHEN** `write --json` runs on an image of `toyclone` and on one of `toypacket` without the live flag
- **THEN** the report is of kind `dry-run`, no opener is called and no frame is sent

#### Scenario: A backup folder without the live flag is refused
- **WHEN** `write` names a backup folder and no live flag
- **THEN** the run is refused and names the live flag
