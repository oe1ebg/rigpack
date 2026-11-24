# 0016. Table edits, references and derived values

**Status:** accepted (owner, 2026-11-24)
**Date:** 2026-11-24

## Context

A radio's data holds tables (channels, zones, lists) and values that name an entry of a table: a zone names its first
channel, a list holds member channels, a bitmap marks slots. Adding, deleting or moving an entry changes what those
values must say. Other values depend on the data and must follow an edit: a count, a copy of a value, a flag, a bitmap
of channels by frequency class. A kit that only reads and writes whole files leaves this to every product and every
program that edits a document, and each gets it slightly wrong (a dangling reference, a stale count).

SPEC R21 asks the kit to edit tables with reference renumbering and derived values, from the field dictionary and
without radio facts in code. The dictionary already holds records, fields, regions and check rules; nothing in it says
which list is a table or which field names an entry.

## Decision drivers

- Every fact is defined once, in a pack's dictionary, and code carries no second copy (SPEC R3).
- Rules are semantic checks of the dictionary and live once, in the Rust loaders (AGENTS, "Spec first").
- An edit must be atomic and must never produce a file the codec would not read back byte for byte (SPEC R5).
- The lossless document is the one complete view of a file; `parse -> build` stays byte-identical, also for a file
  whose derived values are out of step.
- The schema change is additive: every existing dictionary stays valid (SPEC R3).

## Considered options

1. **Edit bytes in place.** Needs the layout of every table in code. Rejected: it duplicates the dictionary and a
   directory with run-time sizes cannot be edited that way.
2. **A new dictionary file** (`tables.json`) with its own schema. Clean, but the rules refer to record and field keys
   of `fields.json`, so every check would need both files and two versions would have to agree.
3. **Three new sections in `fields.json`** (schema 0.1.4): `tables`, `references`, `derived`. Edits work on the
   lossless document and the build does the rest.

## Decision

Option 3. The dictionary names:

- **Tables** (`tables`): the document path of the list, its record, an identity, optionally a sort rule and
  `min_live`. The identity says how a reference names an entry: by `position` (index in the list), by `slot` (the list
  holds every slot of a fixed capacity and a liveness bitmap, `live`, says which are in use; a delete leaves the
  record as a stale slot) or by `id` (a stable integer field of the record).
- **References** (`references`): a referrer is a scalar field, a list of values (a member list, a fixed array) or a
  per-slot bitmap. A reference names the table, a `base` (0 or 1) for position and slot identity, `none` values and
  `keep` sentinels that are never renumbered, a delete policy and a move behaviour.
- **Delete policies** (`on_delete`): `refuse` (the edit is refused with a `dangling-reference` finding per referrer),
  `clear` (the first `none` value), `drop` (remove the element of a counted list or bitmap), `gap` (set the element to
  `none` and keep the length), `fallback` (a given target, renumbered like any reference).
- **Moves** (`on_move`): `follow` (default) renumbers a reference with the entry, `stay` keeps its value. A move in a
  sorted table is an invalid request. A slot move needs a free target slot and leaves the vacated record as a stale slot.
- **Sort rules**: a sorted table keeps its entries ordered by a key of the record after every add, stable for equal
  keys; position references are renumbered like any insert.
- **Derived values** (`derived`): `count`, `copy`, `member_at`, `compare`, `class_bitmap` and `referenced`, with the
  parameters each kind needs. They are recomputed after the edits of one call, in dictionary order.

`Kit::edit(&Parsed, &[Edit])` takes the lossless document of the parsed file, applies `Add`, `Delete` and `Move` in order,
renumbers references, recomputes derived values and builds the bytes with the secrets of the original. The result is
applied (document, bytes, notes) or refused (findings, no bytes). An invalid request is an `Error` that names the table
and never holds a value of the file. Findings use the generic codes `dangling-reference`, `table-full` and `min-live`.

Derived values change only through an edit. Parse, import and build never recompute them, so a file with stale derived
values still round-trips byte for byte. A table whose reference is chosen by a tag field, a table with a separate order
list over physical slots, record checksums as derived rules and a check rule for stale derived values are follow-ups.

## Consequences

- Every pack that wants edits describes its tables and references in `fields.json`; nothing in code is per radio.
- The loader refuses a bad rule at load time with the key of the entry; the schema checks only shapes.
- Edits are testable without a radio: both synthetic packs carry made-up tables and the conformance runner replays
  edit cases whose expected bytes the fixture generator computes independently.
- Table identity by tag field, re-slotting and record checksums are not covered and need a later decision.
