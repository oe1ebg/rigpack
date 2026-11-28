# 0027. Soft model mismatch

**Status:** accepted (owner, 2026-11-28)
**Date:** 2026-11-25

## Context

`docs/SAFETY.md` invariant 6 reads: "**Refusal on mismatch.** The driver refuses to write on a model, image-size or
firmware mismatch with the file." Driver step 5 checks the backup's identity against the image's identity in this
order and names both values in each error. Its error codes are `model-mismatch`, `firmware-mismatch`, `size-mismatch`
and `backup-unknown`.

Capability row P34 names a case that the hard refusal handles badly: two models that differ only in fields the pack
declares as variant fields (for example a sales region or a band variant of the same family). The file and the radio
carry the same memory layout, so the difference is harmless, but the driver refuses it. The operator has no way to say
"I know, write anyway", except to edit the file's identity by hand, which is worse than a confirmed difference.

The decision must not weaken the refusal for an image-size or a firmware mismatch, and it must not let a run-time
input widen what counts as a variant.

## Decision drivers

- A size or firmware mismatch stays a hard refusal.
- What counts as variant-only comes from the compiled-in pack and never from a run-time input (invariant 8).
- The operator confirms explicitly, per write. A default or a stored setting never confirms.
- The same confirmation idea in every shell: CLI, Python binding and MCP (plan tokens, ADR 0021).
- The smallest change of the invariant text, because a change of an invariant needs the owner's approval.

## Considered options

1. **Keep the hard refusal, with no soft level.**
   - Pro: no change of an invariant, nothing new to test.
   - Con: a harmless variant difference stays unwritable; operators work around the check.
2. **A variant set that the pack declares at compile time, with an explicit confirmation flag in the CLI and the Python
   binding, and a plan-token style confirmation in MCP (ADR 0021).** The pack lists, as compile-time data, the
   variant fields and the model pairs that differ only in them. If the model differs and the pair is in the set, the
   driver refuses with a confirmation-required code unless the caller passes the confirmation. In the CLI and the
   binding the confirmation is a flag. In MCP the dry-run plan reports the variant difference and the plan token
   covers it, so the live call confirms the very difference the plan showed.
   - Pro: the operator can write a harmless variant difference and every confirmation is explicit and recorded in the
     plan.
   - Pro: the set is compile-time pack data, so no run-time input widens it.
   - Con: it changes invariant 6 and driver step 5, and the shells get a new flag and a plan-token field.
3. **A soft level only in the dry run: the plan reports a variant-only difference, and a live write still refuses.**
   - Pro: a small change; the operator sees why the refusal happens.
   - Con: it does not solve the problem, because the live write still cannot proceed.

## Decision

Option 2: a pack-declared variant set with an explicit confirmation.

Whatever the option, these points hold and are part of this decision:

- An image-size mismatch and a firmware mismatch stay hard refusals (`size-mismatch`, `firmware-mismatch`). The
  confirmation never applies to them.
- The variant set is compile-time pack data only. No file, environment variable, configuration, MCP client or binding
  call adds a variant field or a model pair.
- The confirmation narrows nothing and widens no gate. It does not change a single gate admission, the write policy
  or the read back. The backup, the image policy and the read back after the write run as before.
- A model difference outside the variant set stays a hard refusal (`model-mismatch`).

## Consequences

SAFETY.md text that would change. This is a change of an invariant and **needs the owner's approval**. This ADR does
not edit `docs/SAFETY.md`.

- Invariant 6, current text: "The driver refuses to write on a model, image-size or firmware mismatch with the file."
  Proposed replacement: "The driver refuses to write on an image-size or firmware mismatch with the file, and on a
  model mismatch unless the models differ only in variant fields that the compiled-in pack declares and the operator
  confirmed that difference explicitly for this write."
- Driver step 5, current row: "The backup's identity matches the image's, in this order (each error names both
  values)", with the error codes `model-mismatch`, `firmware-mismatch`, `size-mismatch`, `backup-unknown`.
  Proposed: the model comparison is split. A variant-only difference without the confirmation ends with a new code
  `variant-confirmation-required`, which names both models and the variant fields; with the confirmation the check
  passes. `model-mismatch` stays for every other model difference, and `firmware-mismatch` and `size-mismatch` stay as
  they are.
- The dry-run plan reports a variant-only difference and the missing confirmation. The pack declaration gets a new
  variant set in the pack dictionary; the loaders check it. The CLI and the binding get a confirmation flag. The MCP
  plan token covers the reported difference.

Good: harmless variant differences become writable with an explicit, visible confirmation. Bad: one more rule in the
driver, a safety path, and one more error code. Follow-ups: when the owner accepts this ADR, a `toyclone` variant
model and fake-radio transcripts in `conformance/` prove it, and row P34 changes from `planned` to `covered`.
