# 4. Seed from jayt, freeze jayt's copies, switch over layer by layer

**Status:** accepted; the seed and freeze parts are superseded by [ADR 0010](0010-seed-and-freeze-per-layer.md)
**Date:** 2026-11-10

## Context

jayt is under heavy development. The owner wants to build the kit first and switch jayt over later. The kit has no consumer at the start. An API designed without real code risks a poor fit, and two copies of the same code drift apart.

## Decision drivers

- Reuse tested code instead of writing it again.
- Keep jayt and the kit from drifting during the transition.
- Never weaken jayt's safety behaviour in a switchover.

## Considered options

1. Write the kit from scratch.
2. Copy jayt's radio-neutral modules at one commit (the seed) and generalise them in the kit.
3. Extract the kit only after a second product works.

## Decision

Option 2, decided by the owner on 2026-11-10:

- The seed is jayt `main` after M6 merges. The seed commit records the jayt SHA and the mapping of the paths. The kit takes no git history from jayt.
- jayt's seeded files become frozen paths. They change only for bug fixes. A jayt CI check fails on a commit that touches a frozen path without a `Kit-Port:` trailer, and each such fix is ported to the kit.
- jayt switches over layer by layer: codec, then comms, then shells. A layer switches when jayt's conformance suite and `tools/ci.sh --integration` pass with that layer from the kit, at a time the owner picks.
- Two synthetic packs stand in for a second radio family until the Hytera product uses the kit.

## Consequences

- Good: the kit starts from code that passes jayt's conformance suite.
- Bad: during the transition, every bug fix in a frozen path is made twice.
- Follow-ups: `docs/SWITCHOVER.md` (SPEC R18). The frozen-path list and the CI check are changes in the jayt repository and need the owner's go there.
