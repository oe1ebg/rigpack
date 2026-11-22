# 11. Changes delivered by the factory, signed with an automation identity

**Status:** accepted
**Date:** 2026-11-22

## Context

Until now, agents committed without a signature, the owner re-signed every commit before a push, and every push and
PR waited for the owner. The owner now delivers changes to rigpack and jayt with the radio-cps-factory workflow
(policy in `.archon/radio-cps-factory.json`). A factory run approves its specification with the owner, signs its
commits with a separate automation identity, pushes a branch without force and opens a pull request. It never merges.

## Decision drivers

- The owner should not have to touch a key for every agent commit.
- A signature must show which identity made a commit.
- The owner keeps control over what reaches `main`.

## Considered options

1. Keep owner re-signing for every commit, factory runs included.
2. Accept commits signed by the automation identity. The owner approves at the specification and at the merge.

## Decision

Option 2, decided by the owner on 2026-11-22:

- A factory run signs its commits with the automation identity. Those commits are not re-signed by the owner.
- A factory run may push its branch (never with force) and open a pull request, after the owner approved its
  specification. Everything the factory policy names stays as the policy says: protected paths, safety paths, checks
  and deny lists.
- The owner merges. No agent merges, and no agent enables auto-merge.
- An agent in an interactive session works as before: it commits without a signature, asks before a push or a PR, and
  the owner re-signs before the push.
- `.archon/*` is a protected path. A change to the factory policy needs the owner.

## Consequences

- Good: factory runs finish without waiting for a key touch.
- Bad: `main` holds commits of two signing identities. An automation signature proves the identity, not an approval.
- Follow-ups: SPEC Constraints and Build handoff, `AGENTS.md` Conventions.
