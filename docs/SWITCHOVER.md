# Switchover

How jayt hands each layer over to rigpack (SPEC R18, [ADR 0004](adr/0004-seed-from-jayt-freeze-and-switchover.md),
[ADR 0010](adr/0010-seed-and-freeze-per-layer.md)). See [SPEC](../SPEC.md) R18 for the requirement.

The kit is seeded from jayt one layer at a time. A layer is frozen in jayt when the kit has been seeded with it.
Jayt keeps working on its own copy until the switchover, so a change to a frozen path must reach the kit, too.
The switchover itself is a separate step per layer, after the kit has proved it can replace jayt's copy.

## How jayt enforces the freeze

- Jayt has one list file, `tools/kit_frozen_paths.json`. It has one entry per layer, with the seed SHA,
  `frozen_since` and the paths. A layer is added when the kit seeds it and removed at its switchover.
- A jayt commit that touches a frozen path needs a `Kit-Port:` trailer. It has four forms:
  `rigpack@<sha>`, `rigpack#<pr>`, `pending` and `not-needed: <reason>`.
- Jayt's `tools/check_kit_port.py` enforces the trailer, both in jayt's commit-msg hook and in jayt's `tools/ci.sh`.
  It checks every non-merge commit since the merge base with `origin/main`. On a shallow clone it skips with a note,
  so GitHub CI skips it, while the hook and local runs enforce it.

### What rigpack does with each trailer value

| Trailer | rigpack action |
| --- | --- |
| `rigpack@<sha>` | Already ported. Nothing to do. |
| `rigpack#<pr>` | Already ported. Nothing to do. |
| `pending` | rigpack ports the change and records it in [SEED.md](SEED.md) (section "Drift since the seed"). |
| `not-needed: <reason>` | Nothing. |

## Codec layer

- **Seed:** jayt `645c729`.
- **frozen_since:** 2026-11-22 (jayt PR 91, jayt ADR 0019).
- **Switchover milestone:** S1.

### Frozen jayt paths

Each path links to the [SEED.md mapping](SEED.md#mapping), which gives the rigpack path and what changed.

- [`crates/jayt-core/src/error.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/spec.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/lib.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/detect.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/document.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/diff.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/yaml.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/dump.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/normalise.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/format/mod.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/format/walker.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/check/mod.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/check/view.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/check/mount.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/check/testkit.rs`](SEED.md#mapping)
- [`spec/schema/common.schema.json`](SEED.md#mapping)
- [`spec/schema/fields.schema.json`](SEED.md#mapping)
- [`spec/schema/enums.schema.json`](SEED.md#mapping)
- [`spec/schema/undecoded.schema.json`](SEED.md#mapping)
- [`spec/schema/findings.schema.json`](SEED.md#mapping)
- [`spec/schema/check.schema.json`](SEED.md#mapping)
- [`spec/schema/normalisation.schema.json`](SEED.md#mapping)
- [`spec/schema/normalisation_case.schema.json`](SEED.md#mapping)
- [`spec/schema/version.schema.json`](SEED.md#mapping)
- [`spec/schema/radio.schema.json`](SEED.md#mapping)

### Seeded, not frozen

- `Cargo.toml`: jayt does not freeze its workspace manifest, because it lists jayt's own crates and dependencies, and the kit has its own manifest.

### Switch steps

1. Jayt's full conformance suite and jayt's `tools/ci.sh --integration` pass with the codec layer taken from rigpack.
2. The owner picks the time of the switchover (milestone S1) and gives the go in the jayt repository.
3. After the switch, the codec entry leaves jayt's `tools/kit_frozen_paths.json`.

Jayt's safety behaviour and gate tests must not change in a switchover (ADR 0004).

## Comms layer (K2)

Seeded in part 1 at jayt `ab883f2` (see [SEED.md](SEED.md#comms-layer-k2)). The five jayt paths that were seeded:

- `crates/jayt-core/src/protocol/frames.rs`
- `crates/jayt-core/src/protocol/mod.rs`
- `crates/jayt-core/src/protocol/session/mod.rs`
- `crates/jayt-core/src/protocol/session/io.rs`
- `crates/jayt-core/src/protocol/session/params.rs`

The driver paths of jayt-serial mapped in part 4 and ADR 0017 (the radio-neutral driver,
`crates/rigpack-io/src/driver`):

- `crates/jayt-serial/src/driver.rs`
- `crates/jayt-serial/src/backup.rs`
- `crates/jayt-serial/src/identity.rs`
- `crates/jayt-serial/src/plans.rs`
- `crates/jayt-serial/src/live.rs`

The six transport paths of jayt-serial:

- `crates/jayt-serial/src/transport.rs`
- `crates/jayt-serial/src/serial.rs`
- `crates/jayt-serial/src/fake.rs`
- `crates/jayt-serial/src/transcript.rs`
- `crates/jayt-serial/src/capture.rs`
- `crates/jayt-serial/src/hex.rs`

### Freeze list

Seed `ab883f2`, caught up to jayt `46dd161` on 2026-11-24 (no seeded path changed, see
[SEED.md](SEED.md#catch-up-and-freeze)). The 16 paths to freeze are the 5 protocol paths, the 6 transport paths and
the 5 driver paths listed above. `live.rs` joined the list with the live get and set through the driver (ADR 0017).
This change did not check whether jayt's `live.rs` changed after the catch-up commit.

The freeze is installed in jayt by a comms entry in jayt's `tools/kit_frozen_paths.json`, with the owner's go in jayt.
It is not installed yet. Until that entry exists, no `Kit-Port:` trailer is needed.

### Switch steps

1. Jayt's full conformance suite and jayt's `tools/ci.sh --integration` pass with the layer taken from rigpack.
2. The owner picks the time of the switchover (milestone S2) and gives the go in the jayt repository.
3. After the switch, the layer's entry leaves jayt's `tools/kit_frozen_paths.json`.

Jayt's safety behaviour and gate tests must not change in a switchover (ADR 0004).

## Shell layer (K3)

Part 1 is seeded from jayt at commit `a781aa1` (the schemas and the binding API dictionary, see [SEED.md](SEED.md)).

The freeze waits for the catch-up and for the owner's go in jayt. No path is listed as frozen yet, so no trailer is
needed. When the catch-up is recorded and the owner agrees, the layer gets its list here and an entry in jayt's
`tools/kit_frozen_paths.json`.

### Switch steps

1. Jayt's full conformance suite and jayt's `tools/ci.sh --integration` pass with the layer taken from rigpack.
2. The owner picks the time of the switchover (milestone S3) and gives the go in the jayt repository.
3. After the switch, the layer's entry leaves jayt's `tools/kit_frozen_paths.json`.

Jayt's safety behaviour and gate tests must not change in a switchover (ADR 0004).
