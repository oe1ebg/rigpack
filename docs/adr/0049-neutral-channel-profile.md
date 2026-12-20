# 0049. A neutral channel profile, mapped by each pack as data

**Status:** accepted (owner, 2026-12-20)
**Date:** 2026-12-18

## Context

The kit edits tables, fields and references (ADR 0016, ADR 0046), but it does not know what an entry means. A channel
is an entry of some table of some pack. Nothing in the kit says that a field holds a receive frequency, a CTCSS tone or
a DMR colour code.

This has three costs:

- **Conversion is pairwise.** A conversion rule lives in the target pack and names one source pack and format
  (ADR 0018). With N formats that exchange channels, the packs need up to N × (N − 1) rules.
- **Conversion stops at the product boundary.** `Kit::convert` refuses a source pack that is not in the kit. Each
  product is its own build with its own packs (ADR 0002, ADR 0003). So no rule can take a channel list from one product
  to another.
- **Every shell sees only pack field keys.** An MCP client, the UI or a script must learn each pack's dictionary before
  it can say "add a channel on timeslot 2". The README names an MCP server for AI tools as a main output of the kit, so
  this cost falls on a main user.

Frequencies, bandwidth, CTCSS and DCS tones, and the DMR colour code, timeslot and talkgroup come from public standards
and common practice. They are not facts of one radio. The mapping from those terms to a pack's fields is a radio fact,
and it stays in the pack. Today no kit schema uses such domain terms. Whether a kit schema may name them is a new
question for the owner (section 8, point A).

The kit schemas are frozen (ADR 0041). A new schema or a new optional property is an additive change with a minor
bump, and the owner approves each one in the frozen record.

## Decision drivers

- Every fact is defined once, as data (ADR 0005, ADR 0018). The kit holds no per-pack mapping code.
- The pack document stays the source of truth. An export and an import over the original file keep every value that
  the profile does not carry (SPEC R5).
- Every conversion says what it changed (ADR 0018). A route through the profile must not drop a value without a note.
- Two products that never share a build can exchange channel lists.
- Nothing about a profile reaches a radio except through the existing write path, with its backup, gate, plan token
  and read-back (SPEC R10, `docs/SAFETY.md`).
- A secret value never enters a profile, and a secret value of the base is never lost (SPEC R20).
- The profile grows only for mechanisms that capability rows ask for (SPEC R19, ADR 0042).
- Every change is additive under the freeze, and existing dictionaries keep their meaning.

## Considered options

1. **Keep pairwise conversion only.** No new schema. The three costs of the context stay, and the product boundary
   stays closed.
2. **A neutral profile as a kit schema, and a profile map in each pack as data.** The kit defines a profile document of
   channels and the lists around them. A pack declares, in a new optional dictionary, which of its tables and fields
   carry which profile values. The kit exports and imports through the map, and `convert` can use the profile as a hub.
3. **A neutral model as a Rust trait that each pack implements.** Every pack writes its own mapping code. Rejected for
   the reason that ADR 0018 rejected conversion in pack code: the facts would live in code, and there would be no
   common note model.
4. **Roles as a property on each field of `fields.json`.** Smaller, but a field role cannot say which table is the
   channel list, cannot carry an enum map or a unit factor, and cannot make a value depend on a mode field. The map
   would spread over the whole dictionary.
5. **An existing interchange format of another programming tool as the profile.** Rejected: the SPEC non-goals keep
   CHIRP and qdmr as design references only, and each such format carries the model of its own tool.

## Decision

Option 2 (**recommended**). The owner settled the points of section 8 on 2026-12-18 and decides on option 2 when
accepting this ADR.

### 1. The profile document

A new kit schema `profile.schema.json` (1.0.0) describes the profile document. It is a JSON value with YAML
conversion, like every document of the kit. It holds:

- `profile_version`: the schema version of the document, and the marker that makes it a profile document
- `source`: the pack, format and model that the document came from
- `channels`, `contacts`, `rx_groups`, `zones` and `scan_lists`: lists of entries

Every entry has an `id`, an integer that is unique within its list. A reference in the profile names that `id`, never
a pack slot or position. An entry may also carry `origin`: the table and the place (position, slot or id, ADR 0016) of
the pack entry that it was exported from. An import uses `origin` to update that entry in place (section 3).

A **channel** has a common core and one block per mode:

| Part | Values |
|---|---|
| core | `name` (text), `rx_hz` and `tx_hz` (integers, Hz), `tx_inhibit` (boolean), `bandwidth_hz` (integer), `power` (section 8, point C), `mode` (the primary mode) |
| `analog` | `rx_tone` and `tx_tone`, each `{type, value, polarity}`: type `none`, `ctcss` (value in 0.1 Hz) or `dcs` (value as octal digits, polarity `n` or `i`) |
| `dmr` | `color_code` (0 to 15), `timeslot` (1 or 2), `tx_contact` (a contact id), `rx_group` (an RX group id) |
| `c4fm` | `dg_id_tx` and `dg_id_rx` (0 to 99) |

`mode` takes `fm`, `am`, `usb`, `lsb`, `cw`, `dmr` or `c4fm`. A channel that can use more than one mode carries the
block of each mode it can use (section 8, point D). A value that the source cannot give is absent, never null.

A **contact** has `name`, `mode`, `kind` (`group`, `private` or `all`) and `number`. An **RX group** has `name` and
`members` (contact ids). A **zone** and a **scan list** have `name` and `channels` (channel ids).

The profile carries values only. It has no secret, no key, no unknown bytes and no pack-only field.

**Detection.** The profile API takes a profile document explicitly, so file detection does not need to recognise one.
Today `sniff_document` takes any JSON object as a radio document. It must refuse an object with a `profile_version` key
and say that the input is a profile, so that `check`, `export` or `import` of a profile file fails with a clear
message. The UI session does the same.

### 2. The profile map of a pack

A new optional pack dictionary `profile_map.json`, with the kit schema `profile_map.schema.json` (1.0.0), lives in the
pack next to `conversion.json`. It has one entry per format. For that format it declares the following:

- **Lists.** For each profile list, the table that holds it (a `tables` key, ADR 0016), with an optional filter of
  entries in the condition form of ADR 0046.
- **Values.** For each profile value, the pack field that holds it, with the mapping forms of a conversion rule
  (ADR 0018): an enum map, a number factor and a text replacement character.
- **Several values from one field.** One map entry may name several profile paths. Its enum map then gives one value
  per path for each pack enum name. This covers a pack field that holds the mode and the bandwidth together, or a tone
  type and value in one coded field.
- **Offset form.** `tx_hz` may come from an offset field and a direction field. The import computes the offset and the
  direction from `tx_hz − rx_hz`.
- **Conditions.** An optional `when` condition on a field of the same record (the condition form of ADR 0046). On
  export, a value applies only where its condition holds. On import, a `when` with `eq` also sets that field. A `when`
  with `ne`, `in` or `not_in` is only a filter: on import its value is set only if another map entry made the condition
  true. Otherwise the value is left out with a `field-missing` note.
- **References.** For each profile reference, the `references` entry of the pack that links the two tables.

One map serves both directions. The loader refuses a map:

- whose enum map is not one-to-one, unless the entry gives a separate map for the import direction
- that maps a field marked `secret`, a `derived` field, a field with `count`, or a field whose kind is not `decoded`
- that names a table, field, reference or profile path that does not exist
- that maps one profile value twice with `when` conditions on different fields, or with conditions on one field that
  can both be true

`Kit::validate` checks every map of every pack, as it checks conversion rules.

### 3. Export and import

**Export.** `Kit::export_profile(file or document)` takes the plain export of the file and walks each mapped table. The
order is the logical order of F39 where the pack declares one, otherwise the order of the table in the document. It
gives each entry an `id` in that order and an `origin`, and it turns each pack reference into the `id` of the target.
It returns the profile document and the notes:

- `enum-unmapped` for a pack value that the map cannot express, which is left out
- `field-missing` for every leaf of a mapped table that no map entry carries, as `convert` does today

**Import.** `Kit::import_profile(pack, format, profile, base)` builds a file over a base. The base is a template file or
the defaults of a model, as for `convert` (ADR 0018). The import reconciles each mapped table with the profile. It does
not rebuild the table:

1. It takes the mapped tables in reference order: a table that others refer to comes first.
2. For each profile entry whose `origin` names a live entry of the base, it sets the mapped fields of that entry in
   place. Pack-only fields and secret values of the entry stay as they are.
3. For each other profile entry, it adds an entry with the `channels_add` operation of the table edits. That operation
   fills the fields that the profile does not carry from the record defaults. A field with no default and no value ends
   the import with that operation's request error.
4. It sets the references through the declared `references`, so that renumbering and the derived values follow
   ADR 0016.
5. It deletes the base entries that no profile entry names, in reverse reference order: a table that refers to others
   loses its entries first. With the option `keep_unlisted`, the import skips this step (section 8, point E).

The table edits keep all their rules. A sorted table keeps its sort, so the profile order applies only to unsorted
tables. An add beyond the capacity of a table (F50) is left out with an `entry-dropped` note. A refusal of a table edit
(`min_live`, a `refuse` reference, an `eligible` condition, a secret key) ends the import with a request error that
names the table and the rule. No bytes are returned then.

Tables and fields without a map entry keep the base values, except where a reference rule of ADR 0016 (`clear`, `gap`,
`fallback`, `drop`) changes them because of a delete. The result lists each such change in the form of the delete
preview of F42.

The import also uses the other notes of ADR 0018: `out-of-range`, `enum-unmapped`, `text-charset`, `text-truncated`,
`field-missing` (for example a mode block that the target lacks) and `defaulted`. A profile that fails its schema is a
request error.

**Hub conversion.** When the target pack has no conversion rule for the source, and both the source and the target
format have a profile map, `convert` exports a profile from the source and imports it into the target. The result
carries `via: "profile"`. A direct rule always wins, so a pack can still convert better than the hub. The hub never
applies to `convert_by_key` or to the conversion of a model compatibility rule (P45), so a write keeps running exactly
the named rule (`docs/SAFETY.md` invariant 6). The hub replaces one sentence of ADR 0018 ("refused when no rule
matches"). So ADR 0018 is superseded in part by this ADR.

**Across products.** Product A exports a profile document to a file. Product B imports that file. No product needs the
other product's packs.

### 4. Safety

- The profile API builds files and documents only. Nothing in `rigpack-proto` or `rigpack-io` names it. A tool test
  enforces this, as for the conversion API (ADR 0018), and `docs/SAFETY.md` states it.
- A radio write of an imported file goes through the unchanged write path: dry run, plan token, full backup read,
  identity and size checks, gate, image write policy and read-back.
- A secret field cannot be mapped. An update in place keeps its value. A secret value never appears in a profile, a
  note or an error.

### 5. Shells

The shells get the two functions in every shell, as the binding API requires (ADR 0031):

- CLI: `profile export FILE [-o OUT] [--format json|yaml]` and `profile import PROFILE --pack P --to FORMAT
  (--template FILE | --model M [--param KEY=VALUE]...) [--option NAME=VALUE]... [--keep-unlisted] -o OUT`, with
  `--json`
- MCP: `profile_export` and `profile_import` in the files group and in the read-only tier, with the tier text of a tool
  that writes a new output file (`force` to overwrite), like `file_export` and `file_import`. `profile_import` takes
  `keep_unlisted`.
- Python and wasm/JS: `export_profile` and `import_profile` (`exportProfile`, `importProfile`), with `keep_unlisted`
  (`keepUnlisted`)

### 6. Scope and growth

The first schema version has the core and the analog, DMR and C4FM blocks (section 8, point B). Each of the three
blocks still needs its capability row from a delivery run (ADR 0042), a toy pack that maps it, and a toy test
(SPEC R19). Other mode blocks, for example D-STAR, NXDN, P25, dPMR or TETRA, enter the schema in the same way. Each
such block is an additive minor bump of `profile.schema.json`.

The new capability rows get a milestone after 1.0, because SPEC R19 requires every row to be covered at 1.0.

### 7. Schema and registry changes

All schema changes are additive and need the owner's approval line in the frozen record (ADR 0041). ADR 0047 and
ADR 0048 also bump some of these schemas. This ADR names no target version for an existing schema. Each work package
takes the next minor at the time it merges.

- New schemas: `profile.schema.json` and `profile_map.schema.json` (1.0.0), and a conformance case schema for profile
  export and import.
- `pack.schema.json`: an optional flag per item of `formats` that says the format has a profile map.
- `convert.schema.json`: the optional `via` of a hub conversion.
- `binding_api.schema.json`, `cli_results.schema.json` and `mcp_results.schema.json`: the two functions and the shapes
  of their results (the profile or the built file, the notes and the changes of section 3).
- Pinned files: `versions.json`, the frozen record, the pinned `spec_version` lookup results under `conformance/`, and
  the counts in the spec check tests.
- Registries: `DICTIONARY_SCHEMAS` in `rigpack-spec`, the dictionary files of the lookup, and the binding dictionary
  `spec/dictionary/binding_api.json`.

### 8. Points the owner settled

The owner settled these points on 2026-12-18. The ADR itself stays `proposed` until the owner accepts it.

- **A. Domain terms in a kit schema.** This is the first kit schema that names terms of radio standards (CTCSS, DCS,
  DMR). A kit schema may use terms of public standards, but no vendor's product term. Every mapping stays in the
  packs. The one exception is the DG-ID of point B.
- **B. First scope.** The core and the analog (with `am`, `usb`, `lsb` and `cw`), DMR and C4FM blocks. The C4FM block
  uses the field names `dg_id_tx` and `dg_id_rx`, by the owner's explicit exception to point A, because the term is
  the one in common use. Other modes wait for their capability rows.
- **C. Power.** An ordered level name (`low`, `mid` or `high`) with an optional `power_w`. Many radios store levels
  and not watts. The rejected option was watts only, with a per-pack table from levels to watts.
- **D. Channels with more than one mode.** `mode` names the primary mode, and the channel carries every block it can
  use. This needs no new value per mode pair. The rejected option was a separate `mixed` mode value.
- **E. Unlisted entries on import.** By default, step 5 of the import deletes the base entries that the profile does
  not name. The option `keep_unlisted` (CLI `--keep-unlisted`) skips step 5.

### 9. Work packages

| WP | Scope | Depends on |
|---|---|---|
| WP1 | The two schemas, the `pack.schema.json` flag, the registries, the loader and `Kit::validate` checks of a profile map, the pinned files and the frozen record approval lines | The owner's acceptance of this ADR |
| WP2 | `export_profile` and `import_profile` in `rigpack-codec`, the `sniff_document` refusal, unit tests per mapping form, note and refusal, the tool test that keeps the API out of `rigpack-proto` and `rigpack-io`, and the `docs/SAFETY.md` statement | WP1 |
| WP3 | Profile maps for both synthetic packs, with new made-up tables and fields where the packs lack them (toyclone has one slot table and no contacts or zones), regenerated fixtures and `MANIFEST.json`, and the conformance cases | WP1, WP2 |
| WP4 | Hub conversion in `convert`, with tests that a direct rule wins and that `convert_by_key` and P45 never use the hub | WP2, WP3 |
| WP5 | Shells: CLI, MCP, Python and wasm/JS, with both test tiers | WP2, WP3, and WP4 for the hub |
| WP6 | Docs: the capability rows (through a delivery run), the SPEC requirement (owner), `docs/PACKS.md`, `docs/ARCHITECTURE.md`, and the index status of ADR 0018 | WP1 to WP5 |

## Consequences

- Good: N formats need N maps instead of up to N × (N − 1) rules, and existing direct rules keep working.
- Good: two products can exchange channel lists through a profile file without sharing a build.
- Good: an MCP client, the UI or a script can read and write channels in neutral terms. A product can add a neutral
  channel editor or a CSV export later, on top of the profile.
- Good: an import over the original file changes only what the profile changed, because entries with an `origin` are
  updated in place.
- Bad: the profile is a common subset. A value outside it moves between two radios only through a direct rule.
- Bad: a new entry, and every entry of an import over another pack or over model defaults, gets its pack-only values
  from the record defaults.
- Bad: an import can fail on a table edit rule (`min_live`, a `refuse` reference, `eligible`) that the user must fix
  in the profile or in the base first.
- Bad: two new schemas, minor bumps of five existing ones, each with an owner approval, and a new dictionary for every
  pack that wants the profile.
- Follow-ups: the work packages, and a later decision on profile-level edit tools
  (`doc_channels_*` in profile terms) once export and import are in use.
