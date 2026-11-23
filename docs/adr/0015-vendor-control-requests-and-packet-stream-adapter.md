# 0015. Gated USB vendor control requests and a packet-to-stream adapter

**Status:** accepted (owner, decision on #31)
**Date:** 2026-11-23

Supersedes in part: [ADR 0013](0013-usb-transport.md) (the paragraph "Control transfers are never raw bytes from a
machine": machines never send control transfers, and a pack allowlist for control transfers is not taken).

## Context

ADR 0013 decided that control transfers are never raw bytes from a machine. A compiled-in adapter of the product or the
pack maps typed transport settings to control requests, and a pack allowlist for control transfers behind the gate was
not taken. That left a gap: the adapter's control requests reached the device without passing any gate, so nothing in
rigpack checked which vendor requests a device received.

Not every radio does serial over USB. Some talk over a USB-to-serial bridge whose line settings are vendor control
requests. Others use their own vendor-request protocol, where requests carry the radio's commands. In both cases a
vendor request can change what the device does, so it needs the same protection as a frame: rules that come only from
the pack's compiled-in dictionary, deny that wins, opt-ins, and run-time inputs that only narrow.

A stream protocol (the clone protocol of a serial radio, say) must also run over a packet transport, behind a bridge
that may put a status header in front of each IN packet.

## Decision drivers

- A value reaches a device only when the gate created it (SPEC G3, R9). This must hold for control transfers too.
- Rules come only from the pack's compiled-in dictionary; nothing at run time widens them (SPEC R7, R9).
- rigpack holds no chip or radio facts: the requests are the pack's facts, the mapping from a typed control is pack or
  product code.
- One session loop (`run_session`) for every radio session.
- The schema change is additive: every existing dictionary stays valid (SPEC R3).

## Considered options

1. **Keep ADR 0013:** adapters map controls to control requests that no gate checks. Simple, but vendor requests
   bypass the gate, and a radio with its own vendor-request protocol cannot be served safely.
2. **Typed, gated vendor requests from a compiled-in table:** the pack's `protocol.json` lists the vendor requests per
   path in a `vendor_control` table (schema 0.3.3), with deny entries and opt-ins. Pack or product code builds inert
   `VendorRequest` values; the gate turns them into `GatedVendorRequest` values (private constructor) or refuses them;
   a transport performs only gated values.
3. **Raw control transfers from pack code, logged:** no protection before the request reaches the device. Rejected.

## Decision

Option 2.

- **Direct USB vendor control requests are allowed only as typed values that the gate created from the pack's
  compiled-in table.** `Gate::<P>::check_vendor(&VendorRequest)` admits a request on the gate's path only when an
  enabled `vendor_control.requests` entry whose `paths` contain that path matches its direction, request, value, index
  and length. An entry is enabled when it has no opt-in, or when its opt-in is enabled in the `Session` and the
  opt-in's `paths` contain the path. A request that matches a `vendor_control.deny` entry is refused, always: vendor
  deny entries have no `except`. The refusal kinds are those of frames (`Denied`, `OptInDisabled`, `NotAdmitted`).
- The recipient of every vendor request is the device. A request entry admits on exactly its own `paths`; the write
  path does not add the read path here. Vendor entries carry no refinement, target or session bound.
- Typed, gated vendor requests may come from pack or product code, machines included. Bridge code maps a typed
  `Control` (line settings, modem lines) to inert `VendorRequest` values; the one session loop (`run_session`, the
  rate search included) gates every request of a control with the gate of the session's path and session before it
  performs any of them, and a refusal ends the session as a gate refusal.
- **A packet-to-stream adapter runs stream protocols over packet transports.** It sends each gated frame as one packet,
  unchanged, and strips the pack's per-packet IN header (`usb.in_header_bytes`). There is no OUT header: every byte
  that reaches the device is a gated frame.
- The Python twin `tools/protocol_gate.py` decides vendor requests the same way, and a fixed-seed vendor corpus in
  `conformance/` checks that Rust and the twin are exactly equal.

This supersedes the part of ADR 0013 that says machines never send control transfers and that rejects a pack allowlist
for control transfers. The rest of ADR 0013 stands.

## Consequences

- Good: no vendor request reaches a device without the gate; the pack's table is reviewed like its frame rules.
- Good: a stream radio behind a USB bridge runs on the same session loop as over a serial line.
- Good: the schema step is a patch (0.3.2 to 0.3.3); every existing dictionary stays valid.
- Bad: a pack behind a bridge must list every vendor request its bridge code uses, with evidence marks.
- Follow-ups: a machine action that sends a vendor request (`Action::Vendor`, with IN answers fed back to the machine)
  for radios whose own protocol uses vendor requests; an interface recipient, as a later additive schema patch.
