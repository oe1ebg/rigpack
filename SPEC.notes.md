# rigpack - spec notes

Decision log of the spec discovery. Append; do not rewrite history.

**Purpose (one sentence, what not how):** Lets a radio programming project add a radio family by supplying that radio's facts and its radio-specific code, and get lossless codeplug handling, safe radio transfer, a command line, AI tool access, libraries and a GUI without writing them again. (owner, 2026-11-10)
**Type:** software
**Phase:** 5 done: SPEC.md drafted and checked 2026-11-10 (readiness fixes: G4 wording, test product defined)

## Intake log
- [user] The Hytera product gets its own separate repo. jayt and the Hytera product stay private until they are ready, then both go public. Repository visibility is not a sharing issue.
- [user] Wants a new private repo for the common core, with spec discovery there.
- [user] Asks how much code can really be shared. A comms library sounds like an independent product. Does a mixture of comms library, MCP, CLI and UI have a benefit of its own? Avoiding code duplication is an advantage either way.
- [user] Product boundary: library + shell kit.
- [user] jayt is under heavy development: build the kit first, standalone, and switch jayt over to it later.
- [session] Feasibility analysis of jayt (at dc3404e) and an adversarial review of it:
  - The spec of a radio must stay compiled in; nothing loaded at run time may widen a gate (jayt `docs/SAFETY.md`).
  - Gate rules belong to each radio. Some protocols write a transformed (for example compressed) image, so a frame-level gate cannot see which image bytes change. Those radios need a policy on the image itself.
  - jayt's walker needs extensible field types, and regions and record sizes supplied at run time.
  - jayt's session I/O assumes `;`-terminated ASCII frames and baud-based timing. Its transport is serial only.
- [session] Public design references, facts only (both projects are GPLv3; no code, no transcribed tables):
  - CHIRP: memory layouts as a C-struct-like data language (integers, BCD, bits, char arrays, structs, unions, arrays, seek). Serial clone protocols (ident handshake, block read/write, ack, checksum) and live per-memory protocols. No frame allowlist, backup or read-back.
  - qdmr: radio-neutral config model plus per-radio codeplug code. Transports USB CDC serial, HID and DFU. Simple block read/write protocols. Read-modify-write over sections. No frame allowlist, backup or read-back.
- [session] Share measurement, see below.

## Share measurement (2026-11-10, jayt at dc3404e)
Method: line counts, radio-name density per file, module headers. An estimate, not a per-function review.

| jayt layer | Lines (incl. tests) | Shareable after generalisation (estimate) |
| --- | --- | --- |
| jayt-core | 40.1k (~7k tests) | ~8k: walker, documents, diff, yaml, dump, normalise, check framework, api plumbing, session framework, gate mechanism, spec loader |
| jayt-serial | 2.75k | ~2k: transport trait, driver, fake, transcript, capture |
| jayt-cli (incl. MCP) | 6.2k (~2k tests) | ~3k: command skeleton, MCP plumbing and gating, progress |
| jayt-py, jayt-wasm | 1.3k | ~1k glue |
| packages/jayt-js | 4.6k | ~3.5k: api, driver, errors, serial transports |
| packages/ui, apps/web | 4.8k | ~4k: radio list and some read options hard-coded |
| tools | 21.3k | ~4k: repo tooling, generic parts of spec_check and spec_docs |

Total: about 25k of about 81k lines (roughly 30%), mostly in the shells.

## Conflicts
| # | Side A (source) | Side B (source) | Resolution |
| --- | --- | --- | --- |
| C1 | Two separate products (user) | A shared CLI/MCP/UI shell makes them two builds of one app (analysis) | decided: library + shell kit; each product stays its own repo and build with its own packs, spec, gate rules, fixtures and branding (owner) |
| C2 | Extract only after a second real consumer works, so two protocol families shape the API (analysis) | Build the kit first, switch jayt over later (user) | decided: kit first, seeded from jayt; jayt's generic modules frozen; two synthetic packs of different protocol shapes stand in for the second family; the Hytera product uses the kit from its first line (owner, rounds 1-2) |
| C3 | Spec first, code second (jayt AGENTS.md) | A kit built before any consumer has no radio spec (user plan) | decided: the seed brings jayt's schemas; synthetic packs supply radio specs (owner, round 1) |

## Coverage ledger
| Area / item | Depends on | Status | Value or default | Source / who decides |
| --- | --- | --- | --- | --- |
| Purpose | C1 | decided | see Purpose line | owner |
| Product boundary | - | decided | library + shell kit, radios as packs | owner |
| Starting point | C2 | decided | seed from jayt's generic modules at a fixed commit, generalise in the kit | owner, round 1 |
| Validation packs | starting point | decided | two synthetic packs with made-up facts: block-clone serial radio, packet/USB radio | owner, round 1 |
| Drift during the transition | C2 | decided | jayt's generic modules frozen except bug fixes; each fix ported to the kit | owner, round 1 |
| Freeze enforcement | drift | decided | jayt AGENTS.md lists frozen paths; a tools/ci.sh check fails on a commit that touches them without a `Kit-Port:` trailer | owner, round 3 |
| First slice | starting point | decided | codec + documents, kit schemas, one synthetic pack, no radio I/O | owner, round 2 |
| Switchover | validation packs | decided | layer by layer (codec, comms, shells); each when jayt's conformance suite and tools/ci.sh pass with that layer from the kit, at a time the owner picks | owner, round 2 |
| Hytera product on the kit | - | decided | from its first line | owner, round 2 |
| Consumption | - | decided | Cargo git dependencies pinned to signed tags; npm from GitHub Packages; Python bindings built in each product; semver | owner, round 2 |
| Name and path | - | decided | rigpack (renamed from rigkit: npm `rigkit` and the `@rigkit` scope belong to an unrelated active project, and the name suggests rig control), sibling folder of jayt, local only | owner, 2026-11-10 |
| Seed commit | starting point | decided | jayt `main` after M6 merges; SHA recorded in SPEC.md and the seed commit | owner, round 3 |
| Stack, tooling, licence | - | decided | as jayt: Rust 2021, MIT OR Apache-2.0, uv, just, pre-commit, pnpm | owner, round 3 |
| Schemas | - | decided | kit owns the schemas; radio dictionaries stay in the products | owner, round 3 |
| Oracles | - | decided | the kit has none and references none; both products' deny lists run in its hooks | owner, round 3 |
| Safety invariants | - | decided | the kit enforces them; packs supply the rules | owner, round 3 |
| Visibility | - | decided | private now, public with jayt and the Hytera product | owner |
| Python reference gate twin | - | decided | yes: Python reference gate in tools/ plus a fixed-seed differential corpus (R9, K2) | owner, 2026-11-22 |
| USB crate and browser USB | - | decided | nusb behind an off-by-default `usb` feature; WebUSB in K3 (ADR 0013) | owner, 2026-11-22 |

## Rounds
- Round 1: seed, two synthetic packs, freeze. Settled C2 and C3.
- Round 2: first slice codec + documents; layer-by-layer switchover; Hytera on the kit from the start; git tags.
- Round 3: name rigpack; freeze by list and CI check; seed after M6 merges; defaults confirmed. Frontier empty at spec level.
- After round 3: name check. rigkit is taken on npm and collides with an active developer tool. Owner chose rigpack (free on crates.io, PyPI and npm, checked 2026-11-10).
- jayt M6 PRs merged (owner, 2026-11-10). Seed candidate: jayt origin/main 072034e, to be confirmed at the start of K1.
- jayt main was rewritten after the merges (re-signed). 072034e is no longer on main. Seed candidate: jayt main 645c729 (2026-11-10). rigpack's dependabot.yml and CI job timeouts synced with jayt main.
- ADRs 0001-0007 accepted by the owner (2026-11-10). K0 complete.
- "Hytera product" is a placeholder. Replace it with the real project name everywhere once development of that project starts (owner, 2026-11-10).
- Both radio families' oracles guide rigpack's design and local checks; they stay hidden and are never referenced. rigpack must cover the functionality of both radios without an implementation for either (owner, 2026-11-10). Applied as ADR 0009, G6, R19 capability matrix, R20 secrets, R21 table edits, the oracle check per milestone, AGENTS.md data policy. Replaces the round-3 default "the kit has no oracle".
- ADRs 0008 and 0009 accepted by the owner (2026-11-10).
- K1 oracle check of the capability matrix (coordinator, 2026-11-10): both oracles reviewed for codec mechanisms. 5 rows added (F21 compressed raw blocks in documents, F22 detection status, P14 maintenance-mode identity, P15 reconnect, P16 closing command), F18 widened. Non-goal added: no firmware update. Part 1 had dropped the b64z helpers that jayt needs: restored in part 2.
- K1 built (2026-11-11): rigpack-spec, rigpack-codec, toyclone pack, fixtures, spec check. 15 capability rows covered (F1, F2, F6-F12, F15-F17, F20-F22). Kit schemas at 0.1.1 (additive). Known limitations: enum and range checks skip `count_from` fields; undecoded ranges by field match only direct record fields; a bad container checksum is reported before the round-trip rule.
- Review of PR 1 (coordinator, 2026-11-22): still the right base. jayt made 152 commits after the seed `645c729` without a freeze. The codec core did not change; `spec.rs` and the schemas did (`docs/SEED.md` "Drift since the seed"). Capability rows F23 (volatile ranges) and P17 (operator hints) added. Coverage hang found: `tools/install_dev_tools.py --llvm-env` skipped the LLVM lookup whenever rustup was on PATH, even with a Homebrew rustc active; fixed, and `cargo llvm-cov` gets no stdin.
- Seed and freeze per layer (owner, 2026-11-22): option C of three (freeze all now, freeze at S1, per layer). ADR 0010, R2, R18, plan rows. Supersedes the seed and freeze parts of ADR 0004.
- Commits signed by the factory's automation identity are accepted; factory runs push and open PRs after the owner approved their specification; the owner merges (owner, 2026-11-22). ADR 0011, SPEC Constraints and Build handoff, AGENTS.md.
- ADRs 0010 and 0011 accepted by the owner (2026-11-22).
- F23 ported (2026-11-22): region `volatile` byte ranges, fields schema 0.1.2 (additive; 0.1.0 and 0.1.1 dictionaries stay valid). `rigpack-spec` refuses empty, zero-size, out-of-region, unordered and overlapping ranges at load. `rigpack-codec` gives `volatile_spans` for the K2 read-back compare (R10), which is not built here. Decisions: range offsets are relative to the region; touching ranges are allowed; a variable-size region (size 0) cannot carry volatile ranges. toyclone has one made-up range in the spare region of layout a; fixtures are unchanged.
- Detect and check-report schemas ported (2026-11-22): `detect.schema.json` and `check_report.schema.json` 0.1.0 describe what `rigpack-codec` returns; the check report gains `ok` (no error finding; no strict mode yet). Left out: `image_state` and `sd_kind` (radio-specific, general form is `attributes`), the CLI line shapes with `file` (R13, K3), absent-keys-as-null and strict-mode `ok` (R12, K3). Optional detect keys stay absent when they do not apply. Conformance sidecars are expected-value subsets and are not validated against the detect schema.
- Q1 decided by the owner (2026-11-22): the kit keeps a Python reference gate twin in `tools/` with a fixed-seed differential corpus. Applied in SPEC Q1 (closed), R9 (acceptance) and the K2 plan row.
- K2 ADRs 0012 (gate matcher model and image-level write policy) and 0013 (USB transport) proposed (2026-11-22). Both oracles consulted in generic words; Q2 points at ADR 0013 and stays open.
- ADRs 0012 and 0013 accepted by the owner (2026-11-22), including run-time narrowing of the gate and the nusb dependency. Q2 closed.
- K2 part 1 (2026-11-22): comms layer seeded from jayt `ab883f2` (five files, no history, jayt tree read only; `docs/SEED.md`). New crate `rigpack-proto`: `Machine` trait, three framers, block-clone and live-memory machines, closed failure reasons. Kit schema `protocol.schema.json` 0.1.0 leaves the gate entries (`read_allowlist`, `write_set`, `deny`, opt-ins) out on purpose: the gate change adds them with a version bump, and a `protocol.json` that carries them is refused until then. `Send` carries plain frame bytes; only the gate (next change) may make transport values. Decision: `Pack::machines()` (ADR 0008) is deferred to the gate change, because it would make `rigpack-codec` depend on `rigpack-proto`; toyclone exposes its machines through public constructors (`proto::clone_read`, `clone_write`, `live_get`, `live_set`). No new ADR, no new dependency, no safety path touched. Catch-up and freeze of the comms layer wait for the gate seed. Capability rows P1 and P2 covered.
- K2 part 2 (2026-11-22): the gate, the image-level write policy, the Python reference twin and the differential corpus (ADR 0012). `protocol.schema.json` 0.2.0 (additive) adds `frame_layouts`, `read_allowlist`, `write_set`, `deny`, `opt_ins` and `image_policy`; the schema checks the shape and the loaders (`tools/spec_check.py` through `tools/protocol_gate.py`, and `rigpack-proto`) check kinds, predicates, references, the portable regex subset and the policy ranges, naming the entry id. New modules `rigpack_proto::gate` and `rigpack_proto::write_policy` (safety paths); `BlockClone::write` takes only an `ApprovedImage` and stops at a backup block that differs from the approved backup. `regex` (already a workspace dependency of `rigpack-spec`) is now also a dependency of `rigpack-proto`. Decisions taken as the specification proposed them, for the owner to confirm: the gate coverage measure is 100 % lines plus 100 % stable LLVM regions (`cargo llvm-cov report --json`, read by `tools/check_coverage.py`), not nightly branch coverage; refinements and resolvers reach the gate only through a pack type with associated constants (`GatePack`: `PROTOCOL` is a compile-time `&'static str`); on the write path `write_set` is tried before `read_allowlist`, each in dictionary order, and the first admitting entry is named. Further choices: deny entries ignore session bounds (a bound never lifts a deny); the refusal order is deny, then the first entry that matched but whose opt-in is closed or whose bound failed, then `NotAdmitted`; static preserved parts may not overlap writable ranges, so they document radio-owned bytes and name the region of a refusal; a resolver range that leaves the image refuses the image. Generic shells (`Gate<P>`, `ImagePolicy<P>`) hold no branch, because llvm-cov counts a generic function by its best instantiation. Capability rows P11 and P16 covered, P18 and P19 added.
- K2 part 3 (2026-11-22): new crate `rigpack-io` (transports, seeded from six jayt-serial files, `docs/SEED.md`): a byte-stream and a packet trait (ADR 0013), every send takes a `GatedFrame`, typed `Control`, a serial transport over `serialport =4.10.1` (no default features), stream and packet fakes with a virtual clock and error injection, transcripts (kit schema `transcript.schema.json` 0.1.0) and a gate-aware debug capture; capability row P12 covered. Decisions for the owner to confirm: `serialport` is MPL-2.0, so `deny.toml` gets a per-crate exception for it only (not jayt's global allow); modem lines and the read timeout are `Control` variants of rigpack-io, not rigpack-proto actions (planned with the driver); the packet trait also has `now()` (a recorder or capture needs the clock); a stream receive returns `Timeout` (never an empty read) when nothing arrives, and the serial receive returns once the line has been quiet for the read timeout after bytes arrived; the recorded toyclone `tick` lies 1 ms (6 ms after a partial answer) past the machine's deadline, so the integration harness checks the machine's tick deadline is at most that recorded value. `src/driver` waits for the next run.
- K2 part 4 (2026-11-22): the driver of `rigpack-io` (`crates/rigpack-io/src/driver/`, a safety path; ADR 0014 proposed): the pack-facing trait `rigpack_proto::DriverPack: GatePack` (identity, read and write machine factories, the write factory only over an `ApprovedImage`, gate session, regions), implemented by toyclone in `packs/toyclone/src/driver.rs`; the rule order image checks, dry run (default), live preconditions, backup read, model/firmware/size checks, backup and sidecar saved and flushed, image policy, gated write session with the `SaveBackup` digest check and no retry after a disconnect, bounded reconnect through an `Opener` on an injected `Clock`, read-back without the volatile spans; stable error codes (`DriverError::code`). Also a sans-IO toyclone fake radio, `FakeOpener` and `SerialOpener`, the driver scenarios `conformance/toyclone/driver/` (one transcript per opened line), both test tiers and the floor group `driver` (100 % lines and regions). `rigpack-io` gains `rigpack-codec` (volatile spans, SHA-256); `sha2` is a dev-dependency for an independent digest; no new third-party package. Choices for the owner to confirm: the driver opens one line per session (backup, write, read-back) and always reconnects before the read-back, the first attempt after one delay; the pack id of the backup file name is a `Driver::new` argument, because the trait has no id; the size check compares both the backup's length and its identity's size with the image's size (toyclone has one block plan, so a layout-b radio gives a 1734-byte backup and `size-mismatch`); the block-clone machine already ends with `unexpected-answer` when the radio changes between the two reads, so `backup-digest` is shown with the toyclone test variant `TcTamperedBackup` (feature `testkit`), and a narrowing session with `TcNarrowRead`. Capability rows P9, P10 covered, F23 covered through the read-back, P15 partial (stream reconnect; packet re-enumeration with USB and toypacket).
- K2 part 4 fix (2026-11-22): on a transport disconnect the driver ends the session itself and never hands another frame to that link, whatever the machine answers: `machine.disconnected()` is asked once for the failure, any `Send` in its answer is dropped; the write path ends with `write-disconnected`, a read path (backup, read-back) whose machine answers with frames ends with the new code `send-after-disconnect`. Tested with the toyclone `testkit` variant `TcSendAfterDisconnect` in both tiers; the new variant needs `crates/rigpack-io/src/error.rs` and the test pack lives in `packs/toyclone/src/driver.rs` next to the other variants.
- K2 part 5 (2026-11-22): the USB packet transport of `rigpack-io` behind the off-by-default `usb` feature (`nusb =0.2.9`, ADR 0013): `UsbPacketTransport`, `UsbOpener` (the new `PacketOpener` trait: discovery by vendor and product id, ambiguous match refused, bounded re-find on the injected `Clock`), the `UsbAdapter` trait (the kit holds no bridge-chip adapter), a backend trait with `nusb_backend.rs` as the only forwarding file and a fake backend for the tests; `protocol.schema.json` 0.3.0 adds the optional `usb` object (`UsbSettings` in `rigpack-proto`), so every 0.2.0 protocol dictionary moves to 0.3.0; coverage floor `usb` at 90 percent of lines; P13 covered, P4 and P15 partial.
