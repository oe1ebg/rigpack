# 0037. Bluetooth transport: a GATT adapter on the packet transport

**Status:** proposed
**Date:** 2026-12-06

## Context

Radios with a Bluetooth link are programmed through a GATT service (a write characteristic for requests and a
characteristic that notifies or indicates the replies) or through an RFCOMM serial port. rigpack has two transports
(ADR 0013, ADR 0015): a byte stream (a serial line) and a packet transport (a bulk endpoint, one receive is one packet).
Every send takes a `GatedFrame`, and one session core runs every machine (ADR 0012).

Questions that this change has to settle, with the findings that decide them:

- A GATT link is made of discrete values: one written characteristic value, and one notification or indication, is one
  message unit of at most the negotiated MTU minus 3 bytes. A request or a reply of a pack's protocol can be longer,
  and a radio can send an event of its own between two messages.
- RFCOMM on the desktop systems shows up as a serial port. It carries a byte stream, so a pack's framer already puts
  messages back together.
- Per-item binary reads and writes (a value per characteristic) are not what the existing machines do. The record read
  fits per-item binary reads: one request, one answer. Live memory does not fit, because it is text-only.
- A saved-configuration file of a Bluetooth radio is the pack's own, defined through its `Format`. Bluetooth changes
  nothing about files.
- A radio that talks on its own (a battery or link notice) must not be taken for the answer of a request, and must not
  move the deadline of the request.

## Decision drivers

- Every byte that reaches a radio is a gated frame (SPEC G3, R9). A new transport must not open a way around the gate.
- One session core and one loop (R10). No second machine kind and no second pump.
- No radio facts in the kit (R11): UUIDs, kinds and MTU limits are a pack's declarations.
- The sans-IO crates stay sans-IO, and the wasm32 build of rigpack-io stays possible.
- Dictionaries of the schema line 0.3 keep loading and behaving exactly as before.

## Considered options

1. **A new message-transport trait** next to the stream and the packet transport, with its own link type and its own
   session pump.
2. **An adapter on the existing packet transport**: a GATT link is a packet transport. One written characteristic value
   is one packet, and so is one notification or indication.

## Decision

Option 2. `GattTransport` (rigpack-io, module `ble`) implements `PacketTransport` over a small `GattBackend` trait that
a Bluetooth stack implements.

- **Open.** The transport checks that the backend offers the declared service and both characteristics with the declared
  write kind (with or without response) and reply kind (notify or indicate), and that the negotiated MTU is at least the
  declared minimum. It refuses before any write and says what is missing or gives both MTU numbers.
- **Send.** The gated frame goes out as consecutive slices of at most the negotiated MTU minus 3 bytes, in order, with no
  byte added or removed and no fragment header. The slices joined are the frame. The backend's write takes only a
  `GattValue`, which has no public constructor: only the transport builds one, from the `GatedFrame` it received.
- **Receive.** One notification or indication per call, waiting at most the given timeout. The pack's framer puts
  incoming messages back together. Events never interleave inside one message.
- **Controls.** A timeout is applied, a purge discards the queued values. Line, modem-line and reset controls are
  refused as unsupported, and the error names the control. Vendor requests are refused, as on every transport without a
  bridge.
- **RFCOMM** runs as a serial port over the existing stream transport with a length-prefixed framer of the pack. No new
  transport code. A toy replay proves it.
- **Unsolicited events.** The protocol schema gets an optional `events` array: an event is a complete frame of a declared
  framing whose bytes at a declared offset match. The shared machine core sets such a frame aside with its id, bytes and
  arrival time. It is never an answer, never a stray, and it never moves the deadline of the pending request.
  `Machine::take_events` returns them in arrival order; the default returns none.
- **Declarations.** The protocol schema gets an optional `ble` object (service, write and reply characteristic, write
  kind, reply kind, minimum MTU of 23 to 517). A dictionary may declare `ble` without `transport` or `usb`.
- **Schema step.** The protocol schema moves from 0.3.27 to 0.4.0, a new minor for the Bluetooth transport family. It
  declares the older minor it still accepts (`x-compatible-minors: ["0.3"]`). Before 1.0 a dictionary follows a schema
  when it has the schema's minor or a declared one; a schema without the list keeps the old rule. 0.4.0 accepts every
  0.3.x dictionary, and one below 0.4.0 that uses `ble` or `events` is refused, as other sections are.
- **Backends per shell** are follow-ups, each with its own decision: Web Bluetooth for rigpack-js and the UI, and a
  native backend for the CLI and Python on macOS, Linux and Windows, chosen later under the dependency audit. Driver
  entry points over Bluetooth, events in the JSON reports and per-item binary writes are left for later too.

## Consequences

- A pack that declares `ble` and `events` gets Bluetooth with the machines it has. Nothing changes for a pack that does
  not declare them; toyclone stays at 0.3.26 and loads unchanged.
- The gate stays the only way to a value on the link. The compile-fail doctests of the transport prove that no public
  item sends raw bytes.
- The slice rule is a fact of the link, not of the pack: a pack's framer must tolerate a reply that arrives in pieces,
  which every stream framer already does.
- A fake GATT peer, scripted by a packet transcript, tests the transport on the virtual clock; no CI run needs a radio
  or a Bluetooth stack.
- The version rule now has two rules in two places (rigpack-spec and `tools/spec_check.py`); both read the same list from
  the schema, and tests pin that they agree.
- Until a native or Web Bluetooth backend exists, no shell can reach a real Bluetooth radio.
