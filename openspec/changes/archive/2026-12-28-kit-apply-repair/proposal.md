# Repair of Kit::apply (issue 477)

This change modifies R5.10 (lossless-documents), R21.1, R21.6 and R21.7 (table-edits) and R20.6 and R20.7 (secret-fields), and adds R20.8 and R20.9 (secret-fields). It follows [ADR 0053](../../../docs/adr/0053-configuration-over-a-base-image.md) (accepted) and its amendment of 2026-12-28.

## Why

`Kit::apply` of change 477 could give a secret to the wrong entry: it matched secrets by path, so a delete that shifts a table moved a secret to another entry. `channels_delete` of the tag v0.2.0 restores secrets by path in the same way. Apply also compared references of the configuration with the numbering of the base, dropped some edits without a word, and could put a secret or a personal value in a text.

## What changes

- A batch check maps each base entry to its result place and judges references, eligibility and pending paths on the same entry. References in the configuration count in the numbering of the result (R21.7, R5.10).
- A delete policy never changes a reference value that the configuration names. A named reference to a missing entry is refused with `dangling-reference` (R21.7).
- A table secret goes to an entry only when it is certain which base entry it came from. One changed entry keeps the secret of its place with the note `secret-kept` (R20.8). Member lists have their own rule (R20.9).
- `channels_delete` and `Kit::edit` keep each secret with its entry when a delete shifts entries (R21.1).
- An added entry is validated like a set. A member list below its minimum is refused (R21.6).
- Apply refuses a liveness list, a configuration without the model, and every edit it would drop silently (R5.10).
- Apply refuses the odd marker form and a marker where the base holds no secret. No text holds a secret or a personal value. A secret in clear that equals the base secret is no change (R20.6, R20.7).

## Out of scope

Tables by id and slot are not in the random generator of the property test. The rules and the unit tests of the toyclone and toypacket cases cover them.

## Impact

A configuration that the old apply accepted may now be refused (a liveness list, a missing model, an edit that was dropped). Results for valid input do not change, apart from the secret of an entry that a delete shifted. The CHANGELOG says so.
