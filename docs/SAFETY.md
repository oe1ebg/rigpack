# Safety invariants

rigpack enforces these invariants for every product and every pack. They are hard rules. `AGENTS.md` repeats them for agents. Gate and write behaviour are specified in the requirements `gate` (R9) and `transports-driver` (R10) in `openspec/specs/` and ADR 0012. The gate and the image write policy are in `rigpack-proto` (K2); the driver rules (3 to 7) are in the driver of `rigpack-io` (see [The driver](#the-driver)).

## What rigpack owns and what a pack owns

| rigpack (mechanism) | Pack (rules) |
| --- | --- |
| the gate, its match kinds and frame layouts | `frame_layouts`, `read_allowlist`, `write_set`, `deny`, `opt_ins` |
| the gated vendor request, its decision and the gating in the session loop | `vendor_control` (requests per path, deny), bridge code that maps a control to inert requests |
| refinements are ANDed with the kit matcher | named refinements in code (they only narrow) |
| the write rules of the driver | model, image-size and firmware checks |
| dry run, backup, read-back | which commands are the pack's own |
| the image-level write policy check | `image_policy`: writable ranges, preserved parts, resolvers in code (they only add preserved bytes) |

A rule change is a change in the product's spec. It needs the owner's approval in that product's repository.

## Invariants

1. **Gate before transport.** A frame reaches a transport only as a value that the gate created (`GatedFrame`: private constructor, not `Clone`, consumed when sent, so a retry needs a new check). The read path admits only the enabled entries of the pack's `read_allowlist`. The write path admits the enabled entries of its `write_set` plus the read path. `deny` wins over both, unless every admitting entry is in the deny entry's `except` list. An opt-in opens only on the paths it declares; a read-only opt-in never opens on the write path. Every set form outside `write_set` is refused before it reaches a transport. A pack refinement can only narrow an entry; it never admits a frame the kit matcher refuses. A USB vendor control request reaches a device only as a `GatedVendorRequest` (private constructor, not `Clone`) that the gate created from the pack's compiled-in `vendor_control` table (ADR 0015): an enabled request entry whose `paths` contain the path must match its direction, request, value, index and length; a vendor deny entry always wins (it has no `except`). Transports take only the gated value; no public API takes the raw fields of a control transfer, and a per-packet header is stripped on IN only, so every OUT byte is a gated frame. A purge, a drain and a port reset send no frame: a drain only receives, and the purge control and the modem lines are typed controls that carry no frame bytes. A retry (schema 0.3.9) repeats only a read frame, which the gate checks again, and nothing on the write path is retried. A radio-started read acknowledges only with read-path frames (schema 0.3.10). A protocol generation (schema 0.3.11) only selects among rules the pack declared at compile time, and a firmware below the declared minimum is refused (`firmware-below-minimum`) before any write-path frame. A padded request (schema 0.3.22, capability P38, ADR 0033 approval (a)): an allow entry that names a compile-time `request_framing` admits only a frame of exactly that framing's size, whose length field gives a valid length inside the frame, whose every byte from the valid length up to the checksum is the declared pad byte, and whose last byte is the sum8 of the declared coverage; its match, opt-in, targets, session bounds and refinement then decide on the valid bytes exactly as they decide an unpadded frame, and any mismatch means the entry does not match. Such an entry never admits an unpadded frame, and an entry without `request_framing` sees the whole frame as before. Deny entries are checked against the whole frame and against the valid bytes, so padding can neither carry nor hide a command. The gated frame is the whole padded frame, which is the only thing a transport sends. `request_framing` is read only from the compiled-in protocol of the pack: no public function, binding, option, environment variable or tool takes a framing, a pad byte or a `request_framing` at run time.
2. **Image-level write policy.** Before a write machine exists, rigpack compares the new image with the backup read from the radio: a byte may differ only inside a writable range and outside every preserved part (static, or resolved by the pack from the backup; a resolver can only add preserved bytes). Anything else is refused with the offset and the region of the first offending byte. The write machine takes only the resulting `ApprovedImage`, and it stops before any write frame when its own backup read differs from the approved backup. This covers radios that write a transformed image, where a frame-level gate cannot see which image bytes change. A request-driven machine (schema 0.3.15) serves slices only from the `ApprovedImage`.
3. **Dry run by default.** The plan is shown. Nothing is sent.
4. **Live write needs the explicit flag and a usable backup folder.** The full backup is read and stored before any write frame, in the folder the user names or, without one, in the product's default backup folder (ADR 0022). The folder must accept files (a probe file is written and removed); otherwise the driver refuses the run with `backup-dir-missing` before a transport is opened and before any frame, for every host of the session core. The backup never goes to a temporary directory.
5. **Backup first.** A full backup is read immediately before every write and saved to the backup folder. Backups are content-addressed (an equal image is stored once) and are never deleted by the kit.
6. **Refusal on mismatch.** The driver refuses to write on an image-size or firmware mismatch with the file, and on a model mismatch unless the models differ only in variant fields that the compiled-in pack declares and the operator confirmed that difference explicitly for this write. It also refuses a write by the verification status of the model (ADR 0033 WP15, P43, owner approval (c) of 2026-11-30, a change of this invariant): the status comes only from the pack's version dictionary (the one status that file detection reports), and the pack's protocol may declare per model whether the image read and the write are allowed (schema 0.3.24, `model_access`; a model without an entry is allowed on both paths). A model whose write allowance is false is refused with `model-write-not-allowed`, and a model whose read allowance is false is refused on every image read with `model-read-not-allowed`, whatever any flag says. The declaration check also compares the status that the pack's `model_access` hook returns with the status of the version dictionary, which the driver takes from the pack's compile-time `DriverPack::spec()`: a hook whose status is better than the dictionary's ends the run with a `pack` error that names `model_access`, before any line opens, any backup or any frame, with or without the flag. A model that is listed in the version dictionary but not verified is written only when the operator sets the explicit flag for this write (`--allow-unverified`, `allow_unverified`, `allowUnverified`); without it the write ends with `model-unverified` after the backup read and before the backup is saved and before any write-path frame. A model that the pack identifies but the version dictionary does not list has the status unknown and is always refused on the write path with `model-unknown`, with or without the flag: the flag covers only known but unverified models. A read needs no flag. The flag is explicit, per write and checked in the driver only: it is never remembered, it never reaches a gate, a policy, an allowlist or a write set, and no file, environment variable, binding call or MCP client can supply or change a status or an allowance. No gate is widened by this rule. A third part of the invariant (ADR 0033 WP16, P45, owner approval (e) of 2026-11-30) lets the pack declare, in schema 0.3.25 `model_compatibility`, the fixed positions of the model string in an image and directed pairs of an image model and a radio model, each with one of two outcomes. For a declared `write_as_is` pair the image is written as it is, except that the bytes at the declared model-string positions come from the radio's backup, so the radio keeps its model string; the image write policy checks that image exactly as before, no writable or preserved range is widened and the read-back compares that image. For a declared `convert` pair the driver runs exactly the named rule of the pack's conversion dictionary, with its fixed parameters, over the radio's backup as template, and the converted image must identify as the radio's identity and carry the radio's model string, otherwise the run ends with `model-conversion-failed`. A pair the pack does not declare stays refused with `model-mismatch`, and an image whose text at a declared position disagrees with its own model is refused with `model-string-mismatch`. The order of the checks is `backup-unknown`, `firmware-below-minimum`, the model decision, the firmware and size checks, the model access check of P43 on the radio's model and then the image's model, then the conversion or the model-string transfer; every refusal ends the run before the backup is saved and before any write-path frame. Pairs, positions and outcomes are compile-time pack data: no file, environment variable, binding call, option or MCP client adds a pair, changes an outcome or selects a conversion, `--confirm-variant` and `--allow-unverified` change no compatibility decision, the live set keeps its strict model equality, and no gate rule, allowlist or write set changes.
7. **Read back and compare.** After every write the driver reads the image back and compares it. The compare first leaves out the volatile ranges of the layout (F23). It then leaves out only the bits inside per-bit masks, and the bytes inside commit-rewritten ranges, that the compiled-in pack declares for the model (schema 0.3.13, capability P32, ADR 0032 approval (c)); they come only from compile-time pack data, never from a file, an environment variable, an option, a client or a binding call, and they are distinct from the volatile ranges. Every tolerated byte is counted per declared entry, zero included, and the write report lists every entry with its count. At a position of a value that the driver generated for this write (schema 0.3.14, capability P33, same approval), the read-back expects exactly the bytes generated and written in this run, never the bytes from before; each generated entry is counted and reported apart from the tolerated ones, and the report never carries the value. A live set of a model whose pack declares live-set options (schema 0.3.16, capability P30, ADR 0032 approval (d)) reads back, on a fresh read-path session, every item it set or restored except the link item: a set item against the requested value, a restored item against its old value. The temporary items and the link items come only from compile-time pack data (`DriverPack::live_set_options`), never from a file, an environment variable, an option, a client or a binding call. The link item is set last, on its own write-path session after the read-back and after every restore, gets no read-back, and the result lists it as not read back. Schema 0.3.29 (ADR 0039, extending ADR 0032) adds three declarations that only keep this compare as strict or make it stricter; they are described in the section "Read-back scope, verification read and verify pass" below. Any other difference, secret ranges included, ends with the documented error and a non-zero exit.
8. **Nothing at run time widens a gate.** No configuration, environment variable, MCP client, binding call or UI can add a pack, a spec, an allowlist entry or a matcher. Packs are compiled in: the gate and the policy are generic over the pack type (`GatePack`), whose dictionary is a compile-time constant. No public API accepts a spec, a pack, an allowlist, a matcher or a refinement at run time. The run-time inputs (enabled opt-ins, a target identity, session bounds such as an announced length) only narrow: enabling an undeclared opt-in is an error, a target removes entries, a missing or low bound refuses. A bound never lifts a deny.
10. **Differential reference.** The Python twin `tools/protocol_gate.py` decides from the dictionary alone. The fixed-seed corpus in `conformance/toyclone/gate/` must give the same decisions in Rust for every case without a refinement (the corpus holds padded cases of the padded request form), and Rust admits must be a subset of twin admits. Its vendor corpus must give exactly the same vendor decisions in Rust. The gate and the write policy keep 100 % line and region coverage, the twin 100 % branch coverage (`tools/coverage_floors.json`).
9. **No radio in CI.** CI uses the fake radios in `conformance/`. A live session against a real radio needs the owner's go in that session.

## The explain function

`Gate::<P>::explain(&self, frame) -> Explanation` (`crates/rigpack-proto/src/gate/explain.rs`, ADR 0031) tells what the
gate would decide for a frame, for `command_describe`. It is read only: it runs the one evaluation that the admitting path
(`Gate::check`) runs, so there is no second copy of the rules; it never builds a `GatedFrame`, holds no frame bytes,
changes no state and opens nothing; it works on the compiled rules only, and no public item takes rules, a matcher, a
refinement or an opt-in list at run time. Nothing converts an `Explanation` into a value that a transport or the driver
accepts. `command_describe` evaluates it with the empty session (no opt-ins, no target, no bounds) on each path, so a
write entry that names a session bound reports `bound_exceeded`. The verdict conversion lives once, in
`rigpack_io::explain`; a test pins the signatures of `gate/explain.rs` and that it never calls the gated-frame
constructor, and the integration tier of both packs proves that explain and check agree for every case of the gate corpus.

## The driver

`rigpack_io::Driver<P: DriverPack>` (`crates/rigpack-io/src/driver/`, a safety path, ADR 0014) enforces invariants 3 to 7
in this order. Every error has a stable code (`DriverError::code`). A driver is built with `Driver::new(options)`
only; the pack id comes from the pack type (`GatePack::ID`), never from the caller.

| Step | Rule | Error code |
| --- | --- | --- |
| 0 | The pack's `GatePack::ID` is a lower-case dotted key (`[a-z0-9]+(\.[a-z0-9]+)*`), before anything is opened (also for `read`, `read_packets` and `save_backup`), so an id cannot name a path outside the backup directory | `pack` |
| 1 | The pack can tell the identity (model, firmware, size) of the image, before any frame or transport use | `image-unknown` |
| 1 | The image has the size of its model's read plan (names both values) | `image-size-plan` |
| 2 | Without the live flag: nothing is opened, read or sent, not even the backup read; the result is a dry-run plan (identity, image size, the backup, drift-check (only for a model whose pack declares one), write and read-back sessions with their block counts, the missing live preconditions) | (none) |
| 3 | A live write needs the live flag and a backup folder that accepts a file, before any open and before any frame (the shell supplies one: the folder the user names or the default backup folder; the driver proves it by a probe file, also without a shell) | `backup-dir-missing` |
| 4 | A full backup is read over a read-path session with the read machine of the image's identity | `machine-failed`, `gate-refused` |
| 5 | The backup's identity matches the image's, in this order (each error names both values): the model comparison is split, equal models pass, two models that the compiled-in pack declares as a variant pair pass only with the operator's per-write confirmation (without it the run ends with `variant-confirmation-required`, reported after the firmware and size checks), and any other model difference is `model-mismatch`, confirmed or not | `model-mismatch`, `variant-confirmation-required`, `firmware-mismatch`, `size-mismatch`, `backup-unknown` |
| 6 | The backup is saved as `<P::ID>-<sha256>.img` with a JSON sidecar (pack id, model, firmware, size, sha256, rigpack version), both flushed to disk before any write-path frame; an equal existing file is kept, a different one is never overwritten | `backup-exists-different`, `backup-io` |
| 7 | The pack's image policy approves the image against the backup, with the generated values of the model (P33) laid into the image before the policy sees it | `policy-refused` |
| 8 | The write machine comes only from the `ApprovedImage`; its `SaveBackup` must have the saved digest (no block-write frame otherwise); a frame that announces a session bound narrows it for the rest of the write session, and a larger or unknown announced bound ends the session before that frame is sent; the driver raises `write-disconnected` on any transport disconnect during the write, whatever the write machine answers, with no retry, reopen or resend | `backup-digest`, `announced-bound`, `gate-refused`, `write-disconnected`, `machine-failed` |
| 8a | In a request-driven write (schema 0.3.15, ADR 0026 option 2), before the gate, the driver decodes the radio's request and each data frame of the machine by the pack's compile-time declaration and compares them with the `ApprovedImage`: the frame's address and count equal the request, its payload equals the approved image at that address and count, and a request outside the image is refused; every write-path frame of such a session other than the declared control frames is such a checked data frame. A difference ends the session before that frame is sent, and every checked frame still goes through the unchanged gate | `served-bytes-differ` |
| 9 | A bounded reconnect through the transport's opener (`Opener` or `PacketOpener`), the attempts spaced on the injected clock; the only reopen of a run. The error names the last failed open attempt | `reconnect-exhausted` |
| 10 | A fresh read-path session reads the image back; it equals the approved image outside the volatile ranges of the layout's regions and outside the declared per-bit masks and commit-rewritten ranges of the compiled-in pack for the model (each tolerated byte is counted per declared entry, zero included, and reported; at a declared generated position it equals exactly the bytes generated and written in this run, counted and reported per entry apart from the tolerated ones; names the offset, the region, the expected and the read byte of any other difference) | `readback-mismatch` |
| 10a | The restore run (schema 0.3.17, capability P31): the write above unchanged, then a bounded wait for the radio's restart, then the live set of the caller's items in the pack's declared order with the live-set rules above. A backup file whose state marker is not radio-read is refused before any line opens (F25). The restart wait is the restore run's own bounded reopen: one line open per probe, each probe the pack's identify machine on the read path behind the read-path gate of the empty session, spaced on the injected clock, never a write-path frame; rule 9 and its only reopen stay as they are for the write step. Over packet radios the same run is `Driver::restore_packets`, where a probe whose device open fails counts as unanswered (see "The restore run over packet radios" below). A failed step ends the run, later steps do not run, and the error keeps its code and names the step | `backup-not-radio-read`, `restore-not-declared`, `restore-restart-timeout` |

Every session runs on the one session core, with `run_session` as its native pump (the public `rigpack_io::run_session::<P>`, `crates/rigpack-io/src/driver/session.rs`):
the backup, write and read-back sessions of `write` and `write_packets`, the read entry and every probe of the rate
search. There is no second loop. It runs one machine on one gate path for one `Identity` over a `SessionLink` (the
adapters `StreamLink` over a `StreamTransport` and `PacketLink` over a `PacketTransport` with a receive size), and
returns the machine's outcome (`Done` outcome or `Failed` failure) and the number of frames sent. Its rule order is the
one of this section:

- Every action batch is gated as a whole, on the session's own path (read for the backup, the read-back and the read
  entry, write for the write session), before anything in it is performed. The gate is `rigpack_io::pack_gate::<P>`,
  that is `Gate::<P>::new(path, &P::session(identity))`; on the write path its bounds are narrowed by announced bounds
  (below). A refused batch sends nothing and ends the session (`gate-refused`, naming the path and the refusal).
- A `Configure` whose rate the pack does not declare ends the session while the batch is gated (`configure-rate`):
  nothing of that batch is sent or applied. The declared rates are the `transport` rate, the `rate_search` candidates
  and the `rate_change` rate of the pack's `protocol.json`; a pack that declares none (a USB-only pack) refuses every
  `Configure`. This holds at the start of a session and mid-session, on stream and packet links.
- On a link behind a bridge, the line setting of a `Configure` is carried out by the inert vendor requests the link's
  bridge code maps it to (`SessionLink::vendor_requests`, ADR 0015). Each one is gated with the session's gate
  (`Gate::check_vendor`) while the batch is gated, before anything of the batch is performed; then they go to the link
  in order, in place of the control. A refused request ends the session (`gate-refused`): nothing of that control, of
  its batch or after it reaches the link. The rate search gates the line setting of each candidate the same way, with
  the read-path gate of the empty session, before any probe on that line.
- A write-path session (`SessionPath::Write`) needs a `SavedBackup`. Its constructor is private: only the kit's backup
  save (step 6, public as `rigpack_io::save_backup::<P>`) creates one. A `SaveBackup` action is accepted only when its
  SHA-256 equals that backup's digest; on the read path (no saved backup) any `SaveBackup` ends the session. Both end
  with `backup-digest` before any later frame is sent.

Transport failures other than a disconnect are `io`; a pack that cannot build a machine, a gate or its policy, or whose
id is invalid, is `pack`.

On a disconnect the driver, not the machine, ends the session, and it never hands another frame to that link, whatever
the machine answers, except the one gated leave frame of the next section. It asks the machine once for its failure (`machine.disconnected()`) and gates or sends none of
the frames in the answer. On the write path the session ends with `write-disconnected` (the machine's failure, if it
gave one, is the detail). On a read path (the backup read and the read-back) a machine that answers with its failure
ends the session with `machine-failed`; one that answers with frames ends it with `send-after-disconnect` (the session
and the number of frames, none of them sent). The reconnect before the read-back is unchanged.

### Leave the mode after a failure (ADR 0033, WP14; P39)

A prepared read can declare a connect step (R8.12) that runs before the enter frame. The connect frame is a gated read-path frame like any other. A failed connect step (a refused, lost, short or unexpected answer, a disconnect, an interrupt or a gate refusal) sends no enter frame and no leave frame: the mode was never entering, so there is nothing to leave. The declared discard window drains and drops received bytes only before the first frame of the run, with receives only and no purge control. The window ends after at most `discard_ms`, also when bytes arrive without a pause, and it ends at once on an empty receive of a USB packet link, so older bytes can remain. A declared unlock step comes before the connect frame. A connect frame that the hooks gave when the machine was built and do not give when the run starts ends the run with a pack error at `prepared_read` before any frame; the connect step is never skipped. A pack that uses the prepared machine as its normal read gets the hook mismatch error of a live write only after the line opens, still before any frame. After the connect answer is accepted the machine reports a progress point before its next frame, so an interrupt that came while the answer was awaited ends the run with `interrupted` and no enter, prepare or leave frame follows the connect frame. No option, binding or client turns the connect step or the window on, off or wider.

Once a session has entered the radio's mode, the session core sends the pack's declared leave frame once after any
error, interrupt or disconnect. This holds for the read, verify (read-back) and write sessions and for every other
session that runs on the core. The machine reports its mode (not entered, entering, entered, leaving or left; the
default is no mode) and builds the leave frame; the pack's protocol declares it, so the protocol schema does not change.

- The leave frame is a gated frame of the session's own path: the read-path gate on a read path, the write-path gate
  (which admits the read path) on the write path. No gate rule, allowlist, write set or gate semantics changed. A frame
  the gate refuses is not sent, and the refusal is recorded.
- It is sent at most once per session and is never retried. The driver never reopens or reconnects to send it. A
  machine that is already leaving or has left (its own leave frame was sent) gets no second one.
- Leaving or left counts only once the core handed the machine's own leave frame to the link (R10.19). A machine can
  report a progress and its own leave frame in one batch with its mode already leaving. When the session ends at that
  progress, the rest of the batch (gated and waiting, or held back for a re-lock) is dropped and the machine's frame is
  never sent. The core then sends the declared leave frame once, by the same path: the same gate, the same timeout, the
  outcome in the error. The re-lock frame goes first, once. No cancel or re-lock frame is sent twice. A frame that was
  sent, also one whose answer is missing, gets no second one. The error code does not change.
- A failed live write can still be installed. When all write blocks were sent and answered and the link then reports a
  fault other than a disconnect during the re-lock, the core sends the leave frame. A radio that installs the image at
  the leave frame then installs the complete approved image, but the run ends with `io` and without a read-back, and the
  error does not say that the image was installed. A lost answer to the last write block has the same effect: the run
  ends with an error, the leave frame is sent and there is no read-back. After such an error, read the radio to see
  which image it holds.
- A possibly entered mode gets one leave frame too (R10.23), but only when the machine reports the mode entering. Of the
  kit's machines only the prepared read with an enter step does (the read modes `prepared` and `prepared-announced`): it
  reports entering from the batch with its enter frame until it takes the enter answer. A machine that a pack builds
  itself must report entering to get this leave. When the session ends in that mode (a lost or short answer, a
  checksum error, an unexpected answer, a disconnect or an interrupt) and the core handed the enter frame to the link,
  the radio may be in its mode, so the core sends the declared leave frame once, by the same path. The first error stays
  the reported error. The core starts no subscription in the mode entering and sends no cancel frame for it. Nothing is
  retried, no link is reopened and no second enter frame is sent. No run-time option enables or disables this rule.
- No leave is sent when the mode was never entered: a failure before the enter frame was handed to the link, an enter
  frame that the gate refused, a clear refusal (the enter hook answers with a Nak), or a machine without a mode.
- No leave is sent either after a lost, short or unusable enter answer when the machine does not report entering,
  although the radio may be in its mode. This holds for the diagnostic read, which reports no mode, and for every
  machine of a pack that reports its mode only as not entered until the enter answer is accepted: the plain read (also
  as the backup and the read-back of a write), the grown read, identify, the live get, the live set and the write. After
  such an error, check the radio before the next session.
- After a disconnect the driver hands the same link only the cancel frames of a subscribing read session (section
  "Event subscriptions") and then the leave frame, each once. Without subscriptions the leave frame is the only frame.
  The machine's own frames after a disconnect are still never sent (`write-disconnected` and `send-after-disconnect`
  keep their meaning). A link that fails the send records the leave as `unsent`.
- The outcome is recorded in the `leave` member of the driver error (machine results schema 0.1.11): `answered` (a frame
  the pack's leave-answer check accepts arrived within the leave step's declared timeout), `unanswered`, `unsent` or
  `refused`. The text of the error names it. The outcome never changes the error's code and never turns a failure or a
  refusal into success.
- When the answer to the enter frame asks for a password and the pack declares no password mode, the machine refuses at
  the enter step without a retry (no second enter frame, no password frame); the mode counts as entered, so the leave
  frame is sent.
- A read or write run that takes the caller's interrupt handle (`Driver::read_interruptible`,
  `Driver::read_packets_interruptible`, `Driver::write_interruptible`, `Driver::write_packets_interruptible`) ends with
  `interrupted` when the handle is raised at a progress point of any session of the run, after the leave frame. An
  interrupted write leaves the radio's image as it was (the radio installs a stream only when it ends complete), and
  no read-back is run. The existing read and write entries are never interrupted; the live-set interrupt keeps its code
  and behavior.
- No interruptible write skips the read-back of a write that was sent. Once the last write frame of the write session
  has gone out, the reconnect, the read-back session and the compare run to the end without taking the interrupt. A
  failed compare or read-back keeps its own error code; a handle that is still raised afterwards ends the run with
  `interrupted` (for a restore: step `restart`, before any restart probe). Before the last write frame an interrupt
  ends the run as described above.
- The identify entries that take the caller's interrupt handle (`Driver::identify_interruptible`,
  `Driver::identify_packets_interruptible`) end with `interrupted` when the handle is raised at a progress point of the
  identify session: the declared leave frame is sent at most once, only when the radio's mode was entered, and no
  identity is returned. The existing identify entries are never interrupted.
- The restore entry that takes the handle (`Driver::restore_interruptible`) handles an interrupt per step. The checks
  before any line opens and a dry run take no interrupt and open nothing. In the write step the handle is taken at the
  progress points of the backup read, the drift check and the write session up to the last write frame: the run ends
  with the restore error for step `write` and code `interrupted`, the leave frame is sent once when the mode was
  entered, and the restart and live-set steps do not run (the stored backup and payload files stay as they are). After
  the last write frame the read-back runs to its end (rule above). In the restart step the handle is checked before each
  probe and at each progress point of a probe: step `restart`, code `interrupted`, the leave frame once, no further
  probe. In the live-set step the existing rule holds: a handle raised before any live-set frame ends with
  `live-interrupted` with nothing put back, and an interrupt inside the live set puts back and reads back the temporary
  items this session changed. The existing `Driver::restore` takes the handle in its live-set step only.
- The bindings reach these entries only through the one session core: Python `identify`, `read`, `write` and `restore`
  by Ctrl-C (the call's signal check at each progress point raises the handle; the error is `interrupted`, or
  `live-interrupted` in the live-set step of a restore, with the KeyboardInterrupt as its cause), and wasm and JS
  `identify`, `read` and `write` by the `interrupted` event as the answer to a progress step (the JS `signal` option,
  an AbortSignal, makes the pump send it; wasm and JS have no restore run). The mode-taking forms
  (`Driver::read_with_interruptible`, `Driver::read_packets_with_interruptible`) and the interruptible core
  constructors of the step module are thin adapters. An interrupt from a binding sends only the leave frame (and the
  remaining read-back of a sent write) and no other frame, and no gate, allowlist, write set or write policy changes.
  The diagnostic, record, file and device-info reads are not interrupted by a binding.
- The CLI binary turns Ctrl-C into the same handle for `identify`, `read`, `write`, `restore`, `report` and the product
  subcommands that declare `Extension::opens_radio` (ADR 0054; tokio's signal
  support on a thread of its own, no unsafe code). The subcommand is the first argument that does not start with a
  hyphen, so `--json` may stand before it. The command ends with the driver error `interrupted` (or
  `live-interrupted` in the live-set step of a restore) and the exit code of the shared table. An extension takes
  Ctrl-C only at a progress point of an interruptible driver entry. Other subcommands (the side-read commands among
  them) and the MCP server keep the default Ctrl-C behavior.

| Error code | Meaning |
| --- | --- |
| `interrupted` | The caller interrupted an identify, read, write or restore run through an interruptible entry (ADR 0033, WP14): the leave frame was sent once if the mode was entered; an interrupt before the last write frame left the radio's image as it was, and a write that was sent still ran its read-back to the end; exit code 1 |
| `write-disconnected` | The transport reported a disconnect (on send or on receive) during the write session; the driver ended it, whatever the write machine answered |
| `drift-detected` | The drift check of a model that declares one (schema 0.3.13) read different bytes before and after its read-only command; names the first differing offset and both bytes; the run ends with exit code 4 after the backup and before any write-path frame |
| `generated-source-missing` | A live write needs a generated value (schema 0.3.14) that the caller did not supply, or a caller value does not fit its declared size or encoding; a value is never truncated and no report or message carries it; the run ends with exit code 2 before any line opens |
| `served-bytes-differ` | A frame of a request-driven write (schema 0.3.15) differs from the approved image, its address or count differs from the radio's request, the radio asked for a range outside the image, or a plain frame took the place of a checked data frame; the driver ended the write session before that frame was sent, nothing of it or of a later frame was sent; names the offset and the region; the run ends with exit code 4 |
| `send-after-disconnect` | After a disconnect on a read path (backup or read-back), the machine answered with frames instead of its failure; the driver sent none and ended the session |
| `announced-bound` | A write frame announced a session bound above the bound in force, or a bound the pack's static session lacks; the driver ended the write session before that frame was sent |
| `configure-rate` | A machine emitted a `Configure` with a rate the pack does not declare (`transport` rate, `rate_search` candidates, `rate_change` rate); the session ended while the batch was gated, nothing of it was sent or applied; names the rate and the declared rates |

The session loop applies a declared `Configure` as a typed line `Control` before the first send of each session and
keeps `inter_frame_ms` between two sends.

### The session core and its pump (ADR 0028)

Every rule of this document is decided in the sans-IO session core, `rigpack_io::driver::step`
(`crates/rigpack-io/src/driver/step.rs`), through the step machines of `crates/rigpack-io/src/driver/flow.rs` and
`crates/rigpack-io/src/driver/exchange.rs` and the pure rules of `crates/rigpack-io/src/driver/rules.rs`. A `Core` runs
one operation (identify, read, write with backup, live get, live set, the rate search, or one session of
`run_session`). It never blocks and uses no file, thread, wall clock or transport. `Core::start` and `Core::step` give
back one `Output` at a time: a `Step` for the pump to carry out, or `End` with the operation's result or its
`DriverError`. The pump answers each step with exactly one `Event`:

| `Step` (core to pump) | `Event` (pump to core) |
| --- | --- |
| `Folder` (does the backup folder accept a file: it exists and a probe file can be written and removed) | `Folder { usable }` |
| `Open` (open or reopen the link) | `Opened`, or `Failed` |
| `Sleep` (wait on the pump's clock) | `Slept` |
| `Clock` (the link's clock) | `Tick` |
| `Send` (a `GatedFrame`, not before a time) | `Sent`, `Disconnected` or `Failed` |
| `Receive` (until a deadline) | `Received`, `Disconnected` or `Failed` |
| `Map` (the link's inert vendor requests for a control) | `Requests`, or `Failed` |
| `Control` (a `GatedControl`) and `Vendor` (a `GatedVendorRequest`) | `Applied`, `Disconnected` or `Failed` |
| `Store` (a backup file or a live record) | `Stored`, or `StoreFailed` |
| `Progress` | `Noted` |

- **Gated values only.** A frame reaches a transport only as the `GatedFrame` that the core's call of `pack_gate::<P>`
  created, a vendor request only as a `GatedVendorRequest`, a line setting only as a `GatedControl` whose rate the pack
  declares. No `Step` or `Event` takes raw bytes or raw control fields to send. The whole batch is gated before any of
  it is emitted, and after a disconnect no frame is emitted.
- **Confirm stored, then write.** Before it emits any `Open`, the core asks `Folder`; a no (a missing folder, or one that accepts no file) ends the run with
  `backup-dir-missing`. The core computes the backup files (name from `P::ID` and the SHA-256, image, sidecar) and emits
  them as `Store` steps. It emits no write-path frame until the pump answered `Stored` for each of them; a
  `StoreFailed` ends the run with `backup-exists-different` or `backup-io`, and no write-path frame follows. A
  `SavedBackup` is still made only by the backup save.
- **A wrong answer ends the run.** An event that does not answer the pending step ends the run with `io`; after its
  end the core emits nothing more. The reconnect (its attempts, the `reconnect_delay` before each, the inter-frame
  spacing) is decided by the core as `Sleep`, `Open` and `Send` steps.
- **The pump holds no rule.** The native pump (`run_session`, `Driver`, `save_backup`;
  `crates/rigpack-io/src/driver/session.rs`) only carries out the steps: it opens the link through an opener, sends,
  receives, applies, sleeps on the injected clock and stores files (create new, keep an equal file, never overwrite a
  different one, flush). It has no branch of any invariant. Another pump must do the same and may not add a rule.

### Read entry

`Driver::read(identity, opener, clock)` over stream transports and `Driver::read_packets(identity, opener, clock)` over
packet transports read the whole image of a radio the caller expects to be of `identity`. They need no live flag,
build no write-path gate, and never call the write factory or the image policy.

| Rule | Error code |
| --- | --- |
| The pack id is a lower-case dotted key; `read_packets` needs the pack's USB settings (receive size `in_buffer_size`); both before anything is opened | `pack` |
| A backup folder that accepts a file, before anything is opened | `backup-dir-missing` |
| The image is read with the read machine of `identity` over one read-path `run_session`; a disconnect ends it under the read-path rules above | `gate-refused`, `configure-rate`, `machine-failed`, `send-after-disconnect` |
| The pack can tell the identity of what it read | `backup-unknown` |
| Its model and its size (the length read and the identity's size) equal the expected identity's, each error naming both values; the firmware is reported, not compared | `model-mismatch`, `size-mismatch` |
| The image is saved under the backup rules of step 6 (`<P::ID>-<sha256>.img` and its sidecar, both flushed; an equal file is kept, a different one is never overwritten) | `backup-exists-different`, `backup-io` |

It returns the identity read, the image, the two file paths and the digest. It opens the link once: it does not
reconnect, retry or reopen.

### Identify (ADR 0023)

`Driver::identify(opener, clock)` over stream transports and `Driver::identify_packets(opener, clock)` over packet
transports ask a radio who it is. They run on the read path only, with the read-path gate of the empty session (no
opt-in, no target, no bounds: the gate of the rate search's probe), need no live flag and no backup folder, build no
write-path gate, never call the write factory, the image policy, the live factories or `save_backup`, and write no file.
`DriverOptions` play no part. The caller supplies no session, opt-in, allowlist or target.

| Rule | Error code |
| --- | --- |
| The pack id is a lower-case dotted key; `identify_packets` needs the pack's USB settings; the pack's identify machine exists; all before anything is opened | `pack` |
| One line or device is opened | `io` |
| One session named `identify` runs on the one session loop, every batch gated as a whole by the empty-session read gate; a frame it does not admit sends nothing (a toyclone block read needs the bound `image_length`, which the empty session lacks) | `gate-refused` |
| The `Configure` rules, the read-path disconnect rules and the read-path `SaveBackup` rule apply unchanged | `configure-rate`, `machine-failed`, `send-after-disconnect`, `backup-digest` |
| A failed machine ends the identify naming the session `identify`; an outcome other than `Identity` is a pack error | `machine-failed`, `pack` |

The identity it returns has `firmware` `""` and `size` 0 where the pack cannot tell them from the exchange. Nothing is
reconnected, retried or reopened. The safety-path files this change touches are
`crates/rigpack-io/src/driver/mod.rs`, `session.rs`, `identify.rs`, `tests.rs` and
`crates/rigpack-proto/src/driver_pack.rs`; the rule order of read, write, live and the rate search does not change.

### Serial rate search

`Driver::search_rate` (`crates/rigpack-io/src/driver/search.rs`, schema 0.3.2) finds the line rate a radio answers at,
from the pack's `rate_search` (candidate rates in order, the probe sequence, probes per candidate, the pause between
them). It is a separate entry point: it is not part of `write` or `write_packets`, which behave as before.

- Every probe runs on the session loop of `run_session` (with the probe gate below), and keeps its own rule for a
  `Configure` (`probe-configure`).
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
nothing else. The new rate must be one the pack declares (`configure-rate` otherwise, before anything of the batch is
sent or applied), and the frame that asks for it is what the gate checks.
After the change, a missing answer ends the session with `machine-failed` (timeout) and a disconnect ends it under the
rules above (`write-disconnected` on the write path). Nothing is retried, reopened, re-searched or sent again inside
that session.

| Error code | Meaning |
| --- | --- |
| `rate-not-found` | No candidate rate of the pack's rate search answered the probe; names the candidates and the attempts per candidate |
| `probe-configure` | The probe machine of a rate search emitted a `Configure`; the search ended before anything of that batch was performed |

### Packet sessions

`Driver::write_packets` runs the same rule order over packet transports, through the same session loop as
`Driver::write` (`run_session` over a `PacketLink`). The same gate applies: every batch is gated on the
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

### Run-time narrowing by an answer on the read path

A machine can report that an answer it accepted announces a value for a named session bound (`Machine::take_answer_bound`,
R10.22, ADR 0055). The kit's prepared read reports the size of its accepted prepare answer under the bound that the
pack's `PreparedHooks::size_bound` names; the default names none, and then nothing is reported. The session core asks
the machine after each answer, only on a read path. When a value is reported, the core rebuilds the read gate of that
session from the pack's static session with the bound set to the smaller of the bound in force and the value. Every
later frame of the session, the rest of the same batch included, is gated with it, so a block read that ends beyond the
announced size is refused (`gate-refused`, `BoundExceeded` on that bound) and nothing of its batch is sent.

- It only narrows. A value above the bound in force changes nothing and the session goes on; a bound the static
  session lacks is never added. A second value only narrows further.
- It is scoped to one read session (the backup and the read-back of a write run included). The next session and the
  next run use the pack's static session. The new gate keeps the target, the opt-ins, the subscriptions and the
  per-run secret marker of the session.
- Only the pack's compiled code names the bound, and only an answer that the gate admitted and the machine accepted
  supplies the value. No caller, binding, MCP client, configuration or environment can name a bound or a value.
- It changes no gate rule: deny still wins, the read path still admits only the `read_allowlist`, and a write frame on
  a read path stays refused.
- On the write path only the pack's `announced` hook narrows a bound (see above). A machine's report narrows nothing there.
- An identify session and each restart probe of a restore run keep the read-path gate of the empty session (no
  opt-in, no target, no bounds) after a report, never the pack's normal read gate. The rate-search probe session
  ignores a report too.
- Two reports of one bound before the core takes the report keep the smaller value.

### Partial write (P8)

A pack may set `block_plan.partial_write` (schema 0.3.4). The block-clone write machine then sends only the write
blocks whose bytes in the approved image differ from the approved backup; one function, `BlockPlan::write_blocks`,
picks them. Nothing else changes:

- The full backup is still read first and compared block by block with the approved backup; a difference ends the run
  before any write frame. The image policy, the gate, `deny` and the rule order are the same, and every frame of a
  partial write passes the write-path gate in the one session loop.
- After a partial write the driver reconnects and reads the whole image back and compares it with the whole approved
  image (without the volatile spans), so a byte that differs in a block that was not written is found.
- `DriverOptions::all_blocks` marks the approved image (`ApprovedImage::all_blocks`) so that every write block is sent.
  The marker never changes the approved bytes or the backup.
- In partial mode an image that equals the backup ends after the backup is read, checked, saved and approved: the
  driver returns `Report::Unchanged` and opens no write session and no read-back line, builds no write-path gate and
  does not call the pack's write factory.

### Radio-owned parts (schema 0.3.26, P44, ADR 0033 approval (d))

A pack may declare radio-owned parts in its protocol (`radio_owned`): ordered sets chosen by markers on declared fields
of the image or of the radio's backup, each with whole ranges and bit merges (offset, length, mask), and a per-write-kind
entry (only `clone`) that adds a wider set. The rule:

- The declaration is compile-time pack data. It reaches the driver only through `DriverPack::radio_owned()`. No file,
  environment variable, configuration, binding argument or MCP client adds a set, a part, a marker or a write kind.
- The hook must return the dictionary's declaration (R10.16). Before any line opens, also in a dry run, the write driver
  compares what `DriverPack::radio_owned()` returns with the `radio_owned` section of the pack's `PROTOCOL`: sets, parts,
  masks, markers (source, field, value) and write kinds, in both directions. The resolved marker position is left out,
  because it is not in the dictionary. A difference ends the run with a `pack` error that names
  `radio_owned`: nothing opens, no backup is saved and no frame is sent. A pack that declares the section and leaves the
  hook at its empty default is refused in every write, restore and live set.
- A marker position comes only from `RadioOwned::resolve(spec)` (R10.18). The position and the other parts of a marker are
  private to `rigpack-proto`: code outside it reads a marker and builds one without a position. A hook must return markers
  that it resolved against the pack's spec. The check refuses a hook that returns an unresolved marker with a `pack` error
  that names `radio_owned`. It cannot tell which spec the pack passed: a pack with two specs that resolves against the
  wrong one gets wrong positions, and nothing refuses it.
- The merge only takes bytes or masked bits from the radio's backup. One pure function of `write_policy`
  (`write_policy::preserve::build`) lays the chosen set (the first whose markers all hold; a last set without markers is
  the default; none when no set holds) and, for the `clone` kind, the kind's parts into the user's image. A merge sets
  each byte to `(image AND NOT mask) OR (backup AND mask)`. Every byte outside the declared parts, and every bit where the
  result differs from the backup, is the user's. The function is idempotent and refuses an image and a backup of different
  lengths and a part or marker that leaves the image.
- The driver runs it after the backup read, after the model, compatibility and access checks and after the model-string
  transfer or conversion of P45, before the backup is saved, before the image policy check, the drift check, the write
  session and the read-back. A refusal ends the run with `preserve-refused` before the backup is saved and before any
  write-path frame, naming the range, merge or marker.
- It never widens a writable range. The merged image still passes the unchanged image policy approval, the gate and the
  write set. A user change in a byte outside every writable range is still refused with that byte's region, whether or not
  a declared part covers it. The gate and its Python twin do not change. The read-back compares against the merged image.
- The `clone` kind is chosen only by the explicit per-run option `clone` (CLI `--clone`, MCP write-plan `clone`, Python
  `clone`, wasm/JS `clone`). It is off by default and never remembered, and the restore run has no such option. A pack that
  declares no clone entry refuses the option with `clone-not-declared` before any line opens, also in a dry run. The
  option never reaches a gate, an allowlist, a write set or the image policy.
- Dry-run plans list the write kind and the declared sets with their markers, and the clone parts when the option is set;
  written and unchanged results (and the restore result's write step) carry `preserve`: the chosen set, the write kind
  and each applied range and merge with its changed-byte count.

### Declaration hooks match the dictionary (R10.16, R10.17, R10.20, R10.21)

A `DriverPack` hook that returns the declaration of a section of the protocol dictionary must return what the
dictionary declares. One driver check compares the eleven sections with their hooks, in both directions, for the
identity of the run: `radio_owned`, `minimum_firmware`, `readback`, `generated`, `request_write`, `operator_values`,
`live_set`, `variant_set`, `model_compatibility`, `restore` and `model_access` (the read and write allowances of the
model). The compare uses the dictionary's entries for the model of the run's identity, and for its firmware where the
section depends on it. A difference, or a dictionary that does not load, ends the run with a `pack` error that names the
section: nothing opens, no backup is saved and no frame is sent. The check runs for a write, a restore's write step and
a live set, in a dry run and in a live run. It runs again before the backup is saved when the radio's identity differs
from the image's. No option, binding, client or environment variable turns it off, and no test-only switch exists.

The check has these limits:

- It does not run for a read in any mode, an identify, a rate search, a live get, a subscription, or a diagnostic, record
  or file read. It does not run for a session that a caller runs with the public low-level `run_session`, also on the
  write path.
- It compares every part of a declaration except the layout of `Readback`, the resolved marker position, and the frame
  layouts that an operator slot and a `request_write` declaration resolve their fields against. The gate still checks
  every frame.
- It compares the model status that the `model_access` hook returns only in one direction: a hook status that is better
  than the status of the version dictionary (verified, unverified, unknown) ends the run. An equal or worse hook status
  passes. The dictionary status comes from the compile-time `DriverPack::spec()` (ADR 0056).
- It does not catch a pack that resolves a hook against a second spec.

### Secret guard (ADR 0033 WP18, P48)

A write whose image identity has a secret view declared by the pack reads its backup with the privileged read, so the
backup holds the radio's secret ranges in full. The guard compares the bytes of the image to be written with that backup
in every range of the view.

- It is the last check of the model and merge step: after the model access, compatibility and radio-owned merge checks,
  with the image that is to be written (after the model decision and the radio-owned parts), before the backup is saved,
  before the drift check, before the image policy and before any write-path gate or frame. It sends no frame and builds no
  gate.
- A difference ends the run with `secret-differs` (exit code 4). The error names the secret view, the offset and size of
  the first differing range and the layout region at that offset, never a byte value. A refused run has opened only the
  backup session and has saved no backup.
- The explicit per-run option `allow_secret_change` (CLI `--allow-secret-change`, MCP write-plan `allow_secret_change`,
  Python `allow_secret_change`, wasm/JS `allowSecretChange`) lets the write go ahead. It is off by default and never
  remembered. It reaches only the guard and the reports: never a gate, an allowlist, a write set, the image policy, the
  model access or any other check, so a write that another check refuses is refused the same way with it. The MCP write
  tool takes no flag: only a plan made with the option lets its token opt in. The restore run has no such option and does
  not run the guard; a live set does not either.
- The read-back still compares against the image that was written, with the secret ranges compared.
- A dry run compares nothing and opens nothing: its plan lists the secret views of the image's model (key and ranges) and
  the flag. A written report carries `secret_guard`: whether the guard checked, the flag, and the differing views with key,
  offset, size and region.

### The expected plan of a write (ADR 0044 S2)

A user interface or a tool confirms a dry-run plan first and writes later. The expected plan refuses the live write when
the plan of that run is not the confirmed one.

- A write dry run reports `plan_digest`: the lower-case hex SHA-256 of one canonical JSON object. The core defines it
  once (`plan_digest` of rigpack-io); no shell computes it a second way.
- The object holds `digest_version` (1), `image_sha256` (the image handed to the write, before the generated values are
  laid in) and every field of the dry-run plan except `kind`, `missing` and `plan_digest`: identity, image size,
  sessions, partial write, variants and the variant confirmation, model status, `allow_unverified`, compatibility, the
  preserved parts and write kind, secret views, `allow_secret_change` and the operator values with the supplied values.
  Keys are sorted by byte order at every level, arrays keep the plan order, there is no white space, and the text is
  UTF-8.
- The digest does not cover the live flag, the backup folder, the port, the host name, the adapter address, the reconnect
  settings, the sources of the generated values or the per-run secret. A user interface drops a confirmation itself when
  one of these changes (ADR 0044 decision 4).
- A live write with an expected plan (CLI `--expected-plan`, Python `expected_plan`, wasm/JS `expectedPlan`) builds its
  own plan with the same code as the dry run and compares the digests. A difference ends the run with `plan-differs`
  (exit code 4): the error names both digests, and no line opened, no backup was read, no file was stored and no frame
  was sent. The check comes after the checks a dry run also makes and after the backup-folder check.
- MCP has no argument for it: the plan token of `radio_write_plan` carries the digest, and `radio_write` passes it on.
- The expected plan reaches only this comparison: never a gate, an allowlist, a write set, an opt-in, the image policy,
  the model access or any other check. With a matching digest the write runs as without the option. It is not
  remembered. A dry run ignores it, and the restore run has no such option.

### Stored payload and plan (ADR 0033 WP19, P49)

Every live write, and the write step of a live restore, keeps the exact bytes it sends and the plan of the write, so
that an operator can see afterwards what was put on the radio.

- **What is stored.** The payload is the image that the write session receives: the approved image after the model
  decision and conversion, the radio-owned merge, the generated values and the all-blocks choice. It is not the frame
  stream, which the machine builds during the session. The plan is a deterministic UTF-8 JSON file with no time stamp:
  the pack id, the identity of the run (model, firmware, size), the payload's file name, size and SHA-256, the backup's
  SHA-256, the write kind and the all-blocks flag, the blocks the write session sends (offset and size each; none for an
  unchanged stop), the compatibility outcome, the radio-owned parts, the secret guard record, the generated-value counts
  and the rigpack version.
- **When.** After the backup is saved and the image policy approved, and before the unchanged stop, the drift check and
  the write session. So every write-path frame comes after both files, and the unchanged report can name them. Storing
  admits no frame and changes no gate, allowlist, write set or image policy. A write that the secret guard, the
  compatibility check, the model access check or the radio-owned merge refuses stores no payload and no plan.
- **Names.** Both files go in the backup folder of the run, under the backup's store rules: written new and flushed to
  disk, with a SHA-256 in each name. The payload is `<pack id>-payload-<SHA-256 of the payload>.bin`, the plan
  `<pack id>-plan-<SHA-256 of the plan>.json`. They never equal the backup or sidecar names of the run. An existing file
  of that name with equal content is kept; the plan is named by its own digest, so rewriting the same payload after the
  radio changed adds a new plan.
- **Never overwritten.** An existing file of that name with other content is never overwritten: the run ends with
  `payload-exists-different`, which names the path. A write or flush failure ends it with `payload-io`, which names the
  path. Both come before any write-path frame.
- **Dry run.** A dry run stores nothing: no payload, no plan and no backup.
- **Reports.** The written and unchanged reports, and through them the restore report's write step, carry a required
  `stored_payload` record: the payload path, its SHA-256 and size, the plan path and the plan's SHA-256. The CLI, the MCP
  write tier, Python and wasm/JS pass it through. There is no option.

### Live get and live set (ADR 0017)

`Driver::live_get` reads live items on the read path: no live flag, no backup directory, one line, one read-path
session, nothing saved, no write-path gate. `Driver::live_set` is a dry run by default. Both run over stream
transports; `Driver::live_get_packets`, `Driver::live_set_packets` and `Driver::live_set_packets_interruptible` run the
same flows over packet transports, with the same rules and protections. A packet receive takes at most the
`in_buffer_size` of the pack's USB settings: a pack without USB settings is `pack` before anything is opened, in a live
get after the keys and in a live set together with the machine factories, so in a dry run too.

### The restore run over packet radios

`Driver::restore_packets` and `Driver::restore_packets_interruptible` run the restore run of rule 10a over a packet
opener, with the rule order, checks, step names, error codes and interrupt points of `Driver::restore` and
`Driver::restore_interruptible`. The checks before any line (the backup file's state marker, the image identity, the
restore declaration, the live-set pre-checks and, in a live run, the pre-flight write-path gate of every set frame) open
no device, and neither does a dry run. A pack without USB settings is `pack` before anything is opened. The write step
has every rule of `Driver::write_packets` except the secret guard, and has no write kind; the live-set step has every
rule of `Driver::live_set_packets`. No gate, gate path, opt-in or write-policy rule differs from the stream run.

One rule holds on packets only: during the restart wait, a probe whose device open fails counts as unanswered and is
waited out, within the same limit, because a packet radio may drop off the bus and come back while it restarts. On
streams nothing changes: a failed open ends the restart step.

The rule order of a live set:

1. the pack id (`pack`);
2. the keys: an empty list or a key twice is `live-keys`; both checks run before any machine factory and before
   anything is opened;
3. dry run by default: without the live flag nothing is opened or sent (`LiveReport::DryRun` lists the sessions and the
   missing preconditions);
4. the live flag and a backup folder that accepts a file (`backup-dir-missing`);
5. a pre-flight gate of every set frame on the write path before any line opens (`gate-refused`), so a gate refusal
   cannot leave a half-applied set; the frames of the pre-flight are dropped. It gates the first batch of the live-set
   machine and every frame the pack lists in `DriverPack::live_set_frames`, which a pack needs when its machine sends
   its set frames only after an answer (an enter frame, say);
6. a full backup on its own read-path session, checked in the order `backup-unknown`, `model-mismatch`,
   `firmware-mismatch`, `size-mismatch`;
7. the backup is saved and flushed (`backup-exists-different`);
8. the old values are read on a read-path session;
9. the live record `<id>-live-<sha256>.json` (old and new values, the backup's digest) is written and flushed, and a
   different file of that name is never overwritten;
10. the set on one write-path session; a disconnect ends it with `write-disconnected`, a failed answer with
    `machine-failed` naming the item; nothing is retried or reopened;
11. a fresh read-path get of the same keys, compared as JSON values (`live-readback-mismatch`).

A live set that fails after its first item leaves the earlier items set; the live record holds their old values for a
manual restore, except for a model whose pack declares live-set options (schema 0.3.16, capability P30, ADR 0032
approval (d)). For such a model the rule order above is extended:

- a refused item (the radio's declared refusal answer) is reported per item and the next item is sent; a late or stray
  answer is skipped while the machine waits for the current item's answer, and a value is never assigned to another
  item; an item with no right answer within its timeout is unanswered;
- only items whose requested value differs, as a JSON value, from the old value read in step 8 are set; an item the
  radio left unanswered in that read, by refusal or timeout, is skipped. Both are reported per item and send no frame;
  with nothing left to set no write-path session opens;
- a request that names a link-changing item whose declaration lacks the opt-in is refused with
  `live-link-not-opted-in` before anything is opened, also in a dry run;
- at the end of the set, on success, on error or on interrupt, the driver restores each temporary item that this
  session changed, and only those, to its old value. The restore runs on a write-path session on its own line, and
  every restore frame is the item's own declared set command filled with the old value, a gated frame of the pack's
  write-path gate; a refused or failed restore ends with `live-restore-failed`, naming the items not restored and the
  original error code. The set and the restore are read back on a fresh read-path session;
- the link item goes last, on its own write-path session after the read-back and after every restore, with no
  read-back; the result lists it as not read back. An interrupt or error before that session means it is never sent;
- a caller can interrupt through the interrupt handle of the driver entry that takes one: the native pump delivers it
  to the session core as an event, no further set or link frame is sent, the restore and its read-back run, and the run
  ends with `live-interrupted`. An interrupt during the restore takes effect only after it. The existing live-set entry
  is never interrupted, and the wasm session has no interrupt. Every other difference still ends with the documented
  error and a non-zero exit. Every session runs on `run_session` with the gate of `pack_gate`; no gate rule changed.

| Error code | Meaning |
| --- | --- |
| `live-keys` | A live request has no key or names a key twice; nothing was opened |
| `live-readback-mismatch` | A fresh read after the set gave another value than the one set (or, for a restored item, than its old value); names the key, the value set and the value read |
| `live-link-not-opted-in` | A live set names a link-changing item (schema 0.3.16) whose declaration lacks the opt-in; nothing was opened, also in a dry run; exit code 4 |
| `live-interrupted` | The caller interrupted a live set (schema 0.3.16): no further set or link frame was sent, the temporary items this session changed were restored and read back, and the result lists them |
| `live-restore-failed` | A restore at the end of a live set was refused or failed (schema 0.3.16): the error names the items not restored and the code of the error the run had ended with before |
| `backup-not-radio-read` | A restore run was given a file whose state marker is not radio-read (a new-file state or a stored value outside the enum); nothing was opened, also in a dry run; exit code 4 |
| `restore-not-declared` | A restore run has no declaration for the model, or a live item outside the declared order (schema 0.3.17); nothing was opened, also in a dry run; exit code 4 |
| `restore-restart-timeout` | The radio did not answer a restart probe within the declared limit after the image write (schema 0.3.17): the error names the limit and the probes; the live-set step did not run |

### The JavaScript pump and the browser backup (ADR 0028, steps 2 and 3)

The WebAssembly binding and `rigpack-js` reach a radio for **identify, read and write** (no live get or set). The session core of rigpack-io stays
the one place of every rule; the pump in JavaScript (`packages/rigpack-js/src/radio/pump.ts`) answers each step with one event
and holds no rule: it checks no identity, size, code, gate or folder rule, and every decision comes from the core's end. A
driver end error is thrown as `RigpackError` of kind `driver` with the driver's code.

- **A transport receives only bytes from a send step of the core.** The bytes of a send step are copied from the `GatedFrame`
  the core made (a vendor step from a `GatedVendorRequest`, a control step from a `GatedControl`). The pump wraps them in a
  nominal `SendFrame` (a `#private` field, a constructor token that does not leave the module, a `WeakSet` of what the pump
  issued). A transport's `send` accepts only that type: a `Uint8Array`, a forged object or a cast value does not compile and is
  refused at run time before any byte reaches a port. A frame or vendor call that the pump issued is single use, on every JS
  transport: taking it removes it from the issued set, and a second take is refused before any byte is written (a taken one
  stays used up also when the write fails or the link is closed). No exported function or method takes bytes to send, and the module
  exports no `live_set`, `search_rate` or session constructor; its one `write` takes the image as the core's input file, never bytes to send.
- **The fake radios reach JavaScript only in the test module** (`wasm-pkg-test/`, built with the feature `fake-radios`, git-ignored,
  not in the package's files). A frame reaches a fake as the core's own `GatedFrame`, moved inside wasm; the fake refuses bytes
  from JavaScript that differ from it and records nothing.
- **The browser backup rule.** The only usable backup target of a read in a browser is a `FileSystemDirectoryHandle` the user
  granted with readwrite permission that is not inside the origin-private file system; a stored file must be a direct child of
  that folder. The origin-private file system, IndexedDB, a cache, a download and no option at all are refused: the pump answers
  the folder step "not usable", the core ends with `backup-dir-missing` before it opens anything. In Node the folder is
  `backup.dir` or the default folder of ADR 0022, computed by the one resolver in `rigpack_io::backup_dir` (`HOME`,
  `XDG_DATA_HOME`, `APPDATA` only); the pump creates a missing folder (mode 0700), proves it accepts a file, stores new files only,
  keeps an equal file and never overwrites a different one.

### The live write from JavaScript (ADR 0028, step 3)

`write` in the module wraps the `write` and `write_packets` cores of `rigpack_io::driver::step`; the pack id still comes only
from `GatePack::ID` of the registered entry. No rule moved to JavaScript, no driver, gate or write-policy source changed.

- **The explicit live flag.** A live write needs the boolean `true`. `live` and `allBlocks` reach the core as `true` only for
  that literal value; `undefined`, `false`, `1`, `'true'`, `{}` and `null` give a dry run, which opens nothing and asks for no folder.
- **The core's order of rules**, unchanged: pack id, image checks, dry run, the folder step, the backup read, `Store` of the
  backup before any write frame, identity, size and firmware checks, the image policy, the gated write, the reconnect and the
  read-back that is compared with the image. The pump answers each step with one event and decides nothing.
- **Store before any write frame.** The core sends no write-path frame before the pump answered `stored` for the backup and its
  sidecar. A `storeFailed` answer ends the run with `backup-exists-different` or `backup-io`, and no write-path frame follows.
- **The browser rule.** A live write in a browser has one usable target: a granted directory handle that is not in the
  origin-private file system. The origin-private file system, IndexedDB, a cache, a download and no target are answered
  "not usable", and the core ends with `backup-dir-missing` before it opens the transport.
- **The read-back** is the core's: a difference ends with `readback-mismatch` (exit code 3). A gate, model, firmware, size,
  drift, policy or image-size refusal has exit code 4; every other code 1. The table is defined once, in
  `rigpack_io::report::exit_of_code`, and read by the CLI, the end object of the module and `RigpackError.exitCode`.
- **Nothing at run time widens a gate.** The pack, the allowlists, the rules and the transport are compiled in or supplied
  by the caller as a transport that can only send a `SendFrame` the pump made from a gated frame.

### Read-back scope, verification read and verify pass (schema 0.3.29, ADR 0039)

Three optional declarations of the `readback` object, compile-time pack data like the rest of it. None of them widens the
compare, and the compare after every write stays mandatory and is never skipped. No file, environment variable, option,
binding or client adds, widens or switches off one of them, and no public driver, binding or shell option disables the
compare, the verification read or a marker.

- **Record-class scope.** A mask or a commit-rewritten range may name a record class, the key of a record in the pack's
  fields dictionary. Its offset counts from the start of the record, and it applies in every instance of that record in
  the image and nowhere else: the same relative offset outside an instance is still a difference. The loader refuses a
  class that is not a record of the pack, an entry that does not fit inside the record, and scoped entries that overlap
  within one instance.
- **Verification read.** A model may declare a read-path step of `read_allowlist` frames only, never a `write_set`
  entry, behind a read-only opt-in, and the image ranges it replaces. After the normal read-back the driver runs it on
  its own read-path session; its bytes replace the declared ranges of the read-back before the compare. Replaced ranges
  are compared exactly against the approved image: no mask, no rewritten range and no volatile range tolerates a byte
  there. A failed, short or interrupted verification read ends the write as a failed read-back, never as a success, and
  the read sends no frame other than its declared read-path frames.
- **Verify-pass marker.** A marker selects the pass of each instance of a record class, `normal` or `verification`: a
  declared field value per record instance (read in the approved image) or a declared list of record classes. An unmarked
  record takes the normal pass. The normal-read bytes of a record of the verification pass are replaced by the
  verification bytes, so every byte is compared exactly once, with no tolerance, and no marker value removes a record from
  the compare. The loader refuses a pack where a record that can be marked for the verification pass may lie outside the
  replaced ranges.

Every byte of the image is compared against the approved image in every combination of markers; the unit tests inject a
difference into a normal-pass record and into a verification-pass record and both are reported with the read-back
difference error. The write report keeps its schema and its tolerance entries (a scoped entry is one entry, its offset
relative to the record, its count over all instances).

## Writes never use defaults

The write path never builds from defaults, never merges a document into a template and never converts (ADR 0018). A
write sends the changed blocks of the image that the caller gives, compared with the full backup that was read first;
a default built from the spec, a merged template or a converted document is a file the caller makes beforehand and
reviews, never something the driver makes on its own. `rigpack-proto` and `rigpack-io` do not name
`build_from_defaults`, `merge_into_template` or `convert`; `tools/tests/test_no_defaults_on_write_path.py` fails when
they do.

## Tiers

| Tier | May send | Enabled by |
| --- | --- | --- |
| read | only the pack's `read_allowlist` | always |
| write | the pack's `write_set` and its `read_allowlist` (the backup read and the read-back) | CLI live flag (`--backup-dir` is an optional override of the default backup folder). MCP `--allow-write` (`--backup-dir` optional) and a plan token |
| deny | never | not enabled |

The MCP server is `--read-only` by default. A write tool refuses before any frame reaches the transport when a precondition is missing.

**MCP tiers (ADR 0021).** The read-only tier has the file tools, the lookup group (`lookup_key`, `lookup_search`, `lookup_command`, `lookup_version`, `lookup_link`), the ten document tools (`doc_channel_lists`, `doc_channels_get`, `doc_channels_set`, `doc_channels_delete`, `doc_channels_add`, `doc_channels_duplicate`, `doc_channels_move`, `doc_channels_set_many`, `doc_settings_get`, `doc_settings_set`), `radio_list_ports`, `radio_identify`, `radio_read`, `radio_read_diagnostic`, `radio_read_record`, `radio_files_list` and `radio_files_export`; every tool runs the CLI in process or calls its own glue, so it passes the same gates. The lookup and doc tools call the CLI's own glue and open no port: a doc tool returns the edited document as a value and writes no file, and `lookup_command` shows gate verdicts only through the read-only explain path. The tool table is fixed when the server starts and every input schema is closed. The write tier (`--allow-write`, with `--backup-dir DIR` as an optional override of the default backup folder) adds `radio_write_plan` and `radio_write`. A plan is a dry run: no port is opened and nothing is sent. A plan that passes gets a plan token: an opaque random value of at least 128 bits, kept in server memory only, never written to a file or a log, single use, valid for 600 seconds, at most 16 open at a time, and bound to the port, the radio, the sha256 of the planned bytes and every write option. `radio_write` checks in this order: the write tier is enabled; no other write is running (before the token is taken, so a busy server does not burn a token); the token is taken out of the table, so it is gone whether it is used, refused or expired; the planned file still has the sha256 of the plan. Only then does it run the live `write` on a private copy of the hashed bytes, with the server's own backup folder. The tools take no backup folder and no confirmation: the token is the confirmation. The MCP server takes no secret in 1.0: it refuses a read, write or restore whose identity has a required unlock slot, before any port opens (P63, see "The secret in the shells and the MCP refusal"). No environment variable, tool argument or client message adds a tool, changes a tier or selects a transport.

## The support report

The `report` subcommand (R13.12) writes one file that a user can send to the developer of a pack. A report of a radio
runs one read-only session through the public driver: the identity read when `--model` is not given, the image read
and, when the pack declares a list, the device-info read. It sends only frames of the read path, takes the port as
`read` does and takes the run's secret from the same sources. It adds no gate rule, no driver call and no write path.

The report is built from codes, offsets, lengths and the content of undecoded ranges that the pack has not seen. It has
no member for frame bytes, message texts, secrets, private device-info values or decoded values, and the schema allows
no other member; it never holds the lossless export. The exchange log and the list of unexplained frames come from the
lines of the debug capture of the run. The capture taps replace the host values and the secret of the run before they
write a line, on the declared and on an observed endpoint; they do not replace private device-info spans. These lines
stay in memory: the report keeps only the time, the direction and the length of a line, and the verdict of a send. An
undecoded range is listed as withheld when it overlaps a secret region or a secret field, also in a list, a sub-record,
a union case, a copy of a region or an image inside a container, and when the overlap cannot be told. The content of
every other unseen range is raw bytes that the pack does not know and can be personal data, so the command says on
stderr that the user is to check the report before sending it. The kit sends it nowhere. A private device-info entry is
named by its key only. A session that fails still writes the report, with the code and the reason of the error and the
list of the parts that are null; the messages on stderr and the summary on stdout hold none of these values either.

## Offline analysis of a capture

Offline analysis of a capture (`capture decode` and `capture import`) is not a radio session. It reads a file, drives the pack's read machine on the captured answers only to learn which frames it plans, and compares those frames with the captured ones. It opens no port, uses no transport, creates no gated frame or gated vendor request, and sends nothing, so it does not count as a second session loop: every radio session still runs on the one session core of `rigpack_io::run_session`. A unit test reads the source of the import module and fails if it names a transport type or trait, a gated frame or vendor request constructor, the gate check or `run_session`.

## Event subscriptions (schema 0.3.32, capabilities P58 and P59, ADR 0040)

A pack may declare, per event, a subscribe and a cancel frame. They are ordinary gated frames of the read path behind
one **subscription opt-in** per protocol: a `read_allowlist` entry on such a layout loads only when it names an opt-in
that is declared for the read path only, the same opt-in on every such entry, and that opt-in guards no other
`read_allowlist` entry and no `vendor_control` entry. A `write_set` entry on such a layout is refused. The gate refuses
the frames as opt-in disabled unless the session turns the opt-in on, on the write path even when it asks, and a `deny`
entry still wins. Turning the opt-in on changes no decision for any other frame.

- **Only read runs subscribe.** The session core turns the opt-in on only for the sessions of a driver read run that use
  the pack's own session (an image read in any transport, the diagnostic and the record side reads), and only when the
  protocol declares subscriptions. Identify and its probe, write-path sessions and the backup and read-back sessions of
  a write or restore run never turn it on and never send a subscribe or cancel frame, so the read-back compare is
  exactly as without subscriptions. No caller, binding, CLI flag, MCP client, configuration or environment variable can
  turn the opt-in on or off.
- **Subscribe after open.** Right after the machine's mode became entered, and before the machine's next frame, the
  session sends one subscribe frame per declared subscription, in declaration order, each through its gate and waiting
  for its answer with the framing and timeout of its subscribe step. A machine without a mode sends none.
- **Cancel before leave.** Before the machine's own leave frame, the session sends one cancel frame for every subscribe
  frame it sent, in declaration order; also after a failure, an interrupt or a disconnect (the leave rule above). Each
  frame is sent at most once and never retried, and the driver never reopens or reconnects to send it. A machine that
  has already sent its own leave frame gets no cancel frames.
- **A failed frame is a warning.** A subscribe or cancel frame that the radio leaves unanswered or refuses, that the link
  fails to send or that the gate refuses adds an entry to `subscription_warnings` of the read report or the driver error
  (machine results schema 0.1.22; no frame bytes, present only when not empty). The run keeps its result and its code,
  and goes on with the next frame; the cancel frame of a subscription whose subscribe failed is still sent.
- **Events stay information only** (ADR 0037, ADR 0040). Event frames are collected as before; no gate decision, verdict, write
  precondition, compare, error code or exit code depends on them. The body of an event that declares one (schema 0.3.32)
  is decoded only when a report or an output is built (machine results schema 0.1.24, P61): the protocol crate has a pure
  function of the definition and the frame, the pack hands out its definitions through `DriverPack::event_defs`, and
  only the report layer of `rigpack-io`, the CLI and the wasm end values call it. The driver, the gate, the write policy,
  the machines and the session core never read a decoded value or the definitions (a source scan test pins this), and no
  option, argument or binding call supplies definitions. Nothing here skips a step.

## Bluetooth slices (schema 0.3.28, capability P53, ADR 0037)

A GATT link is a packet transport, and the gate stays the only way to a value on it. `GattTransport::send` takes only a
`GatedFrame`. It writes the frame as consecutive slices of at most the negotiated MTU minus 3 bytes: the bytes of the slices
joined are the bytes of the gated frame, and a slice carries only gated-frame bytes (nothing added, no fragment header, no
padding). The backend's write takes only a `GattValue`, which has no public constructor, so no public item sends raw bytes;
compile-fail doctests in `crates/rigpack-io/src/ble.rs` prove it. At open the transport refuses, before any write, a
backend that lacks the declared service or a characteristic or has an MTU below the declared minimum. Unsolicited events
that a pack declares are set aside on receive; they are never a permission and never change a gate.

The GATT entries of the driver (`identify_gatt`, `read_gatt`, `write_gatt`) keep the one session core, the gate and the
rule order of the USB packet entries. A GATT write keeps the dry-run default (it opens nothing), the live flag, the
existing backup folder, the full backup saved before the write, the identity checks (model, image size, firmware), the
image policy, the gated write, the reconnect through the same opener and the read-back compare. No caller supplies a
service, a characteristic or any other Bluetooth setting: only the pack's declared `ble` is used.

The GATT step cores of `driver::step` (`identify_gatt`, `read_gatt_with`, `write_gatt_variant` and their
`_interruptible` forms) are the same flows for a pump outside the driver: the same gates, gate paths and rule order as the
packet step cores. They differ only in the receive size of the open step, the fixed 514 bytes, and they end with `pack`
before any open step for a pack without `ble`. The wasm `Session` uses them for a pack that declares `ble` without
`usb`; a frame still reaches the browser's transport only as the bytes of a send step.

The Web Bluetooth transport of rigpack-js (ADR 0038) writes only slices of a frame the pump issued: its `send` takes only a
`SendFrame`, writes its bytes to the declared write characteristic in order, in slices of at most the MTU minus 3 bytes,
and no other method writes to a characteristic. As on every JS transport, a frame is single use (see the JavaScript
section above). It refuses at open, before any write, a device that lacks the declared
layout.

The reports and driver errors of identify, read, write and restore list the events of the run (`events`). They are
information only (G3): no gate, verdict, write precondition, read-back comparison, model check, plan token, exit code or
result code reads them. Collecting them changes no frame and no deadline.

## Operator values (schema 0.3.27, capability P52)

A pack may declare **operator value slots**: a value the operator supplies for one write (an unsigned integer in a
declared range), and the field of a frame that a named `write_set` rule already admits. The mechanism is a refusal and a
filling inside an admitted frame, never a permission:

- The loader (not the gate) proves that a slot never widens its rule: the rule's match layout holds the field, the rule
  does not pin the field with `equals`, the slot's range fits the field width and lies inside every range the rule puts on
  the field, and the slot's models are targets of the rule. No gate source and no gate rule changes.
- The driver checks the supplied values against the slots of the image's identity after the image-only checks and before
  the dry run returns or any line opens: `operator-value-missing`, `operator-value-invalid` (not a decimal unsigned
  integer, or outside the range) and `operator-value-unknown` (exit code 2). After the model decision it checks them again
  against the identity the write session runs under, before the backup is saved and before any write-path frame.
- The pack's write machine fills the checked value into the declared field and recomputes the frame's declared checksum.
  The filled frame passes the unchanged write-path gate like any other; a value outside the rule's range is refused by the
  gate as before.
- Operator values never enter a gate rule, an allowlist, a write set, an opt-in, the image policy or the approved image:
  the approved image, the stored payload and the read-back compare are the same with and without them.
- Nothing is remembered. There is no counter, no next value and no default taken from an earlier run, and no file,
  environment variable, configuration or MCP session state supplies a value. Every write takes its values only from that
  write's explicit option (CLI `--operator-value KEY=VALUE`, MCP write-plan `operator_values`, Python `operator_values`,
  wasm/JS `operatorValues`) and every restore only from that restore's explicit option (CLI `restore --operator-value
  KEY=VALUE`, MCP restore-plan `operator_values`, Python `restore(..., operator_values=...)`; wasm/JS have no restore).
  A counter across radios is the product's job, not the kit's.
- A restore takes the run's explicit values and checks them like a write: its write step runs the same check before any
  line opens (also in a dry run) and again after the model decision, so an identity with a required slot is refused with
  `operator-value-missing` when the restore carries no value. The restore forces the write kind and the secret guard
  off as before, and its restart probes and live-set sessions never use the values. An MCP restore token is bound to the
  planned values and `radio_restore` takes none. Nothing is remembered across runs: a second restore without values is
  refused again.
- The dry-run plan lists every slot of the identity with the supplied value or null; the written report lists the values
  used, and the stored plan records them.

## Live sessions

Log every session against a real radio here: date, radio, what was sent, outcome. rigpack itself has no live session yet.

## Credential frames and the per-run secret (schema 0.3.33, capability P60, ADR 0040 WP-A2)

- A credential frame is a new gate frame class. A `credential_allowlist` entry admits only the unlock or the re-lock frame
  of a declared unlock entry. It admits only in a gate that the run built after the caller supplied a secret, only on a
  path of that unlock entry, and only for a frame that matches its layout, framing and checksum. Without the secret the
  default refusal applies and no new refusal kind exists. Deny wins unless the entry is in the deny entry's `except`
  list. The ordinary entries, the opt-ins and the session decide exactly as before.
- The only way to a gate that admits credential frames is the driver's per-run secret input. No public function takes
  rules, entries or a marker from a caller, a binding, a configuration or an MCP client, and no shell builds such a gate.
- The secret is a kit value. Its Debug output is a fixed placeholder, it has no Display and no serialisation, its bytes are
  overwritten when it is dropped, and it is never part of a report, an error, a finding, a backup, a stored plan or a
  gate. The pack builds the unlock frame without it; the kit fills the declared field and recomputes the checksum.
- A run needs the secret before anything opens: a required slot of an unlock entry that applies to the identity and no
  secret ends it with `secret-missing`; a wrong encoding or a length outside the range ends it with `secret-invalid`. Both
  name the slot and the declared range, never the value or its length. A secret for an identity with no applicable unlock
  entry is dropped at once.
- Every session on a declared path starts with one unlock exchange before the first frame of the pack's machine. A refused,
  missing or late answer, or a dropped link, ends the run with `unlock-refused` (exit 4); the unlock is never retried,
  repeated or resent after a reconnect, and nothing else of that session reaches the transport. An entry with a re-lock
  sends one re-lock frame before the leave frame, after success, failure or interrupt (not after a disconnect); a refused
  re-lock ends the run with `relock-failed` (exit 1). Either the write was done, verified and kept, or, when the re-lock
  failed before any write session opened, nothing more was written. In both cases the radio may be left unlocked.
- In a read session that both unlocks and subscribes (ADR 0040 WP-E2, capability P59) the frames nest: unlock, subscribe,
  data, cancel, re-lock, leave. The unlock comes before every subscribe frame, because the machine and so its subscribe
  frames start only after an accepted unlock. Every cancel frame, an ordinary read frame, comes before the re-lock, so it
  reaches a radio that is still unlocked. The re-lock comes before the leave frame, after success, a failure and an
  interrupt, and never after a disconnect. No frame is admitted that was not admitted before: the subscription opt-in
  stays read-only, and the marked gate admits nothing but the declared credential entries.
- A frame that sets or changes a radio's secret matches no rule and is refused with and without the secret.

## Secret redaction in every output (transcript schema 0.1.5, capability P62, ADR 0040 WP-A3)

The secret of a run is written nowhere: not in a wire log, a debug capture, a recorded transcript, a capture export, an
error, a `Debug` output, a report, a finding, the event list, a backup file or a dry-run plan, and a second run never has
it. The invariant holds by construction, not by search:

- The gate's admitted unlock frame carries the byte ranges of the secret: the declared field over its full width (the
  padding included, so the secret's length does not show) and every checksum byte that the layouts compute over it. The
  ranges come from the dictionary's layouts, never from the value, so the gate still never sees the secret and no
  admission decision changes. The bytes that reach the transport are unchanged. A re-lock frame and every other frame
  carry no range. The `Debug` output of an unlock frame shows `<secret>` in place of those ranges.
- Every tap (recorder, debug capture, wire log) and the fake transports redact from the frame's ranges, so none of them
  holds the secret. In byte outputs the ranges are overwritten with the placeholder byte `0x2a` and a recorder or a wire
  log records each as a redaction of the kind `secret`, keyed by the secret slot. The frame keeps its length, its path and
  its credential entry id, so the output still shows that an unlock frame was sent. A replay leaves the ranges as
  placeholder bytes: restoring host values needs no value for them. Text outputs show the fixed text `<secret>`; the per-run
  secret value has the `Debug` text `SecretValue(<secret>)`.
- No driver error holds the secret or its length: `secret-missing` and `secret-invalid` name only the slot key, the
  declared range and the encoding. The driver holds the secret for one run and gives it up when the run ends; a later run
  without a new secret ends with `secret-missing` before any frame is sent.
- A radio that echoes the secret in its own answer is covered by a scan of the received bytes. While a read or write run
  holds an admitted secret, every tap (recorder, debug capture, wire log) searches the received bytes for two forms of
  the secret: first the padded form (the encoded secret padded to the declared field width with the declared pad byte,
  zero when none is declared), then each remaining occurrence of the plain encoded form. Each match is overwritten with
  the placeholder byte `0x2a` before the tap's sink sees it, and a recorder or a wire log records it as a redaction of the
  kind `secret`, keyed by the slot, with the received event's index, offset and size. Event boundaries, lengths, order and
  times stay as received. The scan sees across chunks: each tap keeps back the last (longest form length - 1) received
  bytes of the run from its sink, so that an echo that the transport splits over two or more consecutive chunks is found.
  A match that spans events is recorded once per event it touches. The held events reach the sink at the next received
  bytes, at the next sent frame (which also starts a new window: two chunks with a sent frame between them are not joined)
  or when the run ends; a timeout, a control or a disconnect that arrives while bytes are held waits behind them, so the
  order stays. At the end of the run, and when a tap's output is taken or the tap is dropped, every held event is given
  to the sink: a tail that holds no full match goes out unchanged. The session core and the protocol machine get the real
  bytes of every chunk, unchanged and in the same call, so the unlock answer is judged as without the scan. Outside a run
  that holds a secret (a run without a secret, a secret dropped because no unlock entry applies, identify, restore, the
  time after the run) the bytes pass unchanged and no `secret` redaction is made for received bytes; a tap keeps no copy
  of the secret after the run. The scan reports nothing of what it found: only the redaction record shows that a
  redaction was made. Limit: a checksum that the radio computes over the echoed bytes is kept, and a short secret also
  redacts equal, unrelated bytes.

## The secret in the shells and the MCP refusal (capability P63, ADR 0040 WP-A4)

The per-run secret reaches a run only through an explicit input of that run, in each shell:

- **CLI.** `read` and `write` take one source that the caller names in the run: `--secret-prompt` (one line from the
  terminal, not echoed; the prompt on the diagnostics stream names the unlock slot when known, never a value),
  `--secret-stdin` (standard input to its end, one trailing line end removed) or `--secret-env NAME` (only the variable
  `NAME`). There is no option that takes the value, no default variable, no file and no configuration: `--secret VALUE`
  and `--secret=VALUE` are a usage error whose text does not repeat the value. A run without a source reads neither
  standard input nor any variable and does not prompt. Two sources, a missing or unset or non-Unicode variable, an empty
  secret and a prompt without a terminal are usage errors before any port opens or any file is written; a usage error
  names the option and the variable name, never the value. No other subcommand has the options.
- **Python.** `read` and `write` take `secret` (a `str`, handed to the run in process and never put into the command-line
  arguments) or `secret_env` (the name of a variable, passed as `--secret-env NAME`), not both; Python never prompts and
  never reads standard input for a secret. Anything but a `str` is the binding's request error before anything runs.
- **wasm and JavaScript.** `read` and `write` take the option `secret` (a string) for this run only and hand it to the
  session core, which checks it before anything opens and behaves like the native driver with the same secret; any other
  value is a request error before a session starts. The core holds it for that run only and never puts it into a step,
  an event, an end value, an error or a gate rule.
- **No gate widens.** A gate that admits credential frames is built only by the kit's per-run secret path, inside a run
  that a caller gave a secret. No argument, option, variable or configuration supplies a rule, an entry or the gate
  marker, and a frame that sets or changes a secret is refused with and without a secret in every shell.
- **MCP takes no secret in 1.0.** No tool has a secret argument and every input schema stays closed; the server never
  passes a secret option, never prompts and never reads its standard input or a variable for a secret. `radio_read`,
  `radio_write_plan`, `radio_write`, `radio_restore_plan` and `radio_restore` are refused when a required unlock slot
  applies to the identity the run knows before it opens (the given radio and model of a read, the image's identity of a
  write or restore), before any port opens, any frame is sent, any backup is saved or any plan token is issued. The error
  says that the MCP server takes no secret and that the CLI, Python or JS can run the unlock, and names the radio, the
  model and the slot, never a value. Tools that never unlock are unchanged. A read gets its identity from the model code
  only, with no firmware, so an unlock entry scoped to a firmware never applies to a read in any shell.

## The UI write workflow (ADR 0044, R15)

The advanced shell of `rigpack-ui` has the one write panel of the kit. The core stays the only authority: the panel holds no safety rule, passes values to the `write` function of rigpack-js and shows what the core answers. Every check that matters (identity, size, firmware, model status, folder, plan digest, secret) is the core's. Only the advanced shell has the control, and only when the host's API object has `write`. The App, the read panel and the simplified shell have no write control. Exactly one module of the package (`src/logic/write.ts`) calls `write`. There is no restore, live get or live set in the UI.

**The order of the flow.** (1) A dry run: `write` without the live flag and without `expectedPlan`, with the image built from the working document, the chosen radio entry and the transport of the Platform. It opens no link, sends no frame and stores no file. (2) The plan view shows what the core returned: identity, image size, the planned sessions with their block counts in the core's order, the missing live preconditions, the model status, the secret views and the secret-change flag. A plan without a `plan_digest` offers no live run. (3) The user types the model name of the shown plan; the live control stays disabled until the text is exactly equal. (4) The live run builds the image again from the working document, reads the options from the current state and passes `expectedPlan` with the `plan_digest` of the confirmed plan. The core ends with `plan-differs` before any line opens when its own plan has another digest. The UI does not compare digests in place of that check.

**Single use.** The typed confirmation and the plan are used up when the live run starts, in every end state. A live start without a valid confirmation makes no `write` call, also when it is requested past the disabled control. A second plan never inherits a confirmation. The confirmation is stored nowhere.

**Changes that drop the plan.** An edit, undo or redo of the document, another file opened or the file closed, a changed write option, another backup folder, a secret given where the dry run had none (or taken out again after it was given), and another radio entry remove the plan view, clear the typed text and return the panel to idle. Changing the document back does not bring the old plan back. The plan digest covers the image and the write options. It does not cover the backup folder, the port or the per-run secret, so for those three the UI drops the plan itself and makes no live call; the core's `plan-differs` covers a changed document or option that the UI missed. Both ways send zero frames. The live run uses the transport that the plan was made for; a transport is asked for again only by a new dry run.

**One run at a time, no retry.** One session object has at most one write run. A second start (also in the same turn, or past a disabled control) makes no further call. While a run is active the controls of the panel and the read and identify controls of the same shell are locked, and while a read or identify runs the write controls are locked. A change of the view or of the document does not end, change or unlock a run. A failed run is not repeated: there is no retry control and no timer that starts a run, and the only way on is a new dry run.

**The backup folder.** The user chooses the folder through the Platform (`requestBackup`), or the Platform's own `backup` option is used. The option reaches `write` unchanged. The UI makes no usability check that stops a call: a live run without a usable folder ends with `backup-dir-missing` from the core, with zero opens and zero frames. After a disconnect or a read-back difference the core does not name the stored backup file, so the panel says that the backup was stored before the write and names the backup folder. A backup path in the core's message or result is shown as the core gives it.

**Failures.** Every failure shows the driver code, the core's text, whether the radio may have changed and what is known of the backup. The radio is shown as not changed for the codes that the driver raises only before the first write-path frame (`plan-differs`, `backup-dir-missing`, `backup-io`, `backup-exists-different`, `model-mismatch`, `size-mismatch`, `firmware-mismatch`, `variant-confirmation-required`, `policy-refused`, `secret-missing`, `secret-invalid`, `secret-differs`), as changed for `readback-mismatch`, and as unknown for `write-disconnected`, `send-after-disconnect`, `io`, `gate-refused` and every code that is not in the table. The UI never guesses and never hides a code.

**The per-run secret.** The secret is a masked field without autofill. Its value goes only into the `secret` option of one `write` call, in the dry run and in the live run; an empty field passes no `secret` key. The field and every reference to the value are cleared when a run starts and when the user leaves the panel, so a live run of a plan whose dry run had a secret asks for it again, and without it the core answers `secret-missing`. The value is in no page text, state, edit log, plan view, progress text, error, storage or later call. The panel adds no value and no length of a value to `secret-missing`, `secret-invalid` or `secret-differs`; it shows the core's text.

**A change of secret bytes.** Allowing a change of secret bytes is off by default and has its own control and its own typed text, `change secret`, apart from the model name. With the control set, the live control stays disabled until both texts are typed, and one text never stands for the other. Both calls of the run carry `allowSecretChange`. The flag is off again after every run and is stored nowhere.

**Options the kit panel never passes.** The panel has no control for `confirmVariant`, `allowUnverified` or `clone`, for the operator values, the host name, the adapter address or the all-blocks option, and no `write` call of the panel carries one of these keys. An image that needs one of them is refused by the core and the panel shows the code.
