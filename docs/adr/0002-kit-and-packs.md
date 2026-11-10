# 2. A radio-neutral kit, with radios added as packs

**Status:** accepted
**Date:** 2026-11-10

## Context

jayt (Yaesu) and a planned Hytera product need the same radio-neutral layers: field codec, lossless documents, check framework, protocol machines, gate mechanism, transports, bindings, CLI, MCP server and UI. A measurement of jayt found that about 30% of its code is radio-neutral after generalisation, and most of that is in the shells. A communication library alone has little value: the protocols differ most between radio families.

## Decision drivers

- One implementation of the radio-neutral layers for both products.
- Each product keeps its own repository, radio facts, gate rules, fixtures and branding.
- Adding a radio family must not need a change in the kit.

## Considered options

1. A communication library only.
2. A codec and document library only.
3. A library plus a shell kit. Each radio is a pack: its spec plus radio-specific code. Each product builds its own binaries from its packs.
4. One multi-radio application for all radio families.

## Decision

Option 3, decided by the owner on 2026-11-10. Option 1 shares too little. Option 2 leaves the CLI, MCP and UI duplicated. Option 4 removes the separate products, which the owner wants to keep.

## Consequences

- Good: CLI, MCP, binding and UI fixes land once. Both products get the same user experience.
- Bad: the pack interface is a contract that both products depend on. Changes need coordination across repositories.
- Follow-ups: the pack interface (ADR 0003), the seed (ADR 0004), schema ownership (ADR 0005), the safety split (ADR 0006), crate layout (ADR 0007).
