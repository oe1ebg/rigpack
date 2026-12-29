## ADDED Requirements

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
