# 0020. CLI radio entries and test transport injection

**Status:** accepted; the explicit backup-directory wording, the temporary-directory fallback of a read and the rule that the source holds no `env::var` are superseded in part by [ADR 0022](0022-default-backup-folder-for-live-writes-and-reads.md)
**Date:** 2026-11-24

## Context

The radio subcommands of `rigpack-cli` (`ports`, `read`, `write`, `capture decode`; SPEC R13) have to run the gated driver of
`rigpack-io` on a pack that a product compiled in. The driver is generic over a `DriverPack` type, and the shell has
to call it from a command line, where the pack is named by a string. Two things are hard to change later: how a product
declares its radios, and how a test puts a fake radio behind the shell. The seed's CLI had a hidden test transport
option; rigpack's rules (G3, R7) say that nothing at run time selects a pack, widens a gate or swaps a transport.

## Decision drivers

- The id of a pack comes only from `GatePack::ID`, never from a caller.
- The shell sends frames only through the public `Driver` API. It builds no frame and has no session loop of its own.
- Nothing is loaded at run time: no pack, spec or allowlist from a file, an environment variable or an option.
- CI must test every command over the fake radios of `conformance/` without a hook in the real command line.
- A packet radio needs the USB transport, which is an optional feature of `rigpack-io` (ADR 0013).

## Considered options

1. **`RadioEntry::of::<P>(expected_identity)` in the product, and a `RadioIo` value for the transports.** An entry holds
   the monomorphised driver functions of one pack type, its gate-verdict function and the pack's function from a model
   code to the identity a read expects. A run takes its transports from a `RadioIo`; the system value uses the serial
   transport and, with the `usb` feature, USB. Tests pass their own value to `run_with`.
2. **A trait object per pack** with a run-time registry. It would give a caller a way to register a pack. Rejected.
3. **A test option** (`--test-transcript`, `--fake`). It is a hook in the real command line. Rejected.
4. **The driver reads the expected identity from a flag pair** (model and size). The caller would supply facts the pack
   knows. Rejected: the pack supplies them.

## Decision

Option 1.

- `Product` gains `radios: &'static [RadioEntry]`. `RadioEntry` has no public constructor besides
  `RadioEntry::of::<P: DriverPack + 'static>(expected: fn(&str) -> Option<Identity>)`, and its id is `P::ID`. `--radio`
  is a choice among the ids of the entries. `DriverPack` does not change.
- Each pack supplies `expected_identity(model) -> Option<Identity>` (the model, empty firmware, the size of the plan).
  `read` takes `--model CODE`, so the caller never states a size.
- The transport kind (stream or packet) comes from the pack's protocol: a `transport` object means a serial line, a
  `usb` object alone means USB.
- `RadioIo` supplies the port lister, the stream and packet openers and the clock. `run` and `main` use the system
  value. A packet entry on the system transports needs the optional `usb` feature of `rigpack-cli`; without it the
  command is refused with exit 2 before anything is opened. CI does not build the `usb` feature in this order.
- `run_with(product, args, &mut RadioIo, out, err)` is the one way a test reaches a fake. No option, no environment
  variable and no file selects a scripted or fake transport. A test of the crate checks that the built-in help names no
  such option and that the source holds no `env::var`, no session loop, no frame type and no fake opener.
- A live write needs `--live` and `--backup-dir`; there is no typed confirmation. A read takes `--backup-dir` or saves
  into a fresh directory of the system temp directory.
- `--capture` and `--progress` watch a session through a capture tap on each transport the opener hands out
  (`rigpack_io::capture`). `rigpack-io` gains two small wrappers, `DynStream` and `DynPacket`, that make an owned boxed
  transport a transport again, so a tap can wrap what an opener returned.
- `identify` stays a stub (exit 2) until the driver has an identity read. `ports` lists names only; a class comes from a
  pack classifier that does not exist yet, so every port is `unclassified`.

## Consequences

- A product lists its radios in one place and the shell holds no radio facts.
- The Rust API `RadioIo` is public and has to stay stable for the later MCP shell, which will share it.
- The new schema `spec/schema/cli_results.schema.json` (0.1.0) describes `ports` and `capture decode`. Registering it in the
  embedded schema table of `rigpack-spec` is a follow-up; until then the integration tier validates against the file.
- Follow-ups: `Driver::identify` with a pack identify machine (a safety-path order), port classification by packs, link
  settings, the MCP shell, and a CI build of the `usb` feature.
