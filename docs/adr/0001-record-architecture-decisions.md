# 1. Record architecture decisions as ADRs

**Status:** accepted
**Date:** 2026-11-10

## Context

rigpack spans schemas, Rust crates, bindings, shells and packs. Decisions taken in planning sessions would otherwise exist only in chat transcripts.

## Decision drivers

- Later readers and agents must see why, not only what.
- Decisions must be hard to change by accident.

## Considered options

1. A free-form decisions log.
2. MADR-style ADRs, one file per decision, indexed, immutable once accepted.

## Decision

Option 2. Each ADR is `docs/adr/NNNN-title.md`. The template is `0000-template.md` and the index is `README.md`. `tools/check_adr_index.py` checks the index. An ADR is written before the work that depends on it. The owner's go accepts it. An accepted ADR is superseded, never edited. Requirement-level decisions stay in `SPEC.notes.md`.

## Consequences

- Good: every structural choice is reviewable and dated.
- Bad: a little ceremony per decision.
