# 0018. Conversion with notes and build from defaults or a template

**Status:** accepted (owner, 2026-11-24)
**Date:** 2026-11-24

## Context

A product needs two things that the codec lacked (capabilities F18 and F19). It has to turn the document of one file
into a file of another format, of one radio or of two, and tell the user what did not fit. And it has to make a file
without a template: from the defaults of the spec, or by merging a document into an existing file. Both work on
documents and bytes only. Neither touches a radio.

## Decision drivers

- A conversion that cannot be exact must still give a file, and say what it changed. Only a pack's own rule may turn a
  change into a refusal.
- A key that the document holds is never replaced by a default or by a template byte (SPEC R5, lossless).
- Every fact is defined once, in the spec (R3, R7). The code holds no table of defaults or of conversions.
- A write to a radio must never use a built default (R10): it sends the changed blocks of a full backup.

## Considered options

1. **A note model, a template made from the spec and merged, conversion rules as data in a new pack dictionary.**
2. **Conversion rules in `fields.json`.** One file less, but `fields.json` is the dictionary of every format and would
   carry the rules of every source. The rule of a conversion belongs to the target pack and names its source.
3. **Conversion in pack code.** Every pack would write its own mapping and its own notes. Rejected: no common note
   model, and the facts would live in code.
4. **Build from defaults without a template** (write the defaults straight into a zero buffer). Rejected: the
   constants of the format and the structure bytes would need a second code path next to the merge.

## Decision

**Notes.** A note is `{code, path, from, to, text}`. `path` is a document path or a field key. `from` and `to` are
JSON values or null. The codes are `out-of-range`, `enum-unmapped`, `text-charset`, `text-truncated`,
`field-missing`, `entry-dropped` and `defaulted`. A summary lists every distinct text once, sorted; a text that occurs
N > 1 times ends with ` (N entries)`. For a secret field (R20) `from` and `to` are null and no text holds the value.
Notes never block a build.

**Merge into a template.** `Kit::merge_into_template(template, doc)`. The base is the lossless export of the template,
the secrets of the template are put back, the values of the document are laid over it and the format's own `import`
writes the bytes, so the structure bytes and the checksums are recomputed by the format. The document wins: a key it
holds is never replaced. Objects merge by key, lists of objects entry by entry, other lists and values are replaced.
An entry of `unknown_hex` in the document replaces every template entry whose bytes it overlaps; an absent
`unknown_hex` keeps the template's. A document that differs from the template in model, image size or layout variant
is refused with an error that names both values.

**Build from defaults.** `Kit::build_from_defaults(pack, format, model, params, doc)`, only for a format with
`build_from_defaults: true`. A template is made from the spec in three steps: (1) the `fill` byte of every region (a
`zero` region stays 0x00); (2) the constants of the format's own detect rules (`bytes_at` and the model code at its
`model_code` offset), also for an embedded format; (3) the `default` of every field, or the caller parameter named by
its `default_param`, encoded through the walker at every record instance. Then the document is merged into that
template exactly as into a real template. Each defaulted field and each filled range is a `defaulted` note. The
build is refused, with an error that names the cause and no bytes, when: the format does not declare it; a model has
no layout; a `default_param` was not given; a field has no default and the document does not supply it; an unused or
unknown region has no `fill` and nothing supplies its bytes.

**Merge precedence** (highest first): the document, the template's bytes (a real template) or the defaults (a built
one), the fill bytes.

**Conversion rules are data.** A new optional pack dictionary `conversion.json` (kit schema
`conversion.schema.json` 0.1.0) lives in the target pack. A rule names its source (pack id and format key) and its
target format, maps source document paths to target field keys (with an optional enum name map, a replacement
character for text and a factor for numbers), may filter entries of a source list, lists the source paths it leaves
out on purpose, and may `refuse` a note code, optionally at one path. The loader checks the target format and the
target fields; `Kit::validate` checks the source format and the source paths when the source pack is in the kit.
`Kit::convert(source, target_pack, target_format, base)` maps the plain export of the source through the rule and
builds the document over a base: the defaults of a model, or a template. A conversion is refused when no rule
matches, when the source pack is not in the kit, or when the rule refuses a note.

**Mapping notes.** A number outside the target range is set to the nearest allowed value (`out-of-range`). An enum
name the target lacks takes the default or the template's value (`enum-unmapped`). A character the target cannot hold
becomes the rule's replacement or is removed (`text-charset`); text longer than the target is cut
(`text-truncated`). A source field that no mapping carries is `field-missing`, with `to` null. An entry removed by a
filter or beyond the target table is `entry-dropped`.

**Writes never use defaults.** Nothing in `rigpack-proto` or `rigpack-io` names this API. A tool test enforces it, and
`docs/SAFETY.md` states it.

## Consequences

- `fields.schema.json` is bumped additively from 0.1.3 to 0.1.4 (`default`, `default_param`, `fill`,
  `build_from_defaults`). A dictionary that declares 0.1.3 and uses none of them still loads.
- A new kit schema and dictionary: `conversion.schema.json` 0.1.0, `conversion.json`. The spec loader keeps the
  `fill` of a region beside the regions (`Spec::region_fill`), so a pack that builds its own `Region` values is
  unaffected.
- The model of a document is found by the key `model_code` of one of its sections; a pack whose documents name the
  model differently gets no model check in a merge (the layout and the image size are still checked).
- A pack gets conversion by adding data. A pack that cannot build from defaults leaves the flag off and is refused by
  name.
- The note text is part of the conformance fixtures; changing a text changes the expected notes.
