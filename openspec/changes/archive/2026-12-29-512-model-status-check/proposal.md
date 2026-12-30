## Why

The declaration check of R10.16 compares the allowances of the `model_access` hook with the dictionary, but not its model status. A hook can return verified for a model that the version dictionary lists as unverified or does not list. The write policy trusts that status, so such a hook would let a write pass without the allow-unverified flag. The driver has no spec of the pack, so it cannot compare the status.

## What changes

- `DriverPack` gets the required method `spec() -> &'static Spec`, with no default. The driver takes the declared model status only from it.
- The `model_access` row of the declaration check refuses a hook status that is better than `Spec::model_status` (order verified, unverified, unknown) with a `pack` error that names `model_access`, before any line opens, any backup or any frame. An equal or worse status passes as before.
- The check runs at the same entries as before: write, restore write step, live set, and again for the radio's identity.
- R10.21 no longer lists a better model status among the excepted differences.
- Every `DriverPack` of the kit and of its tests implements `spec()`.
- `docs/PACKS.md`, `docs/SAFETY.md` and `CHANGELOG.md` say it, and they state the break of the pack interface. ADR 0056 (proposed) records the decision.

## Impact

Safety path (R10, G3) and a break of the pack interface: a product implements `DriverPack::spec()` and returns the pack's embedded spec. Owner decisions of round 2 apply.
