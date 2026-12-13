# 9. Both products' oracles guide the kit's design and local checks

**Status:** accepted; who consults the oracles, where the mapping lives and how the milestone check runs are superseded in part by [ADR 0042](0042-oracle-use-through-the-factory.md)
**Date:** 2026-11-10

## Context

The owner keeps a private reference implementation, the oracle, for each radio family. jayt already uses the Yaesu one. The kit must cover everything that both radio families need, but it must not contain an implementation for either one. Until now, the kit had no oracle, and only the Hytera product would have shown late whether the kit fits.

## Decision drivers

- The kit must cover the functionality of both radio families before 1.0, not after.
- The oracles stay private and are never published.
- The kit holds no radio-specific implementation and no radio facts.

## Considered options

1. No oracle. The synthetic packs and, later, the Hytera product validate the kit.
2. Both oracles are consulted for design and for local checks, under the rules that jayt uses.

## Decision

Option 2, decided by the owner on 2026-11-10:

- **Consulted, never referenced.** No tracked file names an oracle, its paths, its file or tool names, its document titles or its session or capture identifiers, and no tracked file quotes it. The coordinator keeps the locations in the git-ignored `.local/` brief.
- **Deny lists.** `RIGPACK_DENY_LIST` combines both oracles' deny lists. The pre-commit hook and CI apply it to every commit.
- **Design.** The capability matrix (`docs/CAPABILITIES.md`, SPEC R19) lists every mechanism that either radio family needs, in the kit's own generic words, without radio names. Each row names the kit layer, the requirement and a test. The mapping from a row to an oracle stays in `.local/`.
- **Synthetic packs.** The coordinator designs `toyclone` and `toypacket` so that, between them, they exercise every row of the matrix. All their values are made up.
- **Local checks.** Where it is reasonable, the coordinator compares the kit's generic machinery with an oracle's results on real data. The checks run outside the repositories. The coordinator records only pass/fail counts, without naming the source. Nothing radio-specific is built into the kit for these checks.
- **Subagents** get an oracle location only when their task needs it, and then together with the deny lists.

## Consequences

- Good: gaps show up at every milestone, not after the Hytera product starts.
- Bad: the coordinator does extra work at each milestone. Local checks cannot run in CI.
- Follow-ups: SPEC R19 to R21, the oracle check in every milestone's verification, `AGENTS.md` "Data policy and oracles".
