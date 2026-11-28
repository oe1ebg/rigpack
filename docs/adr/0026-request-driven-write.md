# 0026. Request-driven write

**Status:** accepted (owner, 2026-11-28)
**Date:** 2026-11-25

## Context

In the write machines rigpack has today, the host drives the write: the pack's machine decides which block to send next
and builds each write frame from the `ApprovedImage`. Capability row P26 (`docs/CAPABILITIES.md`) names a different
shape, the request-driven write. There the radio asks for an address and a count, and the host answers with that slice
of the approved image, in the radio's order and in the radio's size. The host does not choose the order or the slice
size. The radio may ask for the same slice twice, skip a slice or ask in an order that no static plan predicts.

The current model does not cover this shape for two reasons:

- A write machine that emits a fixed list of write frames cannot follow requests that arrive at run time. The frame
  list is not known before the session starts.
- The gate of invariant 1 admits a write-path frame by its pack-declared matcher (command, length, fields). A matcher
  sees the shape of a data frame, not whether its payload equals the approved image at the address the radio asked for.
  A matcher alone would therefore admit any bytes in a well-formed data frame.

The new shape must keep every invariant of `docs/SAFETY.md`, above all: a frame reaches a transport only as a
`GatedFrame`; the `ApprovedImage` is the only source of write data; the backup comes before the write; the driver reads
the image back and compares; every session runs on the one loop `rigpack_io::run_session`; nothing at run time widens a
gate (invariant 8).

## Decision drivers

- Every data frame on the write path must carry exactly the approved image's bytes at the address it names.
- No second session loop; no transport access beside `GatedFrame`.
- Nothing at run time widens a gate. A run-time input may only narrow.
- The gate and the write policy keep their coverage floors and the differential twin (invariant 10).
- The smallest change to the gate semantics, because a change of the gate semantics needs the owner's approval.
- The shape is radio-neutral and must be shown with the synthetic `toypacket` pack.

## Considered options

1. **A gate matcher that checks each write-path data frame against the `ApprovedImage` by address.** The pack declares
   a new match kind in its compile-time gate rules: "the payload equals the approved image at the address field". The
   `ApprovedImage` enters the gate session as a run-time input that only narrows (a frame is refused if its bytes
   differ).
   - Pro: the check sits in the one place that already decides admission, so no frame can bypass it.
   - Pro: the Python twin can check the same rule from the dictionary and an image.
   - Con: it changes the gate semantics (a new match kind and a gate that holds an image). That needs the owner's
     approval, and the gate and the twin have to keep their coverage floors.
   - Con: the gate then depends on image data, which today it does not.
2. **A pack write machine that serves the requested slices, with the driver checking each data frame against the
   approved image before it is gated.** The pack's machine reads the radio's request, takes the slice from the
   `ApprovedImage` through a kit helper and emits the data frame. The driver compares each data frame's payload with
   the approved image at its address before the frame goes to the gate. The gate keeps its present matcher kinds.
   - Pro: the gate semantics do not change; the gate still sees only the frame shape.
   - Pro: the check is one function in the driver, shared by every pack.
   - Con: the equality check is a driver rule, so the driver (a safety path) changes and gets a new error code.
   - Con: the safety argument rests on the order: driver check, then gate. A frame that skips the driver check is
     still shaped like a valid frame for the gate. The type system must make the checked frame the only input of the
     gate for data frames.
3. **Let the pack machine serve slices with no equality check.** Rejected: nothing would enforce that the bytes come
   from the `ApprovedImage`, which breaks the rule that the approved image is the only source of write data.

## Decision

Option 2: a pack write machine serves the requested slices from the `ApprovedImage`, and the driver checks each data
frame against the approved image before the frame is gated.

Reasons against the drivers: the gate semantics and its twin stay as they are, so the owner approves one narrow
driver rule instead of a gate redesign. The check is written once and used by every pack. The gate stays a function of
the pack dictionary and the frame, which keeps the differential reference (invariant 10) as it is. The check runs on
the one loop `rigpack_io::run_session`, so there is no second loop.

## Consequences

How the chosen option keeps each invariant:

- **Gate before transport (`GatedFrame` only).** Every data frame still goes through the gate and reaches the transport
  only as a `GatedFrame`. The driver check comes before the gate and adds a refusal; it never admits a frame the gate
  refuses.
- **The `ApprovedImage` is the only source of write data.** The machine gets slices only through a kit helper that
  reads from the `ApprovedImage`. A pack has no other image or buffer to serve from.
- **Every data frame equals the approved image at its address.** The driver compares the payload with the approved
  image at the address and count of the radio's request. A difference, or an address or count outside the image,
  refuses the frame with the offset and the region name and ends the session.
- **Backup before the write.** The order of the driver steps does not change: the backup is read and saved before the
  first write-path frame.
- **Read back and compare after the write.** The driver still reads the image back after the write and compares it with
  the approved image. A request-driven session gets the same read back step. Requests the radio repeats do not skip it.
- **The one loop `rigpack_io::run_session`.** The request-driven machine runs on that loop. The loop gets no second
  entry.
- **Nothing at run time widens a gate (invariant 8).** The radio's request is data from the device, not configuration.
  It can only select a slice that the approved image holds, and the driver refuses everything else. No request adds an
  allowlist entry or a matcher.

Rules and texts that would change (each needs the owner's approval before the implementation):

- `docs/SAFETY.md`, the driver table: a new step for the data frame equality check and a new error code, for example
  `served-bytes-differ`. The step list of invariants 3 to 7 is extended, not weakened. **Needs the owner's approval.**
- `docs/SAFETY.md`, invariant 2 (the image policy): one sentence that a request-driven machine serves slices only from
  the `ApprovedImage`. **Needs the owner's approval.**
- The driver (`crates/rigpack-io/src/driver/`) and the write machine trait (`rigpack-proto`) change. They are safety
  paths. **Needs the owner's approval.**
- The gate semantics (option 1) do not change, and invariant 1 and invariant 8 keep their text.

Follow-ups: when the owner accepts this ADR, a `toypacket` request-driven write and fake-radio transcripts in
`conformance/` prove the shape, and row P26 changes from `planned` to `covered`.
