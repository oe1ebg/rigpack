## 1. Requirement

- [x] 1.1 Write the delta spec for R13.14
- [x] 1.2 Name the tests of both tiers on the Tests: line

## 2. Code and tests

- [x] 2.1 Add `opens_radio` and `run_radio` to `Extension` and dispatch on them
- [x] 2.2 Find the subcommand past leading hyphen arguments and look up declared extensions in `install_ctrl_c`
- [x] 2.3 Unit tests: handle for each declared command, none for the others, `--json` before the subcommand, MCP without handle
- [x] 2.4 Integration test: an extension over the fake packet radio is interrupted and leaves once

## 3. Docs and log

- [x] 3.1 ADR 0054, SAFETY.md, ARCHITECTURE.md, changelog, decision log
- [x] 3.2 Validate and archive the change
