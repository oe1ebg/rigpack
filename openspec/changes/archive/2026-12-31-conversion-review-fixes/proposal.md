## Why

The review of PR 525 (issue 516, conversion list rules) found wrong values and silent losses in the conversion: a
constant is written into the place of an entry that a filter dropped, a mapped list over a template takes the default of
a field with the same document key in another counted list, a fixed entry beyond the capacity of a list is dropped
without a note, the loader accepts inconsistent fixed entries, calculated values and number map ranges, and a target
list with a dotted path is written at the top level of the document.

## What changes

- A constant fills only converted entries (R5.12).
- A mapped list over a template takes the default from the record of the target list itself (R5.10).
- A fixed entry beyond the capacity gives one entry-dropped note (R5.12).
- The loader refuses fixed entries with a value the field cannot hold (the unset_value is accepted; a field of a pack
  type is left to the pack) or a number that another fixed entry has. The kit hands a key without a spec field to the
  pack's import; the pack may check it, and a key that the pack does not know has no effect and gives no message.
  The loader also refuses calculated values with sources in different lists or a list source and a target outside a list; and
  number map ranges that overflow 64-bit integers (R5.18, text unchanged).
- A target list with a dotted path is filled at its own place in the document.
- Tests in the CLI, the MCP convert tool, Python and JS check the exact error kind and the options of the source pack.

## Impact

- Capability `lossless-documents`: R5.10 and R5.12 modified. R5.18 already covers the new loader refusals.
- No change to the conversion schema, and no radio facts. Rules of schema 1.0.0 convert as before.
