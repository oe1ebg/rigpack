# 0046. List limits, tagged references and eligible targets

**Status:** accepted (owner, 2026-12-16)
**Date:** 2026-12-16

## Context

`docs/CAPABILITIES.md` plans four edit rules that the field dictionary cannot declare today:

- F40: a reference whose target table is chosen by a tag stored beside it. ADR 0016 left this to a later decision.
- F42: a member list with a minimum member count, with a refusal or a fallback member.
- F44: a reference that accepts only targets whose fields meet a condition.
- F50: a declared capacity for lists by position or id and for member lists, with the limits in the list results.

What exists (ADR 0016): `min_live` of a table, the `count` of a counted field, one `table` per reference, and the
refusal `table-full` for a slot table only. The results of the edit API do not say which list a reference names or how
many entries fit. A reference picker (editor need N5) and a "used and maximum" display (N7) need both.

The kit schemas are frozen (ADR 0041). Each addition needs a minor version and the owner's approval line in the same
commit. This ADR extends ADR 0016; the file of ADR 0016 is not edited.

## Decision drivers

- Every fact is defined once. A number that the dictionary already holds gets no second copy.
- All additions are optional. An existing dictionary and an existing result stay valid and keep their meaning.
- The rules concern edits only. Parse, import and build stay byte-identical, also for a file that breaks a rule.
- Capacities and conditions are pack data, never constants in the kit or the UI.

## Considered options

The options are listed per decision below, because each decision can be settled on its own.

## Decision

The schema parts in this change follow the decisions D1 to D6. The owner settled two points on 2026-12-16:

- **Point A (D2):** a capacity per model is needed now. `capacity` has a second form for it.
- **Point B (D4):** the tag is stored in the record of the target. Tags in an array parallel to the targets are not
  covered.

**Condition for use:** no pack may declare `capacity`, `min_members`, `tag` or `eligible` before the loader refuses or
implements them. This change adds neither (see Consequences).

### D1. One change for all four rules

One signed change holds this ADR and every schema part. The behaviour follows in separate changes: limits (F50, F42),
then the tag (F40), then the condition (F44).

Alternative: one schema change per rule. The schema content is the same, split over three changes with one approval
line per changed schema in each.

### D2. Capacity (F50)

A `position` or `id` table may declare `capacity`, the most entries the list can hold. It has one of two forms:

- one integer, 1 or more, for every file;
- a list with a number per model: `[{"models": ["TP1A"], "capacity": 64}, {"models": ["TP1B"], "capacity": 128}]`.

Rules for the list:

- The models are model codes of `version.json`. The file's model is the model code that the file reports.
- A model that no entry names has no declared capacity, so none is enforced for it. The same holds for a file that
  reports no model code, or one that `version.json` does not list.
- The loader refuses a model that is named twice, in one entry or in two, and a model that `version.json` does not list.
  So a pack whose `version.json` lists no models can use only the integer.
- The schema already refuses an empty list, an entry without models, a model repeated in one entry, a capacity below 1
  and an unknown key.

Three capacities exist already and are not repeated:

- a slot table: its number of slots;
- a list stored in a region or field with a `count`: that count;
- a member list: the `count` of its field.

The loader refuses `capacity`, in both forms, on a table of the first two kinds. An add at the capacity is refused with
`table-full`. A capacity that nothing declares is absent from the results and is not enforced.

Alternatives:

- A capacity on every list, also where a count exists. The schema would gain a second property on the field, and the
  loader would have to compare the two numbers.
- Only the integer. Models of one pack that differ could then be declared only through a region with a `count` per
  layout, and the list form would need a further minor version and one more approval.
- The list must name every model. A pack could then not leave out a model whose capacity is not confirmed.

### D3. Minimum of a member list (F42)

The list field declares `min_members`: a `count`, and `below`, which is `refuse` or `fallback`. With `fallback` it also
names the fallback member, a stored target and, for a tagged list, its tag.

- The property is on the field and not on the reference. A tagged list has one reference per table (D4), and the minimum
  counts the members of the whole list.
- `fallback` is valid only with `count` 1. With a higher minimum the one fallback member could be in the list twice.
- A member is an element that a reference applies to and that does not hold a `none` value of that reference. So an
  element whose tag marks it as unused, or whose tag no reference names, is not a member. A `keep` value is a member.
- The loader refuses `min_members` on a field that no reference names, and a `count` above the `count` of the field. A
  bitmap has no `count`, so it cannot have a minimum.
- The rule covers an edit of the list and the delete of a target. The fallback target is renumbered like any reference.
  When it does not exist, is the deleted entry, or is not eligible (D5), the edit is refused. This differs from
  `on_delete: fallback`, which takes the neighbour of a deleted fallback entry in a `position` table.
- The fallback member goes to the end of a counted list, and to the first element of a fixed array that is not a member.
  The other fields of a member record get their dictionary default; the loader refuses a field without one.
- Where one tag applies to the whole list (D4), the fallback member is set only when that tag equals the tag of the
  fallback; else the edit is refused.
- The minimum of a table stays `min_live`.

Alternative: refuse only. The schema would drop `below` and `fallback`, and `min_members` would be a number.

### D4. Target table chosen by a tag (F40)

The tag is a field of the same record as the target, of an integer, `bits` or `flag` type. Each target table has its own
entry in `references`, with the same `field` and `path` and a `tag` (`field` and stored `value`; a flag is 0 or 1). So
`base`, `none`, `on_delete`, `name_field` and `eligible` stay per table. Two tag values may name the same table.

| Form | Example | Covered |
|---|---|---|
| a member record with a tag and a target | `members`: 8 x {kind, target} | yes |
| two masked parts of one stored word | `members`: 8 x u16, 4 bits kind and 12 bits target, as a record | yes |
| one tag beside a single reference | `kind` beside `target` | yes |
| one tag for a whole list | `kind` beside `members`: 6 x u8 | yes, the tag applies to every element |
| a tag array parallel to the targets | `kinds`: 6 x u8 beside `targets`: 6 x u8 | no, see Alternatives |

- A reference with a `tag` applies only where the stored tag has its value. `drop` removes the whole member record, or
  the element of a list of plain values.
- The loader refuses a tag field with a `count`.
- The loader refuses two references on one path with the same tag value, and a mix of tagged and untagged ones.
- A stored tag that no reference names is kept, and its target value is never renumbered.
- An edit sets a tag and its target together.

Alternatives:

- Also allow tags in an array parallel to the targets: a tag field with the same `count` as the targets, where element i
  has tag i. No need for it is known. It would need no new property, but a new ADR and a change of the description of
  the tag field in the schema.
- One reference with a list of tables. `table` is required today, so it would become optional, and each policy would
  need a form per table.
- The field type `union`. It chooses the record of the bytes but not the table of a reference: both variants have the
  same document path.

### D5. Eligible targets (F44)

A reference may declare `eligible`, a list of conditions on the target's record. All must hold. A condition has the form
of a dependency condition (`eq`, `ne`, `in`, `not_in`). A `none` or `keep` value is always accepted.

- An edit that names an ineligible target is refused, with a code of its own.
- An edit that makes a referenced target ineligible is refused, and the findings name the referrers. This matches
  `on_delete: refuse`.
- A stored reference to an ineligible target is kept. It does not block an edit that leaves it as it is.
- A delete with `on_delete: fallback` whose fallback entry is not eligible is refused.

Alternative for the second point: allow the edit and report a finding. No schema change. A choice per reference would
need one more optional property.

### D6. Result keys

The results get optional keys. A shell that does not know them is not affected.

| Result | Key | Content |
|---|---|---|
| `channel_lists`, per list | `limits` | `capacity` and `minimum`, each only when known and equal for every file of the pack (see below) |
| `channels_get` | `limits` | the limits of the list in the opened file; they win over those of `channel_lists` |
| `channels_get`, per column, and `settings_get`, per setting | `limits` | the same, for a member list |
| the same | `references` | one entry per reference: `list`, `base`, `none`, and, when declared, `keep`, `target_key`, `tag`, `name_key` and `eligible` |

`base` and `none` are included because a picker cannot offer "none" or write a target without them. `keep` lists the
values that name no entry and are not "none": a picker shows them and does not offer them. `channel_lists` knows only the
pack, so a capacity that depends on the layout or the model is only in `channels_get`. `fixed_size` keeps its meaning.

With a capacity per model, `channel_lists` gives `capacity` only when the list names every model of `version.json` with
the same number. `channels_get` gives the capacity of the file's model, and none when no entry names that model. What
`channels_get` says about a file holds for it, also when it gives no capacity and `channel_lists` gives one. The result
key is always one integer, so the list form needs no other result shape.

Columns and settings stay open objects. The two keys are typed in them now. This narrows an open object, and it is
additive all the same, because no kit version has returned a column or a setting with these keys. Once results with these
keys exist, typing them would be a breaking change.

Not solved: `name_key` is absent for a member list of plain values, because the loader allows a `name_field` only on a
reference that holds one value. For such a list, editor need N5 (the target's name in a picker) stays open. It needs its
own decision, for example an optional name field of the table, which is a further schema addition.

Alternatives: required keys, which are a breaking change (a new major version); or no result keys, which drops the
changes of `cli_results` and `binding_api` and leaves F50 and N5 without their data.

### Schema versions

| Schema | Version | Change |
|---|---|---|
| `fields.schema.json` | 1.2.0 | `capacity` of a table; `min_members` of a field; `tag` and `eligible` of a reference; four definitions |
| `cli_results.schema.json` | 1.2.0 | `limits` of a list, also in `channels_get`; `references` and `limits` of a column and a setting; the definitions `list_limits`, `column_reference` and `eligible_condition` |
| `binding_api.schema.json` | 1.2.0 | description only: the minor version of the binding API with the new keys |

`mcp_results` does not change: its document tools refer to the definitions of `cli_results`. Finding codes are open
strings in every schema, so a new code needs no schema change.

## Consequences

- One approval covers the schemas of all four rules. The later changes touch no frozen file.
- This change adds no behaviour. **Until the loader and the engine support a property, the kit accepts it and ignores
  it.** With a `tag` that the engine ignores, an edit of one table also renumbers targets that name another table, and the
  edit is reported as applied. An ignored capacity, minimum or condition lets a forbidden edit through.
- So the first change after this one makes the loader refuse all four properties as not supported. Each behaviour change
  then lifts the refusal of its own property. Until that first change is on main, the condition for use above holds.
- That change also adds a version check: a dictionary that uses one of the properties must declare schema 1.2.0 or
  later. No such check exists yet.
- The binding dictionary lists the new keys in its shapes when the functions return them.
- Not covered: a companion reset (F41), order lists (F39), and a capacity that the radio reports (F48).
