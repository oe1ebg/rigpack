# 0054. Ctrl-C for extensions that open a radio

**Status:** proposed
**Date:** 2026-12-28

## Context

ADR 0019 made `Extension` the extension point of the CLI. The CLI binary installs the interrupt handle and the Ctrl-C
thread only for the built-in radio commands. An extension that reads a radio is killed by Ctrl-C before the session
core sends the leave frame. The check also looked only at the first argument, so `--json` before the subcommand hid
the command.

## Decision drivers

- A product command that opens a radio must leave the radio's mode.
- Existing extensions must compile and behave as before.
- The handle must reach the command only through the `RadioIo` that the session core already takes.

## Considered options

1. **Provided methods `opens_radio` and `run_radio` on `Extension`.** No change to `Call` or `Product`.
2. **A field `interrupt` in `Call`.** Changes a public struct and gives the handle to commands that open no radio.
3. **Install the handle for every extension.** A command that ignores the handle could not be stopped with Ctrl-C.

## Decision

Option 1. `opens_radio` defaults to `false`. `run_radio(call, io)` defaults to `run`. The dispatch calls `run_radio`
when `opens_radio` is true. `install_ctrl_c` takes the product and finds the subcommand as the first argument after the
program name that does not start with a hyphen. The MCP server installs no handle. The side-read commands stay as they
are: they need a driver change and have their own issue.

## Consequences

- A product opts in, implements `run_radio` and uses an interruptible driver entry. A command that ignores the handle
  cannot be stopped with Ctrl-C.
- `RadioIo::interrupt` can be `None` (MCP server, tests); the command then uses the driver entry without a handle.
- No gate, driver, schema or binding changes.
