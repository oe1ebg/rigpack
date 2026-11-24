# 0017. Live get and live set through the driver

**Status:** accepted (owner, 2026-11-24); the explicit backup-directory wording is superseded in part by [ADR 0022](0022-default-backup-folder-for-live-writes-and-reads.md)
**Date:** 2026-11-24

Supersedes in part: [ADR 0014](0014-driver-pack-trait-and-rule-order.md) (only its `DriverPack` trait list: two
associated functions are added). The rule order of ADR 0014 for the image write stands.

## Context

The driver of `rigpack-io` runs the backup, the image write, the read-back, the read entry and the rate search on the
one session loop (`run_session`). It has no entry for the live items of a pack's protocol: the single values (a level,
a menu item) that a radio answers to a text command. The protocol machines for them exist (`LiveMemory`), and the pack
dictionary lists the gate entries for them. What is missing is the driver entry that runs them behind the same
safety rules as an image write: a live set changes a radio, so it needs the live flag, a backup directory, a full
backup, the identity check and a read-back.

## Decision drivers

- A frame reaches a transport only as a value the gate created; the one loop `run_session` runs every session (SPEC G3,
  R9, R10).
- A live set must not stop halfway on a gate refusal.
- Dry run is the default; a live write needs the live flag and a backup directory.
- No gate rule, no gate semantics and no new dependency change.

## Considered options

1. **Live set without a backup:** short, but a live set is a write and the invariants say a full backup is read before
   every write. Rejected.
2. **Old values in the backup's sidecar:** the sidecar would then differ between two backups of an equal image, and a
   repeat backup would end with `backup-exists-different`. Rejected.
3. **Full backup, a separate live record, pre-flight gate check, read-back by a fresh get.** Chosen.

## Decision

Option 3.

- `DriverPack` gains `live_get_machine(&Identity, keys)` and `live_set_machine(&Identity, pairs)`. Both default to a
  `pack` error (step `live`, "the pack has no live items"). A pack type supplies them at compile time; no run-time
  input supplies a machine.
- `Driver::live_get` is a read-path entry: it needs no live flag and no backup directory, saves nothing, opens one
  line, runs one read-path session behind `pack_gate(GatePath::Read, identity)` and never builds a write-path gate.
- `Driver::live_set` is a dry run by default (`LiveReport::DryRun` with the planned sessions: backup, live-get,
  live-set, live-read-back, and the missing preconditions). Its rule order is:
  1. the pack id (`pack`);
  2. the keys: an empty list or a key twice is `live-keys`;
  3. the machine factories, then dry run by default;
  4. the live flag and an existing backup directory (`backup-dir-missing`);
  5. a pre-flight gate of every set frame, one pair at a time, with the write-path gate, before any line opens
     (`gate-refused`); the frames of the pre-flight are dropped;
  6. the full backup on its own read-path session, then its identity check in the order `backup-unknown`,
     `model-mismatch`, `firmware-mismatch`, `size-mismatch`;
  7. the backup is saved under the existing backup rules;
  8. the old values of the keys are read on a read-path session;
  9. the live record `<id>-live-<sha256 of the record>.json` (pack id, model, firmware, backup digest, old and new
     values, rigpack version) is written and flushed, with the store rules of a backup;
  10. the set on one write-path session (`write-disconnected` on a disconnect, `machine-failed` naming the item on a
      failed answer); nothing is retried, reopened or sent again;
  11. a fresh read-path get of the same keys; the first value that differs from the one set ends with
      `live-readback-mismatch`.
- A live set does not reconnect: each of its sessions opens its line once through the opener. A set that fails after
  its first item leaves the earlier items set; the live record holds their old values for a manual restore.
- Stream transports only. The packet variants are a follow-up.

## Consequences

- Good: the live set has the same protection as an image write, on the same loop and the same gate.
- Good: a gate refusal cannot leave a half-applied live set.
- Bad: a live set opens four lines (backup, old values, set, read-back).
- Follow-ups: packet transports; ADR 0014's status line and index row are marked after the owner accepts this ADR.
