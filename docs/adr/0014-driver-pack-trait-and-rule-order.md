# 0014. Driver pack trait and rule order of the driver

**Status:** accepted; the DriverPack trait list is superseded in part by [ADR 0017](0017-live-get-and-set-through-the-driver.md); the explicit backup-directory wording is superseded in part by [ADR 0022](0022-default-backup-folder-for-live-writes-and-reads.md); the DriverPack trait list is superseded in part by [ADR 0023](0023-identify-through-the-driver.md)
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

*(The `DriverPack` trait list in the next paragraph is superseded in part by [ADR 0017](0017-live-get-and-set-through-the-driver.md): it adds `live_get_machine` and `live_set_machine`, and ADR 0017 adds a rule order for the live set. The rule order for the image write below stands.)*

Option 1. `rigpack_proto::DriverPack` (`crates/rigpack-proto/src/driver_pack.rs`) has exactly these items:
`identity(image) -> Option<Identity { model, firmware, size }>` (the size of the pack's read plan for the model),
`read_machine(&Identity)`, `write_machine(&Identity, ApprovedImage)`, `session(&Identity) -> Session`,
`regions(&Identity) -> &'static [Region]` and `announced(frame) -> Option<(bound, value)>` (default: nothing). Its
supertrait `GatePack` has the required constant `ID` (the pack's id, a lower-case dotted key, no default). The
driver is built with `Driver::new(options)` only. The driver `rigpack_io::Driver<P: DriverPack>` (`crates/rigpack-io/src/driver/`,
a safety path) runs a write in this order:

0. The pack id `P::ID` is a lower-case dotted key (`[a-z0-9]+(\.[a-z0-9]+)*`), before anything is opened (`pack`),
   so it cannot name a path outside the backup directory.
1. Image-only checks before any frame or transport use: identity detectable (`image-unknown`), image length equals
   the identity size (`image-size-plan`, both values).
2. Dry run by default: without the live flag nothing is opened or sent; the result is a `DryRunPlan` (identity, image
   size, the backup, write and read-back sessions with their block counts, the missing live preconditions).
3. A live write needs the live flag and an existing backup directory (`backup-dir-missing`), before any frame.
4. A full backup is read over a read-path session with the read machine of the image's identity.
5. The backup's identity against the image's, in this order: `model-mismatch`, `firmware-mismatch`, `size-mismatch`
   (each names both values; the size compares the backup's length and its identity's size); `backup-unknown` when
   the pack cannot tell it.
6. The backup is saved as `<P::ID>-<sha256>.img` with a JSON sidecar (pack id, model, firmware, size, sha256,
   rigpack version), both written and flushed before any write-path frame. An existing file of that name is kept when
   equal and never overwritten (`backup-exists-different`).
7. `ImagePolicy::<P>::load()?.approve(backup, image)` gives the `ApprovedImage` (`policy-refused`).
8. The write session runs the write machine of the `ApprovedImage` on the write path. Its `SaveBackup` is accepted
   only with the saved digest (`backup-digest`, both digests). A disconnect ends the write (`write-disconnected`);
   the driver never retries, reopens or resends a write frame. On any disconnect the driver itself ends the session
   and hands no further frame to that link, whatever the machine answers (`write-disconnected` on the write path,
   `send-after-disconnect` on a read path when the machine answers with frames). A gated write-path frame that
   announces a session bound (`announced`) narrows that bound for the rest of the write session: see below.
9. A bounded reconnect through the transport's opener, the attempts spaced on the injected clock
   (`reconnect-exhausted`, with the attempt count).
10. The read-back runs over a fresh read-path session (new gate, new read machine) and is compared with
    `ApprovedImage::image()` without the volatile spans of the layout's regions (`readback-mismatch`: offset, region,
    expected and read byte).

**One public session loop.** Every session runs on `rigpack_io::run_session::<P>(name, path, &identity, machine,
link, clock)`: the backup, write and read-back sessions of `write` and `write_packets`, the read entry and every probe
of the rate search; there is no second loop, and the test tiers replay their sequences through it too. It runs one
machine on one gate path over a public `SessionLink` (adapters `StreamLink` and `PacketLink`) and returns the
machine's outcome or failure and the frames sent. Every action batch is gated as a whole, before anything in it is
performed, by `rigpack_io::pack_gate::<P>(path, &identity)`, which is `Gate::<P>::new(path, &P::session(identity))`;
a refused batch sends nothing (`gate-refused`). A `Configure` whose rate is not one the pack declares (`transport`
rate, `rate_search` candidates, `rate_change` rate) ends the session while the batch is gated (`configure-rate`). A
write-path session (`SessionPath::Write`) needs a `SavedBackup`, whose constructor is private: only the kit's backup
save of step 6 (public as `save_backup::<P>`) creates one, so the backup-before-write rule and the digest check of
`SaveBackup` hold for any caller of the public loop; on the read path any `SaveBackup` is `backup-digest`. A failed
machine run is `machine-failed` with the reason.

**One gate, one approval.** The gate session comes only from `DriverPack::session`; no pack has a gate builder of its
own, and a test that needs another session calls `Gate::<P>::new`. An image is approved only by
`ImagePolicy::<P>::load()?.approve`, and every write factory takes the `ApprovedImage`.

**Read entry.** `Driver::read(identity, opener, clock)` and `Driver::read_packets` read the whole image of a radio of
an expected identity over one read-path `run_session`, with no live flag, no write-path gate, no write factory and no
image policy. They need an existing backup directory (`backup-dir-missing`, before anything is opened); the identity
read must be known (`backup-unknown`) and have the expected model and size (`model-mismatch`, `size-mismatch`); its
firmware is reported, not compared. The image is saved under the rules of step 6. Nothing is reconnected, retried or
reopened. The driver
opens one line per session through an `Opener` (the serial opener reopens its port path; the fake opener hands out
scripted fakes).

**Packet sessions.** `Driver::write_packets` takes a `PacketOpener` and keeps this rule order unchanged; both entry
points share one rule-order function and `run_session` over a `SessionLink`. A packet receive asks for one
packet, waits at most the time left to the machine's deadline, and takes at most the `in_buffer_size` of the pack's
declared USB settings; when the deadline has passed, the machine is ticked without a receive. A pack without USB
settings cannot run a packet session (`pack`, before anything is opened). The disconnect rules of step 8 hold
unchanged, and the only reopen is the bounded reconnect of step 9 through the `PacketOpener`, which finds a
re-enumerated device by its declared match.

**Run-time narrowing (ADR 0012).** On the write path only, the driver shows each gated `Send` frame, in batch order,
to the pack's `announced` hook. When a frame announces `(bound, value)`, the driver rebuilds the write gate from the
pack's static session with that bound set to `min(bound in force, value)`; the new gate gates every later frame of the
session, the rest of the same batch included. The whole batch is gated before anything in it is sent. An announced
value above the bound in force, or a bound the static session lacks, ends the write session before the announcing
frame is sent (`announced-bound`, naming the bound, the value and the limit); the value is never clamped and sent
anyway. The narrowing lasts for that write session; the backup and the read-back use the static session. The gate
itself is unchanged.

**Rate search and mid-session rate change (schema 0.3.2).** `Driver::search_rate` is a separate entry point, outside
this rule order: one line per candidate of the pack's `rate_search`, each set to the candidate, a bounded number of
probes from `DriverPack::probe_machine` on each, every probe frame on the read-path gate of the empty session; it ends
with the rate found, `rate-not-found` or `probe-configure`. Inside a session the order rule for `Configure` widens by
one case: after the first `Send`, a `Configure` comes only directly after an accepted rate-change answer, before the
next `Send`; the session loop applies it in batch order, only when its rate is declared (`configure-rate` otherwise),
and retries nothing.

## Consequences

- Good: a pack adds its radio to the driver with five associated functions and no run-time input; the rule order and
  the error codes are written once (`docs/SAFETY.md`) and tested against a stateful toy fake radio and recorded
  transcripts.
- Good: the logic is non-generic code over a table of the pack's functions, so the coverage of the driver is measured
  once (llvm-cov counts a generic function by its best instantiation).
- Good (resolves the former "Bad: the caller passes the pack id"): the backup files and the sidecar are named with
  `GatePack::ID`, a compile-time constant of the pack type that the driver checks before anything is opened; no
  caller passes a pack id.
- Good: the read entry, the driver and the test tiers share one public session loop, so a rule changed there holds
  everywhere; a write-path session cannot run without a backup the kit saved.
- Bad: every `GatePack` implementation, test packs included, must declare an `ID`.
- Bad: the block-clone machine already stops at a backup block that differs from the approved backup, so the digest
  check of `SaveBackup` is a second line that only a misbehaving write machine reaches.
- Good: the narrowed bound comes from the bytes the radio actually receives, so it cannot disagree with them, and
  the `Action` enum and every existing machine stay unchanged.
- Bad: a narrowed gate is rebuilt from the pack's dictionary once per announcing frame.
- Follow-ups: live sets through the driver and partial writes (P8) come later. Packet-transport sessions, the
  reconnect after a USB re-enumeration and the narrowing of an announced bound are built (K2 part 6b2).
