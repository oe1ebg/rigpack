# Kit::apply over a base image (issue 477)

This change adds R5.10 and R5.11 to lossless-documents and R21.7 and R21.8 to table-edits, and modifies R5.3. It follows [ADR 0053](../../../../docs/adr/0053-configuration-over-a-base-image.md) (accepted).

## Why

A user wants to apply a configuration document over a base image of the target unit. A plain import of a short slot table builds a wrong file, and a merge over a template matches list entries by position. The kit needs one function that changes a base only through the edit core, and a plain export that is a configuration.

## What changes

- `Kit::apply(base, config, options)` returns the built bytes with notes, or a refusal with no bytes (R5.10).
- The edit core checks a batch of edits against its result and has one set edit (R21.7, R21.8). The set edit is in no binding dictionary and in no shell.
- `Kit::export` in plain mode writes the configuration form: no tail keys, no `source.file`, a slot table lists only its live entries with `index` and has no liveness list (R5.3). `Parsed::export` stays the full plain form.
- A plain import of a short slot table is refused with a message that names apply (R5.11). Over a template, only a table whose entries carry `index` is refused; a table with no `index` keeps the positional merge (owner decision of 2026-12-27).
- The Tests lines of R11.2, R11.3, R20.1, R20.6 and R20.7 name the apply tests and the new fixtures. Their text does not change.

## Out of scope

The device-owned keyword (issue 479), header user values, the shell entries for apply (issue 469), and the set edit in the binding dictionary.

## Impact

Lossless exports, the full plain form, and every plain import that lists every slot give the same bytes as before. Stored plain exports of the fixtures are regenerated.
