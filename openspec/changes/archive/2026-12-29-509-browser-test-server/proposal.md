## Why

The two browser tests skip when no local Chromium is installed, so a run can pass without them and the skip is easy to miss. A browser in a container is the way for a machine without a local one.

## What changes

- Both browser tests connect to a Playwright server named by `PW_TEST_CONNECT_WS_ENDPOINT`, with the host's loopback addresses exposed. Without the variable they use the local Chromium as before.
- `tools/ci.sh --integration` checks the server first and fails with a clear message instead of a skip or a fall back. The timing summary has a line for each browser test. With `CI` set, a skipped browser test fails the run.
- `tools/browser_server.py` and `just browser-server` start the server in a container (docker or podman) at the version pinned in the rigpack-js manifest. A test keeps the rigpack-ui pin equal to it.
- Docs, package READMEs and a note in `openspec/notes.md`. No pnpm catalog: rigpack-js is installed as a git dependency with a prepare script, and `catalog:` may not resolve there.

## Impact

Tooling only. The workflow file `.github/workflows/ci.yml` is not changed; the owner does that part later. The owner approved this order on 2026-12-29.
