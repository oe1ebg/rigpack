# Safety invariants

rigpack enforces these invariants for every product and every pack. They are hard rules. `AGENTS.md` repeats them for agents. Gate and write behaviour are specified in `SPEC.md` (R9, R10) and ADR 0012. The gate and the image write policy are in `rigpack-proto` (K2); the driver rules (3 to 7) are in the driver of `rigpack-io` (see [The driver](#the-driver)).

## What rigpack owns and what a pack owns

| rigpack (mechanism) | Pack (rules) |
| --- | --- |
| the gate, its match kinds and frame layouts | `frame_layouts`, `read_allowlist`, `write_set`, `deny`, `opt_ins` |
| refinements are ANDed with the kit matcher | named refinements in code (they only narrow) |
| the write rules of the driver | model, image-size and firmware checks |
| dry run, backup, read-back | which commands are the pack's own |
| the image-level write policy check | `image_policy`: writable ranges, preserved parts, resolvers in code (they only add preserved bytes) |

A rule change is a change in the product's spec. It needs the owner's approval in that product's repository.

## Invariants

1. **Gate before transport.** A frame reaches a transport only as a value that the gate created (`GatedFrame`: private constructor, not `Clone`, consumed when sent, so a retry needs a new check). The read path admits only the enabled entries of the pack's `read_allowlist`. The write path admits the enabled entries of its `write_set` plus the read path. `deny` wins over both, unless every admitting entry is in the deny entry's `except` list. An opt-in opens only on the paths it declares; a read-only opt-in never opens on the write path. Every set form outside `write_set` is refused before it reaches a transport. A pack refinement can only narrow an entry; it never admits a frame the kit matcher refuses.
2. **Image-level write policy.** Before a write machine exists, rigpack compares the new image with the backup read from the radio: a byte may differ only inside a writable range and outside every preserved part (static, or resolved by the pack from the backup; a resolver can only add preserved bytes). Anything else is refused with the offset and the region of the first offending byte. The write machine takes only the resulting `ApprovedImage`, and it stops before any write frame when its own backup read differs from the approved backup. This covers radios that write a transformed image, where a frame-level gate cannot see which image bytes change.
3. **Dry run by default.** The plan is shown. Nothing is sent.
4. **Live write needs two things.** An explicit flag and a backup directory. Without a backup directory the write is refused.
5. **Backup first.** A full backup is read immediately before every write and saved to the backup directory.
6. **Refusal on mismatch.** The driver refuses to write on a model, image-size or firmware mismatch with the file.
7. **Read back and compare.** After every write the driver reads the image back and compares it. A difference ends with the documented error and a non-zero exit.
8. **Nothing at run time widens a gate.** No configuration, environment variable, MCP client, binding call or UI can add a pack, a spec, an allowlist entry or a matcher. Packs are compiled in: the gate and the policy are generic over the pack type (`GatePack`), whose dictionary is a compile-time constant. No public API accepts a spec, a pack, an allowlist, a matcher or a refinement at run time. The run-time inputs (enabled opt-ins, a target identity, session bounds such as an announced length) only narrow: enabling an undeclared opt-in is an error, a target removes entries, a missing or low bound refuses. A bound never lifts a deny.
10. **Differential reference.** The Python twin `tools/protocol_gate.py` decides from the dictionary alone. The fixed-seed corpus in `conformance/toyclone/gate/` must give the same decisions in Rust for every case without a refinement, and Rust admits must be a subset of twin admits. The gate and the write policy keep 100 % line and region coverage, the twin 100 % branch coverage (`tools/coverage_floors.json`).
9. **No radio in CI.** CI uses the fake radios in `conformance/`. A live session against a real radio needs the owner's go in that session.

## The driver

`rigpack_io::Driver<P: DriverPack>` (`crates/rigpack-io/src/driver/`, a safety path, ADR 0014) enforces invariants 3 to 7
in this order. Every error has a stable code (`DriverError::code`).

| Step | Rule | Error code |
| --- | --- | --- |
| 1 | The pack can tell the identity (model, firmware, size) of the image, before any frame or transport use | `image-unknown` |
| 1 | The image has the size of its model's read plan (names both values) | `image-size-plan` |
| 2 | Without the live flag: nothing is opened, read or sent, not even the backup read; the result is a dry-run plan (identity, image size, the backup, write and read-back sessions with their block counts, the missing live preconditions) | (none) |
| 3 | A live write needs the live flag and an existing backup directory, before any frame | `backup-dir-missing` |
| 4 | A full backup is read over a read-path session with the read machine of the image's identity | `machine-failed`, `gate-refused` |
| 5 | The backup's identity matches the image's, in this order (each error names both values) | `model-mismatch`, `firmware-mismatch`, `size-mismatch`, `backup-unknown` |
| 6 | The backup is saved as `<pack id>-<sha256>.img` with a JSON sidecar (pack id, model, firmware, size, sha256, rigpack version), both flushed to disk before any write-path frame; an equal existing file is kept, a different one is never overwritten | `backup-exists-different`, `backup-io` |
| 7 | The pack's image policy approves the image against the backup | `policy-refused` |
| 8 | The write machine comes only from the `ApprovedImage`; its `SaveBackup` must have the saved digest (no block-write frame otherwise); a frame that announces a session bound narrows it for the rest of the write session, and a larger or unknown announced bound ends the session before that frame is sent; the driver raises `write-disconnected` on any transport disconnect during the write, whatever the write machine answers, with no retry, reopen or resend | `backup-digest`, `announced-bound`, `gate-refused`, `write-disconnected`, `machine-failed` |
| 9 | A bounded reconnect through the transport's opener (`Opener` or `PacketOpener`), the attempts spaced on the injected clock; the only reopen of a run | `reconnect-exhausted` |
| 10 | A fresh read-path session reads the image back; it equals the approved image outside the volatile ranges of the layout's regions (names the offset, the region, the expected and the read byte) | `readback-mismatch` |

Every action batch of every session goes through `Gate::gate_actions` of the session's own path (read for the backup
and the read-back, write for the write session), built with the pack's session. A refused batch sends nothing and ends
the run (`gate-refused`, naming the path and the refusal). Transport failures other than a disconnect are `io`; a pack
that cannot build a machine, a gate or its policy is `pack`.

On a disconnect the driver, not the machine, ends the session, and it never hands another frame to that link, whatever
the machine answers. It asks the machine once for its failure (`machine.disconnected()`) and gates or sends none of
the frames in the answer. On the write path the session ends with `write-disconnected` (the machine's failure, if it
gave one, is the detail). On a read path (the backup read and the read-back) a machine that answers with its failure
ends the session with `machine-failed`; one that answers with frames ends it with `send-after-disconnect` (the session
and the number of frames, none of them sent). The reconnect before the read-back is unchanged.

| Error code | Meaning |
| --- | --- |
| `write-disconnected` | The transport reported a disconnect (on send or on receive) during the write session; the driver ended it, whatever the write machine answered |
| `send-after-disconnect` | After a disconnect on a read path (backup or read-back), the machine answered with frames instead of its failure; the driver sent none and ended the session |
| `announced-bound` | A write frame announced a session bound above the bound in force, or a bound the pack's static session lacks; the driver ended the write session before that frame was sent |

The session loop applies `Configure` as a typed line
`Control` before the first send of each session and keeps `inter_frame_ms` between two sends.

### Serial rate search

`Driver::search_rate` (`crates/rigpack-io/src/driver/search.rs`, schema 0.3.2) finds the line rate a radio answers at,
from the pack's `rate_search` (candidate rates in order, the probe sequence, probes per candidate, the pause between
them). It is a separate entry point: it is not part of `write` or `write_packets`, which behave as before.

- It needs no live flag and no backup directory. A pack without `rate_search` or without a serial `transport` gets
  `pack` before anything is opened.
- Every probe frame goes through the read-path gate only, built with the empty session (no opt-in, no target, no
  bounds): the identity of the radio is not known before the probe answers. The search never builds a write-path gate
  and never calls the write factory. A refused probe batch sends nothing and ends the whole search (`gate-refused`,
  path read); no further line is opened.
- It is bounded: one line per candidate, in order, with `Control::Line` set to the candidate rate, and at most
  `attempts` probes on it, each repeated probe after `pause_ms` on the injected clock. At most `rates.len()` lines are
  opened and at most `rates.len() * attempts` probe frames are sent.
- A probe that ends with `Done` returns the rate (`RateFound`: rate, candidate, attempt). A probe that fails (timeout,
  unexpected or short answer) counts as no answer. A disconnect ends the whole search under the read-path disconnect
  rules above (session `probe`); it is not counted as no answer. A probe machine that emits `Configure` ends the search
  before anything of its batch is performed (`probe-configure`): only the search sets the line.
- When every candidate is used up, the search ends with `rate-not-found`, naming the candidates in order and the
  attempts per candidate.

### Rate change inside a session

A block-clone sequence may change the line rate after its `ident` (the step of the spec's `rate_change` object). The
rate-change request is a frame like every other: it is gated on the session's own path, and a request the gate does
not admit ends the session before anything of its batch is sent (`gate-refused`, no line setting after the opening
one). After an accepted answer the machine emits `Configure` with the spec's settings and the new rate, first in its
batch; the session loop applies it as `Control::Line`, in batch order, before the next frame is sent, and changes
nothing else. The kit does not check the new rate against a list: the frame that asks for it is what the gate checks.
After the change, a missing answer ends the session with `machine-failed` (timeout) and a disconnect ends it under the
rules above (`write-disconnected` on the write path). Nothing is retried, reopened, re-searched or sent again inside
that session.

| Error code | Meaning |
| --- | --- |
| `rate-not-found` | No candidate rate of the pack's rate search answered the probe; names the candidates and the attempts per candidate |
| `probe-configure` | The probe machine of a rate search emitted a `Configure`; the search ended before anything of that batch was performed |

### Packet sessions

`Driver::write_packets` runs the same rule order over packet transports, through the same session loop as
`Driver::write` (one implementation over an internal link). The same gate applies: every batch is gated on the
session's path before anything in it is performed, only `GatedFrame`s reach the packet link, and a refused batch
sends nothing. The disconnect rules above hold unchanged. A receive asks for one packet, waits at most the time left
to the machine's deadline, and takes at most the `in_buffer_size` of the pack's declared USB settings; a pack without
them cannot run a packet session (`pack`, before anything is opened). The driver reopens a device only between the
write session and the read-back, through the `PacketOpener` (the USB opener finds a re-enumerated device by its
declared match, never by its old address), with the bounded, spaced attempts of step 9. A disconnect inside the write
session is never retried or reopened.

### Run-time narrowing of a session bound

A pack can name a session bound that a write-path frame announces (`DriverPack::announced`, ADR 0012, ADR 0014): a
transfer length, say. The driver asks the hook only on the write path, for each frame the gate admitted, in batch
order. When a frame announces a value, the driver rebuilds the write gate from the pack's static session with that
bound set to the smaller of the bound in force and the announced value; every later frame of the session, the rest of
the same batch included, is gated with it, so a data frame that ends beyond the announced length is refused
(`gate-refused`, `BoundExceeded` on that bound) and nothing of its batch is sent.

- It only narrows. An announced value above the bound in force, or a bound the static session lacks, ends the write
  session before the announcing frame is sent (`announced-bound`). The value is never clamped and sent anyway, and a
  bound is never added.
- It is scoped to one write session. The backup, the read-back and any later run use the pack's static session.
- It changes no gate rule and no gate semantics: the static session is the pack's, compiled in.

Not built yet: live sets through the driver, partial writes (P8).

## Tiers

| Tier | May send | Enabled by |
| --- | --- | --- |
| read | only the pack's `read_allowlist` | always |
| write | the pack's `write_set` and its `read_allowlist` (the backup read and the read-back) | CLI live flag and backup directory. MCP `--allow-write`, `--backup-dir` and a plan token |
| deny | never | not enabled |

The MCP server is `--read-only` by default. A write tool refuses before any frame reaches the transport when a precondition is missing.

## Live sessions

Log every session against a real radio here: date, radio, what was sent, outcome. rigpack itself has no live session yet.
