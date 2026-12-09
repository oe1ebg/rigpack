# 0039. Read-back record scope, verification read and verify-pass marker

**Status:** accepted (owner, 2026-12-09)
**Date:** 2026-12-09

## Context

ADR 0032 approved the read-back refinements of a pack (capability P32): per-bit masks and commit-rewritten ranges at
fixed image offsets, a secret view and a drift check. The pre-1.0 schema review (gaps b1, b2 and b6) found three shapes
that a fixed offset cannot state:

- a radio that rewrites the same bits in every instance of a record (a channel record, say) needs one entry per
  instance today, which a pack can only write by repeating the entry for each offset;
- a radio whose normal read returns bytes that it cannot be held to (it rewrites or hides them) may offer a second,
  read-only way to read the same bytes, and the compare should use it;
- only some record instances need that second read, and which ones depends on a value in the record itself.

The compare after every write is a safety invariant (SPEC G3): it is mandatory and never skipped. This ADR adds
declarations; it does not touch that rule.

## Decision drivers

- The compare may only stay as strict or become stricter. No new declaration may hide a byte from it.
- The declarations are compile-time pack data. No file, environment variable, option, binding or client adds, widens or
  switches off one (ADR 0032, SPEC G3).
- A frame still reaches a transport only as a value the gate created; the verification read sends read-path frames only.
- A pack that declares none of it behaves exactly as before.
- The loader checks the declarations against the layout, once, in Rust.

## Considered options

1. Extend ADR 0032 with three optional, additive properties of the `readback` object (protocol schema 0.3.29).
2. Let a pack list one entry per instance.
3. Add a run-time option that asks for the second read.

## Decision

Option 1. Option 2 keeps the offsets fixed and does not scale with the layout. Option 3 would let a caller choose how
strict the compare is, which G3 forbids.

**(a) Record-class scope.** A mask or a rewritten range may name a record class: the key of a record in the pack's
fields dictionary. Its offset counts from the start of the record, and it applies in every instance of that record in the
image and nowhere else. An unscoped entry keeps its fixed-offset meaning. The loader refuses a class that is not a
record of the pack or has no instance in the image layout of the model, an entry that does not fit inside the record,
and scoped entries that overlap within one instance.

**(b) Verification read.** A model may declare one verification read: a read-path step of `read_allowlist` entries
(never a `write_set` entry) behind a read-only opt-in, plus the image ranges it replaces. After the normal read-back the
driver runs it; its bytes replace the declared ranges of the read-back before the compare, and inside the replaced
ranges the bytes are compared exactly against the approved image: no mask, rewritten-range or volatile tolerance applies.
A failed, short or interrupted verification read ends the write as a failed read-back, never as a success.

**(c) Verify-pass marker.** A marker selects the pass of each instance of a record class: `normal` or `verification`.
It is a declared field value per instance (an unmasked unsigned integer field of the record, read in the approved image)
or a declared list of record classes. An unmarked record takes the normal pass. A record of the verification pass has its
normal-read bytes replaced by the verification bytes, so each byte is compared exactly once, with no tolerance. No marker
value removes a record from the compare. The loader refuses a marker with an unknown pass, class or field, a verification
pass on a model without a verification read, and a pack where a record that can be marked for the verification pass may
lie outside the replace ranges.

**(d) Report.** The write report keeps its schema and its tolerance entries. A scoped entry is one entry with its offset
relative to the record and one count for all instances. Report fields for the verification read are later work.

## Consequences

- Protocol schema 0.3.28 becomes 0.3.29, additive. A dictionary below 0.3.29 that uses the properties is refused.
- The driver runs one more read-path session for a model with a verification read, after the read-back.
- toyclone gets a made-up model (`TC1D`) that uses all three; toypacket is unchanged.
- The post-write compare is never skipped and never looser than it was: a pack can only make bytes exact that were
  tolerated before.
- Extends ADR 0032; the owner accepts this ADR at the review.
