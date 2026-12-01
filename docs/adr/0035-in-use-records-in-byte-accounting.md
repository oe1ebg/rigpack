# 0035. In-use records in byte accounting

**Status:** proposed
**Date:** 2026-12-01

## Context

Byte accounting (SPEC R6) runs the field-based undecoded ranges and the enum and range checks on every record of a
counted region. A pack whose files keep leftover bytes in free slots (a deleted record is not cleared) gets findings
that it cannot avoid: the bytes in a free slot are not data. Issue 219 asks for a way to say which records are in use.

The spec already knows liveness in two places. A slot-identity table names the document path of a liveness bitmap
(`live`), and `links.ring.in_use` names an integer field that is non-zero in a live record. Neither is usable by
accounting as it is: the live path is a document path that does not map to bytes, and neither is meant for checks.

Packs depend on a schema property and on the check semantics once they use them, so the choice is hard to reverse.

## Decision drivers

- Accounting works on bytes and has no decoded document.
- Liveness must not be described twice in two different ways in one spec.
- A pack that declares nothing keeps today's findings.
- The loader, not the check, catches a wrong declaration.

## Considered options

1. **A region property `in_use`** naming a bitmap field or a non-zero integer field of the region's own record.
2. A `live_field` on slot-identity tables only. Narrower: no in-record flags and no region without a table.
3. Infer liveness from the table's live path or the ring's `in_use`. The live path cannot be mapped to bytes, and
   inferring would change the findings of packs that declared nothing.
4. For unused records, report the findings as warnings instead of skipping them. The kit has no level below a
   warning, so the noise stays.

## Decision

Option 1, with skipping for unused records (fields schema 0.1.15).

- A region with a `record` and a `count` may declare `in_use`, an object with evidence marks that holds exactly one
  of `bitmap` and `field`. Logical record n is in use when bit n of the bitmap field is set (in the bit order of that
  field), or when the field of record n is non-zero. The logical index includes a `record_order` reversal.
- The loader refuses a wrong declaration with an error that names the region. A `bitmap` must be a bitmap field whose
  record a region without a count (or with count 1) holds in every layout of the declaring region, with at least as
  many bits as the count. A `field` must be an integer or bits field of the region's own record. When a slot-identity
  table covers the record, the bitmap's `doc_key` must be the last segment of the table's live path. When the region
  declares `links.ring.in_use`, a `field` must name that field. Liveness is therefore described once.
- Accounting leaves the field-based undecoded ranges (zero and unknown) and the `field_enum` and `field_range`
  checks of an unused record out, sub-records included. Region-level zero spans, offset-based undecoded ranges, size,
  tiling, `known_version` and pack rules do not change.
- The bitmap is read in the region that holds it, at the base of the mount. When it cannot be read (the region is
  not among the regions checked, or its bytes are missing), and when a field does not lie inside the record, every
  record counts as in use: today's behaviour.
- Without a declaration nothing changes.

## Consequences

- A pack that declares `in_use` no longer sees findings from leftover bytes in free slots. A finding in a record that
  is wrongly marked free is hidden: the declaration is the pack's claim and is `E` or `C` marked like any other.
- toyclone declares it on its channel regions and has a check case that proves the result.
- Reporting unused records as warnings stays possible later as a further option, with another schema change.
- Another open change may take the number 0035: renumber at merge.
