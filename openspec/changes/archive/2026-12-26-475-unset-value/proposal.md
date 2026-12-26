# One value outside the range that means "not set" (issue 475)

This change adds R6.5 to the capability check-framework. It follows [ADR 0052](../../../../docs/adr/0052-value-that-means-not-set.md) (accepted).

## Why

A radio can store a fixed value, often 0, in a number field that was never set, although the range of the field starts above it. The check reports that value as an error, the edit functions refuse it and a conversion replaces it. A pack needs one declared value that the kit accepts and carries.

## What changes

- The fields schema 1.4.0 property `unset_value` is read by the loader. A wrong declaration is refused.
- The check, the edit functions, the defaults, the dependency rules and the generated document schema accept exactly this value, through one shared test of the range.
- A conversion carries "not set" to the `unset_value` of the target field. A target field without one keeps its default or the value of the template, and gets one out-of-range note.
- R6.5 is ADDED to check-framework.
- The synthetic pack toyclone declares fields with `unset_value` and gets a conversion rule and conformance cases for them.

## Out of scope

Showing the value in the results of the edit functions or in the UI, a second value per field, the conversion of counted fields, and applying a configuration over a base image (issues 468 and 469). Decode, encode and the document do not change.

## Impact

Packs that do not declare `unset_value` give the same findings, notes, documents and built files as before.
