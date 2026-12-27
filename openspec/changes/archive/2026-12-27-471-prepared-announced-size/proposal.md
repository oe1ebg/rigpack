## Why

A pack whose radio announces the image size only in the prepare answer cannot give that size for an unverified model, so the read mode `prepared` fails with `size-mismatch` (issue 471).

## What changes

- A fifth read mode, `prepared-announced`, runs the same prepared machine on the read path. Its expected size is the size that the prepare answer announces, inside `min_size` and `max_size`.
- The driver compares the image length with the announced size itself. The model is still compared.
- The CLI `--mode`, the MCP read tool, Python, wasm and JS accept the name.
- New requirement R8.11 in protocol-framework.

## Impact

`rigpack-proto` (`ReadMode`), the driver (a safety path), the shells and bindings, the binding dictionary and the docs. No schema or schema version changes. `prepared`, writes, restores and their backup reads do not change.
