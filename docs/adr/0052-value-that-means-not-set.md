# 0052. A value outside the range that means "not set"

**Status:** accepted (owner, 2026-12-22)
**Date:** 2026-12-22

## Context

A radio can store a fixed value, often 0, in a number field that was never set, although the allowed range starts above
it. The kit reports the value as an error, refuses it in an edit and replaces it in a conversion.

## Decision drivers

- A real value outside the range must stay an error.
- Documents and bytes must not change.
- A pack that declares nothing keeps today's results.

## Considered options

1. A field property `unset_value`: one exact document value.
2. A kit rule for every field, or for a type: 0 below a minimum above 0 is accepted.
3. Existing means: `zero_value`, `range.min` 0, the severity of `field_range`, `in_use`.

## Decision

Option 1, in fields schema 1.4.0. The value is a document value, like `range` and `default`. It lies outside the range.
The check, the edit functions, defaults, dependency rules and the generated document schema accept exactly this value.
The document keeps the number. A conversion carries "not set" to the target's `unset_value`; a target without one keeps
its default or the template's value, with a note. Option 2 hides real errors. Option 3 changes documents, accepts more
values than the one meant, or applies to a whole pack or record.

## Consequences

- A wrong declaration hides an error: the evidence of the field must cover the value.
- Only one value per field. A second one needs another additive change.
- The results of the edit functions do not show the value yet. A UI that lets a person set it needs that.
