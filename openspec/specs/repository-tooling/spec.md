# repository-tooling Specification

## Purpose

The repository holds the documents, runbook, checks and hooks that every change to rigpack runs through. This capability states what the repository holds and checks now.

## Requirements

### Requirement: R1.1 Repository documents
The repository SHALL hold `AGENTS.md`, `README.md`, `docs/ARCHITECTURE.md`, `docs/SAFETY.md`, `docs/PACKS.md` and `docs/adr/` (MADR, with an index).

Tests: tools/tests/test_check_adr_index.py, tools/tests/test_docs_agree.py

#### Scenario: The documents exist
- **WHEN** a person lists the repository root and `docs/`
- **THEN** each of these documents and the folder `docs/adr/` is present

### Requirement: R1.2 Runbook and tool pins
The repository SHALL hold a `Justfile` and `rust-toolchain.toml`, use uv for Python and pnpm for JS.

Tests: tools/tests/test_install_dev_tools.py, tools/tests/test_ci_sh.py

#### Scenario: A recipe is run
- **WHEN** a person runs `just ci`
- **THEN** it runs `tools/ci.sh` with the given arguments

### Requirement: R1.3 One test runbook with three modes
`tools/ci.sh` SHALL run the unit tier, add the integration tier with `--integration` and enforce the coverage floors with `--coverage`.

Tests: tools/tests/test_ci_sh.py, tools/tests/test_ci_steps.py

#### Scenario: Fresh clone
- **WHEN** `tools/ci.sh` runs on a fresh clone
- **THEN** it passes

### Requirement: R1.4 Local pre-commit hooks
The repository SHALL install local pre-commit hooks that run the deny-list check, the secret scan, the action-pin check, the ADR index check, the spec check, the fixture check and the radio-data check.

Tests: tools/tests/test_check_deny_list.py, tools/tests/test_check_secrets.py, tools/tests/test_check_action_pins.py, tools/tests/test_check_adr_index.py, tools/tests/test_check_no_radio_data.py

#### Scenario: Hooks are installed
- **WHEN** a person runs `just hooks`
- **THEN** each of these checks runs on a commit

### Requirement: R1.5 Deny lists block a commit
The hooks SHALL run every deny list that the local brief (`.local/`, git-ignored) names, and a staged file with a deny-list word SHALL block the commit.

Tests: tools/tests/test_check_deny_list.py

#### Scenario: Staged file with a deny-list word
- **WHEN** a file with a deny-list word is staged
- **THEN** the `deny-list` hook fails and the commit is blocked

### Requirement: R1.6 Radio files are blocked
The hooks SHALL block real radio files, vendor material and captures; a file with a radio-file extension SHALL block the commit.

Tests: tools/tests/test_check_no_radio_data.py

#### Scenario: Staged file with a radio-file extension
- **WHEN** a file with a radio-file extension is staged outside `conformance/`
- **THEN** the `no-radio-data` hook fails and the commit is blocked

### Requirement: R1.7 ADR index check
`tools/check_adr_index.py` SHALL pass when `docs/adr/README.md` lists every ADR file with its status and date.

Tests: tools/tests/test_check_adr_index.py

#### Scenario: Index and files agree
- **WHEN** `tools/check_adr_index.py` runs on the repository
- **THEN** it passes

### Requirement: R1.8 Browser tests run on a Playwright server and report their skips
The two browser tests SHALL connect to the Playwright server named by `PW_TEST_CONNECT_WS_ENDPOINT` when it is set, and use the local headless Chromium when it is not. `tools/ci.sh --integration` SHALL report each in the timing summary and SHALL fail a skipped one when `CI` has a value. `tools/browser_server.py` SHALL start a server at the pinned version.

Tests: tools/tests/test_ci_steps.py, tools/tests/test_ci_e2e.py, tools/tests/test_browser_server.py

#### Scenario: A server is named
- **WHEN** `PW_TEST_CONNECT_WS_ENDPOINT` is set and `tools/ci.sh --integration` runs
- **THEN** the script checks once that the server can be reached and has the pinned Playwright version, both browser tests run against it with the host's loopback addresses exposed, and no local Chromium is checked

#### Scenario: The server cannot be used
- **WHEN** `PW_TEST_CONNECT_WS_ENDPOINT` is set and no server of the pinned version listens there
- **THEN** the javascript step fails with a message that names the endpoint, the version and `just browser-server`, and neither test is reported as skipped

#### Scenario: No browser and the CI variable
- **WHEN** no server is named, no local Chromium is installed and `tools/ci.sh --integration` runs
- **THEN** the summary has one line for each browser test, both read skipped with a note that names both ways, and the javascript step fails when `CI` has a value and passes when it has not

#### Scenario: The server tool
- **WHEN** `tools/browser_server.py` runs with a container engine
- **THEN** it calls the engine once to run the official image of the pinned version and prints the `PW_TEST_CONNECT_WS_ENDPOINT` value, and with `--print-only` it prints the image and the version and starts nothing
