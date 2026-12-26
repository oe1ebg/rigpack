# 0053. A configuration document applied over a base image

**Status:** proposed
**Date:** 2026-12-26

## Context

A user keeps a plain document of decoded values (the configuration) and wants to put it on a radio. Today the only
way to build a file from it is to import the document over a template with the template merge (`merge_into_template`,
`merge_value`). Six failures of that path were reproduced with a document merged over a template:

1. An indexed entry lands on slot 0, not on its own slot.
2. A shorter list deletes nothing: the template's extra entries stay.
3. Two swapped entries keep each other's undecoded bits.
4. A document for another layout variant is not refused, and unknown keys are dropped silently.
5. A changed entry count fails when the tail key is missing.
6. A full export fails over a file with other counts, because the export carries the source file size.

There are two opposite answers to the question "where do the undecoded bytes come from":

- Take them from the target radio at write time. The document then holds only decoded values, and the image of the
  radio supplies the rest.
- Keep the raw image and lock it to the model. The document is then tied to one image and cannot be shared as a
  plain list of values.

The kit already has the first half of the first answer: a write reads a full backup of the target before it writes. It
has no rule for how a configuration meets a base image.

## Decision drivers

- A configuration must say what it means: a table in it is complete, or it is absent.
- Bytes that no field decodes must never come from a file that was made for another radio.
- A wrong pack, model or layout must be refused, not merged.
- The write path (backup, dry run, gate, read back) must not change.
- Device-owned data (data that the radio itself maintains) must be marked by the pack, not guessed.

## Considered options

1. **Keep today's behaviour.** The user merges over a template. Rejected: the six failures stay.
2. **Overlay with the template merge.** Make the merge handle lists and slots. Rejected because of the six reproduced
   failures: the merge works on whole values and does not know slots, counts, or the layout variant.
3. **Keyed apply over a base. Chosen.** Walk the configuration and call the existing keyed edit functions on a parsed
   base image.
4. **Derive device ownership from the write policy.** Use `image_policy.preserved` or `radio_owned`. Rejected: the
   policy is per target and below field level, so the codec cannot see it, and `preserved` also covers user settings in
   the synthetic pack.

## Decision

Option 3. Three artifacts, each with one owner:

| Artifact | Holds | Lives |
|---|---|---|
| Configuration | Decoded user-owned values, as a plain document | The user's file |
| Base image | Every byte of one radio, from a radio read or a backup | A file or backup; never inside the document |
| Device-owned data | Data that the radio maintains itself | The target radio only; never from a file |

**Owner decisions of 2026-12-26:**

- A table in the configuration is complete: base entries that it does not name are deleted. A table that the
  configuration does not have stays untouched.
- Device-owned data gets a new explicit keyword in the pack. It is not derived from `image_policy.preserved` or
  `radio_owned`.

### Apply

A new `Kit::apply(base, config)` takes a base image and a configuration. It returns bytes and notes. It walks the
plain document and calls the existing keyed edit functions (set, set-many, add, delete, move, settings set) on the
parsed base. `merge_value` and `merge_into_template` do not change.

- Settings apply key by key.
- Table entries match by slot or by index. A moved entry keeps its undecoded bits.
- An unknown key is an error.
- Lossless-only keys, the `source` section and tail keys are ignored, each with a note. The tail is refitted.
- A pack or model mismatch with the base is refused.
- A firmware difference is a note.

### The device-owned keyword

An additive, optional ownership mark on fields and regions in the fields schema, with an evidence mark ([C], [E] or
[?]). The plain export puts such fields in an informational section. Apply ignores them, with a note. This is an
additive schema change under the freeze of ADR 0041; the owner approves it in the frozen record. Its schema version
comes after 1.4.0 (taken by ADR 0052). This ADR names no number: the implementation issue reserves it.

### Scope

- The write path does not change: read to a file, apply to a file, then write as today. There is no one-shot
  apply-to-radio, because the plan digest covers the image, which must exist before the dry run.
- Another model goes through the profile of ADR 0049, over a base of the target model. Settings have no cross-model path.
- The lossless export stays for tests and diagnostics (R5.9).
- Pack rule, for `docs/PACKS.md` later: a device-owned range that a write covers is declared `radio_owned`, not only
  `preserved`.

### Open points

- **(a) `radio_owned` and `preserved`.** A range may be named by both. `radio_owned` makes the driver take the bytes
  from the radio's backup (see the radio-owned parts in `docs/SAFETY.md`); `preserved` only keeps them out of the
  user's edits. Settled: overlap is allowed, and `radio_owned` wins at write time. The new keyword is a separate
  mark for the codec and does not replace either.
- **(b) Move leaves the old record visible.** The observation is that `channels move` leaves the old record visible in
  the source slot. `channels_move` (`crates/rigpack-codec/src/edit_api.rs`) hands one `Edit::Move` to the edit core,
  and the cause below that call is not shown in this ADR. This is a **blocking open item for apply**: apply does not
  rely on move until the cause is found and the behaviour is settled in the implementation issue.
- **(c) `unset_value` (ADR 0052).** For an absent key, apply leaves the base value untouched. For a value that means
  not set, apply writes that value as the document value, as an edit does. Both are accepted by the check.
- **(d) Out of scope:** refusing a plain import without a base, a one-shot apply-to-radio command, and settings in the
  profile of ADR 0049.

### Proposed requirement text (for a later requirements change, not a current requirement)

The apply rule. Each scenario is proposed text.

- WHEN a configuration has a table entry with slot 5 THEN the entry lands on slot 5 of the base.
- WHEN a configuration table has fewer entries than the base THEN the base entries that it does not name are deleted.
- WHEN two entries swap places THEN each keeps its own undecoded bits.
- WHEN a configuration has an unknown key THEN apply refuses it with an error that names the key.
- WHEN the pack or model of the configuration differs from the base THEN apply refuses.
- WHEN a configuration has a device-owned field THEN apply ignores it with a note.
- WHEN a plain export is made THEN it has no tail keys and no source file size.

## Consequences

- Follow-up work: a change folder (lossless-documents, table-edits, pack-interface), the device-owned keyword in the
  fields schema with a reserved version, `Kit::apply`, the binding and CLI entries, and the text for `docs/PACKS.md`.
- The owner must accept this ADR before dependent work starts.
- A user needs a base image to apply a configuration. A plain import without a base stays possible until a later
  change refuses it.
- Item (b) can delay the use of move inside apply.
