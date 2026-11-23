# 0013. USB transport

**Status:** accepted; the part on control transfers is superseded in part by [ADR 0015](0015-vendor-control-requests-and-packet-stream-adapter.md)
**Date:** 2026-11-22

## Context

Native USB is needed for R10 (drivers and transports) and R12 (bindings). The two radio families use USB in two
ways. In generic words:

- One family uses a vendor (non-CDC) USB-to-serial bridge. Each port has a bulk pair. Vendor control requests set the
  baud rate, the line control and the modem lines. Answers come in short bulk packets.
- The other family uses a vendor-specific interface with one bulk OUT per request and one bulk IN per answer. It needs
  only the standard configuration and claim, and no class or vendor requests. It needs a port reset before each
  session. Its frames are unpadded and vary in length. After a write the device re-enumerates under a new address.

Neither family is known to use zero-length packets.

## Decision drivers

- The licence is inside the allow list of `deny.toml`.
- Active maintenance.
- No `unsafe` in rigpack outside the binding glue.
- No C toolchain and no system library.
- Linux, macOS and Windows support.
- Control, bulk and interrupt transfers, plus reset.
- A cargo feature gate, so that the sans-IO crates and builds without USB stay free of it.

## Considered options

1. **nusb**: pure Rust, MIT OR Apache-2.0. Both licences are in the `deny.toml` allow list. It needs no C library, has
   Linux, macOS and Windows backends, and offers control, bulk and interrupt transfers and reset. rigpack needs no
   `unsafe` of its own.
2. **rusb or libusb bindings**: libusb is LGPL-2.1, which is not in the `deny.toml` allow list, and it needs a C
   library and toolchain. Rejected.
3. **Per-OS code in rigpack**: three backends of our own would need `unsafe` and a lot of platform code. Rejected.

## Decision

Option 1, nusb, behind a cargo feature (for example `usb`) of rigpack-io that is off by default. The exact crate
version is pinned, and `cargo deny` is run, when the code lands in K2. Adding the dependency is the owner's decision
under `deny.toml`.

### Transport model (rigpack-io)

There are two traits:

- a **byte-stream transport** (serial);
- a **packet transport**: send a packet, receive a packet with a timeout and a buffer size, typed control
  operations, and reset.

Both traits send only gated-frame values (ADR 0012). A machine never sends bytes that did not pass the gate.

**Control transfers are never raw bytes from a machine.** Machines emit typed transport settings (R8): line rate,
line control, modem lines, configuration and claim, reset. A compiled-in adapter maps them to control requests.
Bridge-specific adapters come from the product or the pack, not from the kit, so rigpack holds no chip or radio
facts. The other choice, a pack allowlist for control transfers behind the gate, would need a schema addition (R3)
and is not taken.
*(This paragraph is superseded in part by [ADR 0015](0015-vendor-control-requests-and-packet-stream-adapter.md): typed vendor control requests may come from pack code, and the gate admits them from the pack's compiled-in `vendor_control` table.)*

A packet-to-stream adapter lets a stream protocol run over a USB-serial bridge and strips any per-packet bridge
header.

The transport does not send zero-length packets unless the pack's transport settings ask for them, and it tolerates
them on read. The IN buffer size and the timeouts come from the pack's transport settings. A reset is part of session
start when the pack's settings ask for it.

The driver handles re-enumeration after a write: before the read-back it finds the device again by the pack's declared
USB match and reconnects within a timeout.

The fake transport, the transcript record and replay, and error injection implement the packet trait.

### WebUSB in K3

A JS packet transport implements the same contract with WebUSB (select configuration, claim interface, transfer out
and in, control transfer, reset). WebSerial and Node serial are the stream transports for stream links. The wasm
binding drives the sans-IO machines. It hands JS only bytes from gated-frame values created in wasm, and it has no
function that sends arbitrary bytes.

## Consequences

- Good: one pure-Rust dependency behind an off-by-default feature, with licences that `deny.toml` already allows.
- Good: the fake, transcript and error-injection transports implement the packet trait, so CI talks to no device.
- Good: no chip or radio fact enters the kit, and no machine can send a raw control transfer.
- Bad: one more dependency. The owner approved nusb with this ADR (2026-11-22); the version is pinned and
  `cargo deny` runs when the code lands.
- Follow-ups for K3, platform limits: a driver binding on Windows (WinUSB) for vendor interfaces; device permissions
  on Linux; browser blocks on some interface classes; a new device permission after re-enumeration.
