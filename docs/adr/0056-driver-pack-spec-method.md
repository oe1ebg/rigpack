# 0056. DriverPack has a required spec() method and the driver checks the model status

**Status:** accepted (owner, 2026-12-30)
**Date:** 2026-12-29

## Context

A pack's `model_access` hook returns the verification status of a model with its two allowances. The status must come
from the pack's version dictionary (ADR 0033, P43). The declaration check of R10.16 compares the allowances of the hook
with the dictionary, but not the status. A hook that returns verified for an unverified or unknown model makes the write
policy skip the allow-unverified flag. The driver holds no spec of the pack, so it cannot make the comparison.

## Decision drivers

- No hook may give a model a better status than the version dictionary.
- The declared status comes only from compile-time pack data. No caller, file or environment variable supplies it.
- The change to the pack interface must be small and the compiler must find every pack that misses it.
- Reading and the gate stay as they are.

## Considered options

1. **A required version-text constant** on the pack, parsed by the driver. Rejected: a second copy of the dictionary
   text, and a second parser in the driver.
2. **A method that lists the models and their status.** Rejected: the pack then states the status a second time, which
   is the fault this change closes.
3. **A required method `spec() -> &'static Spec` with no default. Chosen.** The pack returns the spec it already embeds.

## Decision

Option 3.

- `DriverPack::spec()` returns the pack's embedded spec. It has no default.
- The declaration check compares the status of the `model_access` hook with `spec().model_status(model)`. The order is
  verified, unverified, unknown. A better hook status ends the run with a `pack` error that names `model_access`,
  before any line opens, any backup or any frame. An equal or worse status passes.
- The check runs at the entries where the declaration check runs today.
- No driver option, binding argument or MCP parameter takes a spec or a status.

## Consequences

- A break of the pack interface: every product implements `DriverPack::spec()` and returns the pack's embedded spec.
  CHANGELOG.md and docs/PACKS.md say so.
- A pack whose hook agrees with its dictionary behaves as before.
- No schema version changes.
