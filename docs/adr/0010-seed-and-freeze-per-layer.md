# 10. Seed and freeze jayt per layer

**Status:** accepted
**Date:** 2026-11-22

Supersedes the seed and freeze parts of [ADR 0004](0004-seed-from-jayt-freeze-and-switchover.md). Its layer-by-layer
switchover stays.

## Context

ADR 0004 takes one seed at one jayt commit and freezes every seeded jayt file. The codec layer was seeded from jayt
`645c729` (K1). The freeze check was never installed in jayt. In the 12 days after the seed, jayt made 152 commits.
The seeded codec core (walker, document, diff, dump, check) did not change, but `spec.rs` and the schemas did. The
comms and shell layers are not seeded yet. They will be seeded in K2 and K3, weeks from now, and jayt keeps changing
them until then.

## Decision drivers

- Keep jayt's copy and the kit's copy of the same code from drifting apart.
- Do not slow down jayt work on code that the kit has not taken yet.
- A seed should start from the newest tested jayt code, not from a copy that is weeks old.

## Considered options

1. Freeze every layer now, as ADR 0004 says.
2. Freeze nothing until S1, then compare and port everything that changed.
3. Seed and freeze per layer: freeze a layer when the kit seeds it.

## Decision

Option 3, chosen by the owner on 2026-11-22:

- **One seed per layer.** The codec layer is seeded from jayt `645c729`. The comms layer is seeded at the start of K2
  and the shell layer at the start of K3, each from jayt `main` of that day. `docs/SEED.md` records each layer's SHA and
  path mapping.
- **Catch-up before the freeze.** Before a layer's freeze is installed, the kit compares the seeded jayt paths with
  jayt `main` and records every change in `docs/SEED.md`: ported, planned (with a milestone), or not radio-neutral.
- **Freeze per layer.** When a layer is seeded and caught up, its jayt paths become frozen paths. A jayt CI check
  fails on a commit that touches a frozen path without a `Kit-Port:` trailer, and each such fix is ported to the kit.
  Paths of layers that are not seeded yet stay free.
- **Switchover** stays as in ADR 0004: layer by layer, when jayt's conformance suite passes with the layer from the
  kit, at a time the owner picks.

## Consequences

- Good: the kit protects what it holds, and jayt is free everywhere else.
- Good: K2 and K3 start from current jayt code.
- Bad: three seeds and three catch-ups instead of one.
- Follow-ups: the codec-layer freeze in jayt (frozen-path list in jayt's `AGENTS.md`, the `Kit-Port:` check in its
  `tools/ci.sh`), made in the jayt repository with the owner's go. SPEC R2 and R18. `docs/SEED.md` "Drift since the
  seed".
