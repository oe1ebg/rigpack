# 0053. A configuration document applied over a base image

**Status:** proposed
**Date:** 2026-12-26

## Context

A user keeps a plain document of decoded values (the configuration) and wants to put it on a radio. Today the only
way to build a file from it is to import the document over a template with the template merge (`merge_into_template`,
`merge_value`). Six failures of that path were reproduced with a document merged over a template:

1. An indexed entry lands on slot 0, not on its own slot.
2. A shorter list deletes nothing: the template's extra entries stay.
3. Two entries swapped in the document keep each other's undecoded bits.
4. A document that lacks the `layout` key is merged into a template of another layout variant without a refusal, and
   unknown keys are dropped silently.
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
- Bytes that no field decodes are never lost and never invented: they come from the base image.
- Device-owned data of one unit must not reach another unit, also when the base image comes from another unit.
- A wrong pack, model or layout must be refused, not merged.
- The write path (backup, dry run, gate, read back) must not change.
- Device-owned data (data that the radio itself maintains) must be marked by the pack, not guessed.

## Considered options

1. **Keep today's behaviour.** The user merges over a template. Rejected: the six failures stay.
2. **Overlay with the template merge.** Make the merge handle lists and slots. Rejected because of failures 1, 2, 4, 5
   and 6: the merge works on whole values and does not know slots, counts, or the layout variant.
3. **Keyed apply over a base. Chosen.** Walk the configuration and call the existing keyed edit path on a parsed base
   image. It removes failures 1, 2, 4, 5 and 6. It keeps the behaviour of failure 3 on purpose (owner decision 3):
   where the place is the identity of an entry, no document can say that two entries swapped.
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

**Owner decisions of 2026-12-26.** Only these five are the owner's decisions. Everything else in this ADR is the
proposal that the owner accepts or changes with the ADR.

1. A table in the configuration is complete: base entries that it does not name are deleted. A table that the
   configuration does not have stays untouched.
2. Device-owned data gets a new explicit keyword in the pack. It is not derived from `image_policy.preserved` or
   `radio_owned`.
3. The undecoded bits of an entry stay with its place in the table. Apply changes an entry in place, as the set edit
   does. Apply does not detect a move or a swap.
4. In a table with slot identity, the entries that the configuration lists are the live entries. The plain export
   lists only the live entries of such a table.
5. A pack may mark data device-owned only where the loader can prove that a write cannot change it. A pack that
   marks other data is refused when it is loaded.

### Apply

A new `Kit::apply(base, config)` takes a base image and a configuration. It returns the bytes and notes, or a
refusal. It uses the existing keyed edit path on the parsed base. `merge_value` and `merge_into_template` do not
change.

**The envelope.** The configuration names the pack, the model and the layout. A configuration that lacks one of them
is refused. A pack, model or layout that differs from the base is refused. A firmware difference is a note. These
values are compared with the same values of the base: its detection and its own plain document. The detection alone
is not enough, because it reports no firmware and, for some formats, no model. They are never set, also where a
decoded field of the document holds one of them.

**Every value of the document has one of these rules:**

| What the document holds | Rule |
|---|---|
| The envelope keys (`radio`, `pack`, `layout`) and a field that holds the model or the firmware | Checked as the envelope says; never set |
| A field that identifies the format or places other data (a magic value, a directory entry) | The packs declare these as `decoded` today, and how a pack marks them is open (open point f). Until then such a field follows the rule for a decoded field: an equal value is no change, and a changed value must pass the check of the result |
| The key of an entry that carries its identity (`index`, a slot, an id) | Read to match the entry; never set |
| A table that the pack declares (ADR 0016) | Complete (decision 1); entries matched by the declared identity: position, slot or id |
| A decoded field outside a table, in any section | Set. An absent key keeps the value of the base |
| A list of values outside a table | Replaced as a whole; a counted list is refitted with its tail |
| A list of records that is not a declared table | Matched by position; another length is refused |
| A derived field | Not set: the edit path computes it. A note when the document's value differs from the result |
| A device-owned field, and the informational section that holds it | Ignored, with a note |
| A secret field | A redacted value or an absent key keeps the secret of the base. A value in clear is set, with a note; the secret guard of the write path decides as today (SPEC R20) |
| Lossless-only keys, the `source` section, tail keys, a liveness list | Ignored, each with a note |
| Any other key | An error that names the key |

A format whose document has a form that this table does not cover, for example an attribute table, is refused by
apply as a whole until a rule for that form exists.

**Table entries.**

- An entry that the base also has is set in place. Its undecoded bits stay (decision 3). A field key that the entry
  does not have keeps the value of the base.
- An entry that the base does not have is added. A field key that a new entry does not have is an error that names
  the key. The undecoded bits of a new entry are those that the add edit gives.
- A base entry that the configuration does not name is deleted (decision 1).
- In a table with slot identity, an entry is live when the configuration lists it (decision 4). The liveness bitmap
  changes only through adds and deletes.
- A slot delete leaves the record as a stale slot (ADR 0016). The decoded values of a deleted entry therefore stay in
  the image until the slot is used again. Apply does not clear them.

**No change, no effect.** A value equal to the base is no change. Checks, table limits and derived values apply
only where something changes. A configuration that changes nothing gives the bytes of the base, also when the base
holds stale derived values, a reference to a dead slot or a table below its `min_live`.

**One transaction.** Apply is all or nothing, and its rules are checked against the result, not after each step:

- A reference is valid when its target exists in the result. A set may name an entry that the same configuration
  adds. A delete is not refused because of a referrer that the same configuration points elsewhere.
- The delete policy of the pack (`on_delete`) applies to a referrer that the configuration does not have.
- Table limits (capacity, `min_live`) hold for the result of a table that changes.
- A refusal gives no bytes.

The edit core checks each edit when it is applied. No fixed order of deletes, sets and adds passes every valid
configuration: it was reproduced that "deletes first" refuses a set that names a new entry and a delete of an entry
whose referrer is changed later. How the edit core checks a batch against its result is the first task of the
implementation, and it must not put a second copy of the reference rules into apply.

To move an entry together with its undecoded bits, a user calls the move edit on the image. The configuration
cannot say it. Apply does not use the move edit.

### The plain export

- It has no tail keys and no source file size.
- In a table with slot identity it lists only the live entries, each with its slot. It does not hold the liveness
  list. Other per-slot lists stay.
- Device-owned fields are in an informational section.
- It keeps derived fields, as today.

The plain export of a file of a format that apply accepts, applied over that file, gives the same bytes: every value
it holds is equal to the base and so is no change, or is ignored or only checked by a rule of the table above.

A plain document of a table with slot identity can no longer be built without a base. The plain import of such a
document is refused with a message that names apply.

### The device-owned keyword

An additive, optional ownership mark on fields and regions in the fields schema, with an evidence mark ([C], [E] or
[?]). The plain export puts such fields in an informational section. Apply ignores them, with a note. This is an
additive schema change under the freeze of ADR 0041; the owner approves it in the frozen record. Its schema version
comes after 1.4.0 (taken by ADR 0052). This ADR names no number: the implementation issue reserves it.

### The base image and another unit

Apply cannot know whether the base image comes from the target unit. Two base images are in use:

- The read of the target unit itself. This is the normal case.
- The backup of another unit of the same model, for example an old unit as the base for its replacement. Then the
  undecoded configuration bytes of the old unit reach the new one, which is wanted, and its device-owned bytes must
  not.

The protection is the write path, which does not change. Decision 5 limits the mark to what that path protects on
every unit and in every run. For a protocol that writes the range of a marked field or region, the loader that sees
both dictionaries accepts the mark only when the whole range is one of these:

- inside a static range of `image_policy.preserved`. A difference then refuses the write;
- a whole range, without a bit mask, of every `radio_owned` set, where a default set without markers exists and the
  part does not belong to a write kind such as `clone`. The bytes of the target are then taken in every write.

The proof is made on the declarations that the driver and the image policy use, not on a second reading of a
dictionary file: the radio-owned declaration that the pack hands to the driver (its default is empty) and the
protocol that the image policy loads. A pack whose declarations for the driver differ from the checked dictionary
is refused. A correct dictionary with a missing hook must not pass.

The loader refuses every other mark. It does not count:

- a `radio_owned` set that a marker chooses, when another set or no set can apply;
- a bit merge, which covers only the masked bits;
- a part of a write kind, which applies only when the operator names that kind;
- a `preserved` part with a resolver, whose ranges exist only over a backup.

The rule adds a refusal at load. It widens nothing and changes no decision of a write. A format that no protocol
writes has no rule to pass.

**What stays unprotected.** These carry no mark, and for them the pack's own declarations are the only protection:

- device data whose place differs per unit or layout, which only a resolver or a marker-chosen set can name;
- device data inside a field that also holds user bits;
- device bytes that nobody has identified.

With a base from another unit, such bytes are written where the pack declares the range writable and nothing else
names it. A pack states this limit for its radios, and `docs/PACKS.md` says that the target's own read is the base to
use when the pack has such data.

Pack rule, for `docs/PACKS.md` later: a device-owned range that a write covers is declared `radio_owned` in every
set, not only `preserved`. With `preserved` alone, the write of an image that was built over another unit's backup is
refused. With `radio_owned`, the bytes of the target are taken and the write goes on.

### Scope

- The write path does not change: read to a file, apply to a file, then write as today. There is no one-shot
  apply-to-radio, because the plan digest covers the image, which must exist before the dry run.
- Another model: apply refuses it. The existing way is `convert` with a conversion rule of the target pack
  (ADR 0018), which can carry settings, over a template or the defaults of the target model. The channel profile of
  ADR 0049 is accepted and not built; it carries no settings.
- The lossless export stays for tests and diagnostics (R5.9).

### Open points

- **(a) `radio_owned` and `preserved` on one range.** The module text of `crates/rigpack-proto/src/preserve.rs` says
  that the merged image still goes through the unchanged image policy. A range in both then holds the bytes of the
  backup when the policy compares it, and the write is not refused. This is read from the code and not run. The
  implementation adds a fake-radio case for it.
- **(b) Move.** A slot move needs a free target slot and leaves the vacated record as a stale slot (ADR 0016). That
  explains the old record that stays visible in the source slot. Apply does not use the move edit.
- **(c) `unset_value` (ADR 0052).** For an absent key, apply keeps the value of the base. For a value that means not
  set, apply writes that value as the document value, as an edit does. The check accepts such a value once the work
  of ADR 0052 is built.
- **(d) Set in place outside channel lists.** The edit functions name channel lists and settings. Whether every
  table and every section has a keyed set path is not checked. The implementation states the smallest addition.
- **(e) The proof of decision 5 in detail.** Three things are open for the implementation, and each is settled
  toward refusal: the proof covers every place where a field is stored (a pack may store a value twice, and a table
  may get its place at run time; an unknown place is refused); "a protocol writes the range" needs a definition
  from the block plan; and the protocol schema has no link to a file format today, so "a format that no protocol
  writes" cannot be decided yet.
- **(f) Fields that identify the format or place other data.** A magic value and a directory entry are `decoded`
  fields in the synthetic packs, and the kind `structure` is used by no field there. Whether a pack marks such a
  field so that apply never sets it, and with which keyword, is open. The check that an import gets refuses a file
  that is no longer recognised, but it does not find all damage: a smaller record size in a directory entry passes
  it and cuts fields of that table.
- **(g) Out of scope:** refusing every plain import without a base, a one-shot apply-to-radio command, a clear
  option for stale slots, and settings in the profile of ADR 0049.

### Proposed requirement text (for a later requirements change, not a current requirement)

The apply rule. Each scenario is proposed text.

- WHEN a configuration has a table entry with slot 5 THEN the entry lands on slot 5 of the base.
- WHEN a configuration table does not name a live entry of the base THEN that entry is deleted.
- WHEN a configuration does not have a table THEN the table of the base is unchanged.
- WHEN an entry of the configuration changes decoded values of a live base entry THEN the undecoded bits of that
  entry are unchanged.
- WHEN a configuration lists an entry for a slot that is not live in the base THEN the slot is live in the result.
- WHEN a field of the configuration names an entry that the same configuration adds THEN apply accepts it.
- WHEN a configuration deletes an entry and points its only referrer elsewhere THEN apply accepts it.
- WHEN a change leaves a reference without a target, or a changed table breaks a limit, THEN apply refuses and gives
  no bytes.
- WHEN a new entry lacks a field key THEN apply refuses with an error that names the key.
- WHEN a configuration has a derived field THEN apply does not set it.
- WHEN a configuration has an unknown key THEN apply refuses it with an error that names the key.
- WHEN a configuration lacks the pack, the model or the layout, or one of them differs from the base, THEN apply
  refuses.
- WHEN a configuration has a device-owned field THEN apply ignores it with a note.
- WHEN the plain export of a file of a format that apply accepts is applied over that file THEN the bytes are the
  same, also for a file with stale
  derived values or a table below its limit.
- WHEN a configuration holds the model or the firmware THEN apply compares it with the base and does not set it.
- WHEN the declarations that the driver uses differ from the dictionary that the proof read THEN the pack is refused.
- WHEN a plain export is made THEN it has no tail keys, no source file size and, for a table with slot identity,
  only the live entries.
- WHEN a pack marks data device-owned in a written range that the loader cannot prove protected THEN the pack is
  refused at load.

## Consequences

- Follow-up work: a change folder (lossless-documents, table-edits, gate for the loader rule), the device-owned
  keyword in the fields schema with a reserved version, a batch check in the edit core, `Kit::apply`, the binding
  and CLI entries, and the text for `docs/PACKS.md`.
- The loader rule of decision 5 is a new refusal in a pack loader next to the gate rules. It is the owner's decision
  in this ADR (SPEC R9).
- The mark is a guarantee only where the loader can prove it. A pack with device data in a place that varies cannot
  mark it; for such a pack the target's own read is the only safe base.
- The plain export of every pack with a slot table changes, with its plain sidecars. The harness case "a plain
  export imports to a file with the same plain document" becomes "a plain export applies over its own file to the
  same bytes" for such tables.
- The owner must accept this ADR before dependent work starts.
- A user needs a base image to apply a configuration.
- A deleted entry leaves its values in the image as a stale slot.
