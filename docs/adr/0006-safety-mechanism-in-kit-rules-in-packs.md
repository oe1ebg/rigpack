# 6. The kit enforces the safety invariants, packs supply the rules

**Status:** accepted; the explicit backup-directory wording is superseded in part by [ADR 0022](0022-default-backup-folder-for-live-writes-and-reads.md)
**Date:** 2026-11-10

## Context

jayt's gate and write path enforce hard rules: allowlists for the read and write paths, a fixed deny list, a dry run by default, a backup before every write, refusal on a mismatch, and a read-back after the write. Some radios write a transformed image (for example compressed), so a check of the frames cannot see which image bytes change.

## Decision drivers

- No pack, binding, client or configuration may bypass an invariant.
- The rules are radio facts and belong to the products.
- The checks must also work for transformed writes.

## Considered options

1. Each pack implements its own gate and write rules.
2. The kit implements the gate mechanism and the write invariants. Packs supply the rules and, where needed, extra matchers.

## Decision

Option 2:

- The kit owns the gate mechanism: read path, write path, deny entries that win, declared opt-ins, and a frame type that only the gate can create.
- The kit owns the write invariants: dry run by default, a live flag plus a backup directory, a full backup read before the write, refusal on a model, image-size or firmware mismatch, and read-back and compare.
- The kit adds an **image-level write policy**: before a write machine builds frames, the kit checks the image change against the pack's writable image ranges.
- Packs supply allowlists, the write set, the deny list, writable ranges, identity checks and extra matchers. A rule change is a spec change in the product and needs the owner's approval there.

## Consequences

- Good: the invariants are tested once, with 100% gate branch coverage, and apply to every pack.
- Bad: a generalised gate is harder to audit than jayt's. The matcher model needs its own review.
- Follow-ups: whether the kit keeps a Python reference twin of the gate is SPEC open question Q1, which the owner decides before K2.
