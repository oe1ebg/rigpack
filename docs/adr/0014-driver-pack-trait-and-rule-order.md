# 0014. Driver pack trait and rule order of the driver

**Status:** proposed
**Date:** 2026-11-22

## Context

SPEC R10 and G3 ask for a driver that writes an image to a radio only after a dry run was possible, a backup was
read and saved, the image matched the radio's model, firmware and size, and the pack's image policy approved it; and
that reads the image back and compares it after the write. The driver is part of the kit and holds no radio fact.
What it needs from a pack (how to tell the identity of an image, which machines read and write, which gate session
applies, which bytes are volatile) has to come from a compiled-in pack type, as the gate rules do (ADR 0006,
ADR 0012). Both radio families restart or re-enumerate after a write, so the read-back needs a reconnect, and a
disconnect during the write must never be retried.

## Decision drivers

- Nothing at run time widens a gate or supplies pack logic (invariant 8 of `docs/SAFETY.md`).
- No function takes raw image bytes for writing; the write machine is built from an `ApprovedImage` only.
- Every refusal comes before the first frame it is meant to prevent, and names both values or the offset and region.
- The driver is testable without a radio: injected opener and clock, fake radios, 100 % line and region coverage.
- The rules are in one fixed order that the documentation, the tests and the error codes share.

## Considered options

1. **A pack-facing trait `DriverPack: GatePack` in `rigpack-proto`**, with associated functions only: the identity
   of an image, a read-machine factory, a write-machine factory that takes an `ApprovedImage`, the gate `Session` for
   an identity, and the regions of the identity's layout. The driver in `rigpack-io` is generic over it.
2. **Run-time values** (a struct of closures, or a trait object) handed to the driver by the caller. A caller could
   then assemble a pack at run time, which the invariants forbid.
3. **Extend `Pack` of `rigpack-codec`** (ADR 0008). It would make the codec crate depend on the protocol crate and
   mix file formats with radio sessions.

## Decision

Option 1. `rigpack_proto::DriverPack` (`crates/rigpack-proto/src/driver_pack.rs`) has exactly these items:
`identity(image) -> Option<Identity { model, firmware, size }>` (the size of the pack's read plan for the model),
`read_machine(&Identity)`, `write_machine(&Identity, ApprovedImage)`, `session(&Identity) -> Session` and
`regions(&Identity) -> &'static [Region]`. The driver `rigpack_io::Driver<P: DriverPack>` (`crates/rigpack-io/src/driver/`,
a safety path) runs a write in this order:

1. Image-only checks before any frame or transport use: identity detectable (`image-unknown`), image length equals
   the identity size (`image-size-plan`, both values).
2. Dry run by default: without the live flag nothing is opened or sent; the result is a `DryRunPlan` (identity, image
   size, the backup, write and read-back sessions with their block counts, the missing live preconditions).
3. A live write needs the live flag and an existing backup directory (`backup-dir-missing`), before any frame.
4. A full backup is read over a read-path session with the read machine of the image's identity.
5. The backup's identity against the image's, in this order: `model-mismatch`, `firmware-mismatch`, `size-mismatch`
   (each names both values; the size compares the backup's length and its identity's size); `backup-unknown` when
   the pack cannot tell it.
6. The backup is saved as `<pack id>-<sha256>.img` with a JSON sidecar (pack id, model, firmware, size, sha256,
   rigpack version), both written and flushed before any write-path frame. An existing file of that name is kept when
   equal and never overwritten (`backup-exists-different`).
7. `ImagePolicy::<P>::load()?.approve(backup, image)` gives the `ApprovedImage` (`policy-refused`).
8. The write session runs the write machine of the `ApprovedImage` on the write path. Its `SaveBackup` is accepted
   only with the saved digest (`backup-digest`, both digests). A disconnect ends the write (`write-disconnected`);
   the driver never retries, reopens or resends a write frame. On any disconnect the driver itself ends the session
   and hands no further frame to that link, whatever the machine answers (`write-disconnected` on the write path,
   `send-after-disconnect` on a read path when the machine answers with frames).
9. A bounded reconnect through the transport's opener, the attempts spaced on the injected clock
   (`reconnect-exhausted`, with the attempt count).
10. The read-back runs over a fresh read-path session (new gate, new read machine) and is compared with
    `ApprovedImage::image()` without the volatile spans of the layout's regions (`readback-mismatch`: offset, region,
    expected and read byte).

Every action batch goes through `Gate::gate_actions` of the session's own path, built with the pack's session; a
refused batch sends nothing (`gate-refused`). A failed machine run is `machine-failed` with the reason. The driver
opens one line per session through an `Opener` (the serial opener reopens its port path; the fake opener hands out
scripted fakes).

## Consequences

- Good: a pack adds its radio to the driver with five associated functions and no run-time input; the rule order and
  the error codes are written once (`docs/SAFETY.md`) and tested against a stateful toy fake radio and recorded
  transcripts.
- Good: the logic is non-generic code over a table of the pack's functions, so the coverage of the driver is measured
  once (llvm-cov counts a generic function by its best instantiation).
- Bad: the backup file name holds the pack id that the caller passes; the trait has no id of its own.
- Bad: the block-clone machine already stops at a backup block that differs from the approved backup, so the digest
  check of `SaveBackup` is a second line that only a misbehaving write machine reaches.
- Follow-ups: packet-transport sessions, live sets through the driver and partial writes (P8) come later; the reconnect
  after a USB re-enumeration comes with the USB transport and toypacket.
