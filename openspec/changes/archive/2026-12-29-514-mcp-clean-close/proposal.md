## Why

Each MCP session ended with a panic. The protocol runtime was a current-thread Tokio runtime without timers, and rmcp needs a timer when the input closes. The server ignored the result of the wait for the protocol task, so the process still exited 0 and an answer in progress (for example to `tools/list`) could be lost.

## What changes

- The Tokio `time` feature is on and the protocol runtime enables timers.
- The result of the wait for the running service is no longer ignored: a join error (a panicked protocol task) or a panic of the protocol thread writes an error on stderr and gives the failure exit code.
- R14.10 states the end of a session.

## Impact

No tool, schema, answer or radio-access rule changes. No new dependency.
