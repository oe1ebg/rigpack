## Why

An extension subcommand that reads a radio is killed by Ctrl-C before the session core can send the leave frame. The radio stays in its mode. The Ctrl-C check also reads only the first argument, so `--json` before the subcommand hides the command from it.

## What changes

- `Extension` gets two provided methods: `opens_radio` (default `false`) and `run_radio(call, io)` (default: call `run`). The dispatch calls `run_radio` when `opens_radio` is true.
- `install_ctrl_c` gets the product, finds the subcommand as the first argument after the program name that does not start with a hyphen, and installs the handle for identify, read, write, restore, report and declared extensions.
- The MCP server still installs no handle. The side-read commands (read-diagnostic, read-record, files, device-info) keep the default behavior; they need a driver change and have their own issue.
- New requirement R13.14 in `cli-shell`. ADR 0054 (proposed) extends ADR 0019.

## Impact

No gate, driver, schema, binding, exit code or conformance change. Existing extensions compile and behave as before.
