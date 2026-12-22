# 0050. Notes from every import, and a canonical form that the round trip accepts

**Status:** accepted (owner, 2026-12-21)
**Date:** 2026-12-21

## Context

ADR 0018 gives a conversion and a build from defaults a list of notes. A plain import gave none. A format can write
another value than the document holds: toyclone writes the load length of a container from the size of the embedded
image, whatever the document says. The check of the file reports the wrong length, but an import of a document did
not. The owner accepted that rewrite as the second exception of the lossless rule (PACKS.md section 13).

A file can also have two spellings of one value that parse reads as equal, for example a text that ends in spaces or in
zero bytes. A build writes one of them. The round-trip rule of the check then reports a finding for a file that is not
damaged.

## Decision drivers

- The kit does the comparison. A pack names data and does not run its own compare.
- A rewrite is never silent: it is a finding or a note.
- Nothing that exists changes: every fixture, expected note list and finding keeps its content.
- No secret value in a note or a finding (SPEC R20).

## Considered options

1. A pack check rule that accepts its own differences. The comparison is then pack code, and the report holds no note.
2. A format that returns notes with its bytes, and ranges that it names as canonical. The kit compares.
3. Tolerate every difference of an `unknown` range. This hides gaps in the spec.

## Decision

Option 2.

- **Note code `rewritten`.** The format wrote another value than the document holds. It is an addition to the codes of
  ADR 0018, in the list of all codes. For a secret field, `from` and `to` are null and the text holds no value. A
  conversion rule cannot name it in `refuse`: the conversion schema keeps its list of codes.
- **Notes of an import.** `Format::import_with_notes` returns the bytes and the notes of the format. The default calls
  `import_with_seeds` and returns none. `Kit::import_with_notes` calls it with the kit's seed source; `Kit::import`
  keeps its signature and drops the notes. Template merge, build from defaults and conversion add the notes of the
  format after their own and hand no seed source to the format, as before. The CLI, MCP, Python and JS `import` and
  `build` return them in the `notes` key that they have already. Build from defaults puts its own value into its
  template; a `rewritten` note counts only for a path that the caller's document holds.
- **Canonical form.** `Format::canonical_ranges` names, for a parsed file, byte ranges that the format writes in a
  canonical form, each with a text. The default names none. The kit compares the rebuilt bytes with the file. When the
  lengths are equal and every differing byte lies inside a named range, there is no round-trip finding, and the report
  has the text of each range with a difference as a note. Any other difference gives the round-trip finding of today,
  at the first differing byte, and no canonical note. An empty range, or one that does not lie wholly inside the file,
  has no effect.
- A range covers only bytes whose spellings parse reads as equal. toyclone shows it with the padding of the note text
  of its linked file, which may be spaces or zero bytes; a build writes spaces. The check case
  `conformance/toyclone/check/linked_note_padding_zero.tcl` has no finding and one note.

## Consequences

- The exception of the load length is visible in an import as a note, as it is in the check as a finding. This is the
  third exception of the lossless rule, with the canonical form: a difference that is a note, never silent.
- A pack that names a range must keep parse reading both spellings as one value. A range over bytes that carry
  different values would hide a real difference; review of the pack is the guard.
- No schema, dictionary, gate or driver changes.
