# 0023. Identify through the driver

**Status:** accepted (owner, 2026-11-25)
**Date:** 2026-11-25

## Context

The CLI subcommand `identify` and the MCP tool `radio_identify` were stubs: the driver had no way to ask a radio who it
is without reading its whole image (ADR 0020, ADR 0021). The only read-only exchange that needs no model is the probe of
the serial rate search, which the driver runs behind the read-path gate of the empty session (no opt-in, no target, no
bounds). A pack knows how its radio announces itself, so the exchange is a machine of the pack, and the rules around it
(the gate, the session loop) are the kit's. The owner approved the order, with the safety-path changes it needs, on
2026-11-25.

## Decision drivers

- G3: a read-only exchange must not be able to reach the write path, a backup or a file.
- One session loop, one gate construction: no second loop and no second way to build a gate.
- The identity of the radio is not known before the exchange answers, so the gate session cannot name a target or a bound.
- A pack that cannot tell something from the exchange must not invent it.
- CLI and MCP behave the same way.

## Considered options

1. **A. A new pack item `identify_machine()` and a new outcome `Outcome::Identity`** (chosen).
2. **B. Decode an `Outcome::Image` of the ident answer in a pack function.** Not chosen: an identify would have to look
   like a read, and the image outcome carries bytes that an identify does not have.
3. **C. Run the identify behind the gate of an identity the caller names.** Rejected: the caller would then supply the
   session, which no caller may.

## Decision

- **Pack item and outcome.** `DriverPack` gets `fn identify_machine() -> Result<Box<dyn Machine>>` with no identity
  parameter; its default is a `pack` error with the step `identify`. `Outcome` gets `Identity(Identity)`. An identify
  machine sends only frames of the pack's `read_allowlist` that the empty session admits, emits no `SaveBackup` and at
  most one `Configure`, at its start, and ends with `Done(Outcome::Identity(..))`. Where the exchange does not tell the
  firmware, it is `""`; where it does not tell the size, it is 0.
- **Rule order of `Driver::identify` and `Driver::identify_packets`.** (1) The pack id check (`pack`). (2) For packets,
  the receive size from the pack's USB settings (`pack`). (3) The identify machine factory (`pack`). These three run
  before anything is opened. (4) One line or device is opened (`io`). (5) One session named `identify` runs on the
  existing session loop behind the read-path gate of the empty session (`Gate::<P>::new(GatePath::Read,
  &Session::default())`, the gate of the rate search's probe); the `Configure` rules, the read-path disconnect rules and
  the read-path `SaveBackup` rule (`backup-digest`) apply unchanged. (6) A `Failed` is `machine-failed` naming the session
  `identify`; a `Done` with another outcome is a `pack` error. Nothing is reconnected, retried or reopened.
  `DriverOptions` play no part: no live flag, no backup folder, no write-path gate, no write factory, no file.
- **Empty firmware and zero size.** A toyclone block read names the session bound `image_length`, which the empty
  session lacks, so the gate would refuse it: toyclone's identify sends only its ident and reports the firmware as `""`.
  toypacket's ident answer carries the model code and the firmware, so its identity has both.
- **CLI.** `identify [--port P] [--radio ID] [--capture FILE [--force]] [--json]`. A serial radio without `--port`
  opens nothing: no pack classifies ports yet, so there is no candidate; the CLI says so on stderr, naming `--port`, and
  exits 1. A packet radio is reached over the pack's USB settings, as `read` does. Exit codes are those of `read`.
  Identify never asks for or creates a backup folder.
- **MCP.** `radio_identify` joins the read-only tier (group `radio-read`), so it is listed with and without
  `--allow-write`. It runs the CLI `identify --json` in process. Its `mcp_results` definition is unchanged.
- **Schema.** `machine_results` gets an `identify` definition (patch bump 0.1.0 to 0.1.1).
- **Superseded in part:** the trait list of [ADR 0014](0014-driver-pack-trait-and-rule-order.md) (a new item) and the
  line of [ADR 0021](0021-mcp-shell-tiers-plan-tokens-and-in-process-serving.md) that `radio_identify` is not
  registered. The status lines of both say so once the owner accepts this ADR.

## Consequences

- The safety-path files `crates/rigpack-io/src/driver/mod.rs`, `session.rs`, `identify.rs` (new), `tests.rs` and
  `crates/rigpack-proto/src/driver_pack.rs` change, limited to the new entry. The rule order of read, write, live and
  the rate search does not change.
- A pack that wants its firmware in an identify needs a read-allowlist entry that the empty session admits.
- The CLI cannot find a port by itself until a pack classifies ports.
- Status `proposed`: it changes to `accepted` when the owner accepts it.
