# 3. Packs are Rust crates linked at compile time

**Status:** proposed
**Date:** 2026-11-10

## Context

A pack supplies a radio's spec (layouts, dictionaries, allowlists) and its radio-specific code. jayt's safety rule says that nothing at run time may widen a gate: the allowlists come from a spec embedded in the binary (jayt `docs/SAFETY.md`). A pack that a binding, an MCP client or a configuration file could load at run time would break that rule.

## Decision drivers

- No run-time path may change an allowlist, a write set or a writable image range.
- Packs need code: container formats, transformations, checks and machines cannot all be data.
- The same pack must work in the CLI, the bindings, wasm and the desktop app.

## Considered options

1. Packs as data files loaded at run time.
2. Packs as dynamic libraries (plugins).
3. Packs as Rust crates that implement the kit's pack traits and embed their spec with `include_str!`. A product builds from a static list of packs.

## Decision

Option 3. Option 1 breaks the safety rule. Option 2 has no stable Rust ABI, does not work in wasm, and also loads code at run time.

## Consequences

- Good: the binary holds exactly the allowlists that were reviewed. wasm and native builds work the same way.
- Bad: adding a radio needs a new build of the product. That is intended.
- Follow-ups: the exact trait split is decided in an ADR before K1. A test proves that no public API accepts a spec, a pack or an allowlist at run time (SPEC R7).
