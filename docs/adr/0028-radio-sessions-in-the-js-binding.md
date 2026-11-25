# 0028. Radio sessions in the JS binding

**Status:** accepted (owner, 2026-11-25)
**Date:** 2026-11-25

## Context

The JS package (`rigpack-js`) has the file API only. `rigpack-wasm` (ADR 0025) exports no radio access. A JS product that wants to identify, read or write a radio needs a session, and the rules at stake are these:

- AGENTS.md: "Every radio session runs on the one public loop `rigpack_io::run_session`. There is no second loop."
- `docs/SAFETY.md` invariant 1: a frame reaches a transport only as a value that the gate created.
- ADR 0013 (USB transport): transports take only gated values, and no public API takes raw bytes to send.

The facts of the current code:

- `run_session` is synchronous. It owns the loop: it asks the machine for the next step, sends a gated frame, waits for bytes and feeds them back.
- `StreamTransport` has `send(GatedFrame)`, a blocking `recv(deadline)`, `now()` and `apply(Control)`.
- `serialport` is a non-optional dependency of `rigpack-io`, so the crate does not build for `wasm32`. Only the USB part sits behind a feature (`usb`).
- The driver in `rigpack-io` holds the write rules: model, image-size and firmware checks, the backup, the image policy, the write and the read-back.
- jayt drives wasm machines from a TypeScript loop over async transports.
- Browser and Node I/O is async only (WebSerial, WebUSB, `fs.promises`, directory handles). A blocking `recv` cannot be implemented over them.

So the question is how JS reaches a radio without a second session loop and without a byte path that skips the gate.

## Decision drivers

- One loop, one gate, one place for the driver rules (invariants 1 to 7, AGENTS.md).
- JS must not be able to send bytes that the gate did not create.
- The browser and Node I/O is async. The core must not block.
- The CLI, MCP and Python paths must not change their behaviour.
- Backup rules (invariants 4 and 5, ADR 0022) must hold in a browser too.
- The tests reuse the fake radios of `conformance/`, with no second copy of the harness.
- Small first step: reading is safe to deliver before writing.

## Considered options

### Option 1: one step-driven session core

A sans-IO core in `rigpack-io` takes events and emits steps.

- **Event inputs:** received bytes, elapsed time (a tick with the pump's clock), disconnect, and the pump's confirmations (backup stored and flushed, control applied).
- **Step outputs:** a gated frame to send, a wait with a deadline, a control to apply, progress, a backup to store, and a final outcome (done or an error with offset and region).
- **Native pump:** `run_session` becomes a thin blocking loop over the core. It feeds `recv` results and `now()` in, and sends the emitted frames.
- **JS pump:** `rigpack-wasm` exposes the same core. A small async JS loop feeds events and hands the bytes of each emitted gated frame to the transport.
- **Driver as a step machine:** backup, identity, size and firmware checks, image policy, write and read-back run as states of the core, not as blocking calls.
- **Feature split:** `rigpack-io` puts `serialport` behind a default feature `serial`, next to the existing `usb` feature. The core and the driver build for `wasm32` without it.

Points:

- (a) Safety paths: `crates/rigpack-io/src/driver*` is rewritten as a step machine (an opus order). The gate and the write policy do not change. Invariants 1 to 7 keep their substance. Only the one-loop rule's wording moves from "`run_session`" to "the one session core, with `run_session` as its native pump". That restatement needs the owner's approval in this repository.
- (b) Backup storage: in Node, the folder the user names, else the product's default backup folder by the ADR 0022 rules. In a browser, a directory handle the user picked and granted. See the Decision.
- (c) Live flag and backup: the live flag is an explicit argument of the write call. The core emits the backup as an output and sends no write frame until the pump confirms it was stored and flushed.
- (d) Tests: vitest runs the JS pump against the conformance fake radios, exposed from `rigpack-conformance` through a test-only build of the test product's wasm crate. Native tests stay as they are.
- (e) Existing paths: the CLI, MCP and Python paths keep calling `run_session` and `Driver` with unchanged public signatures and behaviour. Their existing tests are the regression net.

### Option 2: jayt's approach, a TypeScript loop over wasm machines

wasm exposes machine classes (`start`, `feed`, `tick`, `disconnected`). The gate lives in wasm. TypeScript runs the loop, the timeouts and the transport. Write-path machines are exposed only on a transport that declares itself simulated.

In plain words: this is a second session loop outside Rust.

Points:

- (a) Safety paths: the Rust driver stays as it is, but its rules would have to be repeated or dropped in TypeScript. The AGENTS.md one-loop rule would have to change in substance. SAFETY.md invariants 4 (usable backup folder), 5 (backup first), 6 (refusal on mismatch) and 7 (read back and compare) would run in TypeScript or not at all. Invariant 1 would rest on the wasm gate and on a JS loop that is trusted to send only what a machine emitted.
- (b) Backup storage: the JS loop would own it, so the ADR 0022 rules would exist a second time in TypeScript.
- (c) Live flag and backup: enforced by JS code outside Rust. No write machine is exposed for a real transport, so a live write from JS is not possible.
- (d) Tests: the loop is JS, so the loop's tests are JS tests with a JS copy of the transcript logic, or a second harness.
- (e) Existing paths: unchanged, since Rust is not touched. The two loops can drift apart.

### Option 3: read-only in JS first

Only identify and read are available from JS, through option 1 or option 2. No live write from JS until a later ADR.

Points:

- (a) Safety paths: none for the read path in the JS binding itself. The write rules are not reachable, so invariants 4 to 7 are not exercised from JS.
- (b) Backup storage: not needed for a read alone. A read that stores a backup follows (b) of the layered option.
- (c) Live flag and backup: there is no live write, so the flag is not offered.
- (d) Tests: the same as the layered option, for the read path only.
- (e) Existing paths: as the layered option.

Option 3 can be layered on option 1 or option 2. It is a delivery order, not a design of its own.

## Decision

Option 1 is chosen, with option 3 as its delivery order. Option 2 is rejected.

**Why option 1:**

- It keeps one loop. The driver rules and the gate stay in Rust, once, and JS and native run the same state machine.
- It keeps invariant 1: JS receives only bytes taken from gated-frame values created in wasm, consistent with ADR 0013. No JS or wasm export takes raw bytes to send. The transports in JS get only bytes from a gated frame that the core consumed.
- It leaves the CLI, MCP and Python paths untouched in behaviour.
- It makes the browser and Node I/O possible, because the core never blocks.

**Why not option 2:**

- It is a second session loop. The one-loop rule would have to be dropped or reworded in substance.
- It moves the driver rules (invariants 4 to 7) out of Rust into TypeScript, where they would be unchecked by the Rust tests and by the coverage floors, and it needs a second copy of the ADR 0022 backup rules.

**Delivery order:** identify and read come first. Live write from JS follows in a later order, only through the same driver step machine and with the backup rule below.

**Backup storage for JS sessions** (invariants 4 and 5, ADR 0022):

- Node: the folder the user names, else the product's default backup folder by the ADR 0022 rules, which are written once (no second copy of the per-OS rules in JS).
- Browser: only a folder the user picks and grants (a directory handle).
- OPFS, IndexedDB, the cache and a download are refused as backup targets. They are managed by the browser, the user does not choose where they are, they can be cleared without notice and a download is not a stored file. They work like a temporary directory, which invariant 4 forbids. A browser without directory access cannot write live.
- When no usable folder is available, a live write is refused before any frame is sent.
- The core emits the backup as an output and continues to any write frame only after the pump confirms that the backup was stored and flushed. A live write without a confirmed stored backup sends no write frame. A refused or failed store ends with the existing driver errors (for example backup-dir-missing) before any frame.
- The live flag stays an explicit argument of the JS write call. Dry run is the default.

**Tests and dependencies:**

- Node tier: vitest runs the JS pump against the conformance fake radios, exposed from `rigpack-conformance` through a test-only build of the test product's wasm crate, never released. The JS tests reuse `rigpack-conformance` through wasm and carry no copy of its helpers or transcript logic.
- Browser tier: playwright 1.64.1 with @vitest/browser-playwright 5.1.0, for WebSerial and WebUSB over fake-radio shims.
- Every refusal (no live flag, no backup folder, gate refusal, read-back difference) gets a test in both tiers.
- playwright 1.64.1 and @vitest/browser-playwright 5.1.0 are dependencies of later orders. They must pass the project's npm dependency policy then. This ADR adds no dependency and changes no package.json, Cargo.toml or lockfile.

## Consequences

- Good: one loop and one set of driver rules for native and JS. The gate stays the only way to create bytes. The existing paths keep their behaviour. Reading ships early and safely.
- Bad: the driver of `rigpack-io` is rewritten as a step machine, which is safety-path work with a regression risk. The async pump adds a second implementation of the pump (native and JS), although it holds no rules. A browser without directory access cannot write live.
- Follow-ups:
  - Accepting this ADR restates the one-loop rule in AGENTS.md and `docs/SAFETY.md` from "`run_session`" to "the one session core, with `run_session` as its native pump". That change needs the owner's approval in this repository.
  - Split `rigpack-io` with the `serial` default feature so the core and driver build for `wasm32`.
  - The implementing orders touch `crates/rigpack-io/src/driver*`, which are safety paths, so they are opus orders.
  - Later orders add playwright 1.64.1 and @vitest/browser-playwright 5.1.0 after the npm policy check.
  - The first JS radio order brings identify and read. Live write from JS is a later order.
