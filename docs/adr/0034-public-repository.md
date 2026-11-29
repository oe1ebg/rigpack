# 0034. Public repository

**Status:** accepted (owner, 2026-11-29)
**Date:** 2026-11-29

## Context

GitHub Actions minutes of a private repository cost money, and the unit and integration tiers run on every PR on
Ubuntu and Windows. A public repository runs them at no charge.

The coordinator checked on 2026-11-29 whether the repository can go public. Counts only:

- The deny list over the whole history (280 commits, every added line on every branch): 0 hits.
- The deny list over the titles, bodies and comments of all issues and PRs: 2 hits, in the bodies of two early PRs.
  The owner edits those two bodies by hand.
- The CI workflows have no `pull_request_target`, no self-hosted runner and no secrets for PRs from forks.
- The deny tool prints only `file:line`, never the matched text, so its output is safe to show.

The licence so far is "MIT OR Apache-2.0" (decision log row "Stack, tooling, licence").

## Decision drivers

- CI cost of a private repository.
- No radio fact, no oracle material and no deny-listed term may become public.
- jayt and later products fetch rigpack by git tag and should not need credentials.
- One simple licence.

## Considered options

1. Stay private and pay for Actions.
2. Go public.

## Decision

Go public. The owner flips the visibility by hand after this PR is merged, the two PR bodies are edited, and this ADR
is accepted.

The licence is MIT only, with the copyright holder "the rigpack authors". This replaces the earlier
"MIT OR Apache-2.0".

What does not change:

- The oracles stay private and are never referenced (ADR 0009).
- The deny list keeps running in the pre-commit hook, in CI and in the factory leak filter.
- The data policy and `tools/check_no_radio_data.py` stay.
- Nothing is published to crates.io, PyPI or npmjs without the owner's explicit go.
- The owner still merges. No agent merges.

## Consequences

- Every pushed branch, PR, issue and the whole history become public, including commit author names and email
  addresses.
- A deny-list hit pushed by mistake is public at once. GitHub keeps the edit history of PR and issue bodies, and the
  owner deletes those revisions by hand.
- The vendor product names in `SPEC.md` and `SPEC.notes.md` stay. No radio fact is in the repository.
- jayt can fetch rigpack's git tags without credentials.
- The owner sets the Actions option that requires approval for workflows from first-time contributors.
- A root `LICENSE` holds the MIT text, and the Cargo workspace, both npm manifests and the test product's Python
  project declare MIT. The dependency licence policy in `deny.toml` is unchanged.
