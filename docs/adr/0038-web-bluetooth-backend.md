# 0038. Web Bluetooth backend of the GATT transport

**Status:** accepted (owner, 2026-12-14)
**Date:** 2026-12-06

## Context

ADR 0037 made a GATT link a packet transport and left the browser backend for later. A pack declares the link in the
`ble` object of its protocol: service, write characteristic, reply characteristic, write kind, reply kind and minimum MTU.
rigpack-js drives the session core over its own transports (ADR 0028), so a browser backend is one more transport of the
package. The Web Bluetooth API differs from a native stack in three ways that need a decision: only a user gesture can
choose a device, it does not report the negotiated MTU, and only some browsers offer it.

## Decision drivers

- A frame reaches a link only as a value that the gate created (SPEC G3). A backend holds no rule.
- The declared layout is compile-time pack data. Nothing at run time supplies or changes it.
- A refusal comes before the first write.
- No new dependency.

## Considered options

1. A TypeScript transport of rigpack-js over `navigator.bluetooth`, next to WebSerial and WebUSB.
2. A `GattBackend` in Rust compiled to WebAssembly. The trait is synchronous and the browser API is not, so this needs an
   async bridge or a second loop.
3. For the MTU: assume a large one; or slice at the declared minimum and let the host raise it.

## Decision

Option 1, and the declared minimum MTU by default.

**(a) Browser API.** The device is chosen with
`navigator.bluetooth.requestDevice({filters: [{services: [<declared service>]}]})`, the pack's declared service UUID in
lowercase and nothing else in the request. The transport calls `device.gatt.connect()`, `getPrimaryService`, and
`getCharacteristic` for the declared write and reply characteristics, and checks their properties. It writes with
`writeValueWithResponse` or `writeValueWithoutResponse` by the declared write kind. For both notify and indicate it calls
`startNotifications` and listens to the `characteristicvaluechanged` event; the browser confirms indications itself. The
`gattserverdisconnected` event ends the link.

**(b) User gesture and permission.** `requestDevice` needs transient user activation, so a host calls it first in the
handler of a user gesture, before any other awaited call. The browser shows its own device chooser. The page gets access
only to the chosen device and to the services named in the filters. The API exists only in a secure context (HTTPS or
localhost); in an iframe it also needs the `bluetooth` permission policy. rigpack neither remembers nor re-uses a device
across sessions (no `getDevices`).

**(c) MTU.** Web Bluetooth does not report the negotiated ATT MTU. By default the transport slices at the pack's declared
minimum MTU minus 3. A host may pass a larger `mtu`, from the declared minimum to 517, that it knows the device
negotiates. A value outside that range is refused at open.

**(d) Browsers.** Chromium-based browsers (Chrome, Edge, Opera) on Windows, macOS and ChromeOS, and Chrome on Android,
offer the API. On Linux, support depends on the browser version and the system Bluetooth stack and may need a browser
flag. Firefox and Safari (macOS and iOS) do not offer it.

**(e) The rules of ADR 0037 that still hold.** The transport is a packet transport: one written characteristic value, and
one notification or indication, is one packet. It sends only a frame the pump took from a send step, as consecutive slices
of at most the MTU minus 3 bytes, and it adds no byte, header or rule.

**(f) Scope.** A pack that declares `ble` without `usb` stays unreachable. The packet session takes its receive size from
the USB settings in the driver; it must get it from somewhere else first, which is a separate change in the driver.

## Consequences

- A host reaches a radio with a `ble` link with `requestBluetoothDevice` and `webBluetooth`; the UI shell offers a second
  picker entry and passes the chosen way to the Platform.
- With the default MTU a long frame takes many writes. A host that knows the negotiated MTU can raise it.
- A wrong, too large `mtu` makes writes fail or be cut by the stack; the host owns that value.
- No core, gate or driver code changes.
- Playwright cannot emulate a Bluetooth device, so the browser tests replace the browser object with a shim; no test
  proves a particular browser's Bluetooth stack.
