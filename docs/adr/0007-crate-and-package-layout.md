# 7. Crate and package layout

**Status:** accepted
**Date:** 2026-11-10

## Context

The kit has layers with different dependencies. The codec and protocol layers must stay sans-IO and build for wasm. The transports need I/O and platform crates. A product often needs only some layers, and jayt switches over one layer at a time.

## Decision drivers

- Each switchover layer is a separate set of crates.
- The crates without I/O have no `std::net`, serial port, async or `unsafe`.
- The names are short and consistent.

## Considered options

1. One crate with features.
2. One crate per layer, with a `rigpack-` prefix, as in SPEC Design.

## Decision

Option 2:

- No I/O: `rigpack-spec`, `rigpack-codec`, `rigpack-proto`.
- I/O: `rigpack-io`, with serial and USB behind features.
- Shells: `rigpack-cli` (CLI and MCP, a library), `rigpack-py`, `rigpack-wasm`, `packages/rigpack-js` and `packages/rigpack-ui`.
- Tests: the synthetic packs live in `packs/`, and the test product in `products/testkit`.

## Consequences

- Good: a product depends only on the layers it uses. The sans-IO rule can be checked per crate.
- Bad: more crates to version. They are versioned together, as one release.
- Follow-ups: none.
