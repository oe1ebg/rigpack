# 0048. Table name declaration with a substitute

**Status:** accepted (owner, 2026-12-20)
**Date:** 2026-12-18

## Context

A table of the fields dictionary holds entries, and a person picks an entry by its name. Today only a reference can say
which text field names its target: the reference `name_field` (frozen, with the F34 export and import by name). Three
gaps remain (capability N13):

- A member list of plain values has no reference, so its entries have no name.
- The open point of `docs/UI-EDITOR.md` section 6 is still open: the UI uses a first-text-column rule and cannot pick a
  substitute for an empty name.
- Each reference to one table repeats the declaration.

ADR 0046 added tagged references and eligible targets, and bumped schema versions additively. This ADR follows the same
pattern.

## Decision drivers

- A schema of `spec/schema/` is frozen: a change is additive and needs the owner's approval (ADR 0041).
- The name of an entry is defined once.
- Every existing dictionary stays valid with the same meaning, and no export, import or build byte changes.
- A shell never shows a substitute as if it were a name.

## Considered options

- **A.** A table-level `name` declaration with `field` and an optional `substitute`.
- **B.** A `substitute` beside the reference `name_field`. This is smaller. But member lists of plain values stay unnamed,
  the open point of UI-EDITOR section 6 stays open, and each reference to one table repeats the declaration.
- **C.** A UI-only rule with no declaration. The UI has this rule today, but it cannot pick a substitute, and the other
  shells get no name.

B and C are not chosen, for the reasons above.

## Decision

Option A. The owner decided this on 2026-12-18.

A table of the fields dictionary may declare `name`, an object with:

- `field` (required): the key of a text field of the table's record. It names an entry.
- `substitute` (optional): the key of a text or number field of the same record. It is shown when the name is empty.

**Empty name.** A name is empty when its value is missing, or when its text is empty or only whitespace after the codec
decodes it. A substitute value shown in place of a name is always marked as a substitute and never shown as the name.

**Schema shape.** All changes are additive.

- `fields.schema.json` goes from 1.2.0 to 1.3.0: `name` on the `table` definition, with `field` (required) and
  `substitute` (optional), both of type `key`. `name` allows no other property.
- `cli_results.schema.json` goes from 1.2.0 to 1.3.0: an optional `substitute_key` in `column_reference`, and `name_key`
  is also given for a member list of plain values.
- `mcp_results.schema.json` does not change: its document tools refer to the `cli_results` definitions, as in ADR 0046.
- `binding_api.schema.json` goes from 1.2.0 to 1.3.0: a description-only minor bump that names the new keys, as in
  ADR 0046.

**Relation to `name_field`.** `name_field` stays valid and frozen. The F34 export and import by name do not change. When
a reference has a `name_field` and its target table declares `name`, a `name_field` that differs from `name.field` is
refused at load. An equal one is allowed, so the name is defined once. A table `name` changes no export, import or build
bytes.

**Loader refusals.** A `field` or `substitute` is refused when:

1. it is not a field of the table's record;
2. it has the wrong type (`field` is not text, or `substitute` is neither text nor number);
3. it is secret;
4. it has a `count`;
5. `field` and `substitute` are the same key.

## Consequences

- The picker, the grid cell and the membership editor use `name_key`, then `substitute_key` (marked as a substitute). The
  address is always shown.
- Without a declaration nothing changes: the first-text-column rule applies.
- A product dictionary may declare `name` but never has to. A product that declares it must declare fields schema 1.3.0
  or later. The version check enforces this, as for ADR 0046.
- **Migration.** None is required: every existing dictionary stays valid and keeps its meaning. A dictionary may move the
  name from its references to the table. The synthetic pack toypacket keeps its reference `name_field`, so the frozen
  path stays tested, and gets a matching made-up table `name` in the code follow-up.
- **Condition for use.** No pack declares `name` until the loader refuses or implements it.
- **Follow-ups.** Both are filed after this ADR merges.
  - (a) The schema change for `fields`, `cli_results` and `binding_api`: the schema files, `spec/schema/frozen.json`
    and `spec/schema/versions.json` (version and sha256 bump, checked by `tools/spec_check.py`), with the owner's
    approval line per schema in the same commit (ADR 0041). These paths are protected, and the owner makes the change.
  - (b) A code issue: the loader, the results in every shell, the toypacket declaration, the UI, and the docs PACKS,
    UI-EDITOR section 6 and CAPABILITIES N13.
