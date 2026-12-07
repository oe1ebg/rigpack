# USB platform limits

For authors of products that reach a radio over USB (SPEC R10, R12; [ADR 0013](adr/0013-usb-transport.md)). An
operating system or a browser can refuse a USB device for reasons that rigpack cannot change. Each such case has its
own error. A refusal sends no frame and no control transfer, and rigpack never detaches or replaces an
operating-system driver.

## How the errors reach the user

- **Native shells** (CLI, Python, MCP): a USB error reaches the user under the driver code `io`. The USB code is at
  the start of the message, after the `io: ` prefix, for example `io: usb-driver-missing: ...`. Exceptions are noted
  below (`reconnect-exhausted`).
- **Browser binding** (`webUsb` of rigpack-js): the transport fails with a reason (`io`, `unsupported` or
  `disconnected`) and a message that starts with the USB code. The core ends the session with the driver code `io`,
  and its message contains that text.

A product that wants to react to one case matches the code at the start of the text. The codes `usb-...` are not
driver codes.

Other errors of finding and claiming a device are `device-not-found` (no device of the pack's USB match),
`device-ambiguous` (more than one) and `interface-held` (another driver owns the interface).

## Driver binding on Windows

A vendor interface (not a standard device class) is usable only when Windows has bound WinUSB to it. The product has to
provide that binding, for example through its installer or through descriptors of the device, for the interface the
pack declares.

- Native: `io: usb-driver-missing: USB interface N has no driver that the USB stack can use; ...`. When another driver
  owns the interface and the system reports it as busy, the error is `interface-held` instead.
- Browser: `usb-claim-refused: the operating system refused the claim of USB interface N ...` (reason `io`). The
  browser does not say whether another driver holds the interface or no usable driver is bound.

## Device controls on Windows

The native backend on Windows (WinUSB) cannot carry out two device controls: a device **reset** and **set
configuration** (selecting a configuration). The Windows API has no such calls, so no setting or driver binding of the
product changes this. rigpack refuses them with its own error.

- Native: `io: usb-control-unsupported: the native USB backend cannot carry out the device control \`reset\` on Windows;
  nothing was opened or sent, ...` (or `` `set configuration` ``).
- When: if the pack declares `usb.reset_on_start`, or the setup of its `UsbAdapter` contains one of the two controls,
  every open is refused before the first device search, so before any byte reaches a device. A reset or configuration
  that is asked for later in a session is refused without a device call, and the connection stays usable.
- Other platforms are not affected. The browser transport (`webUsb`) is not covered by this section.

What a product can do instead:

- Leave `usb.reset_on_start` off in the pack it ships for Windows, and bring the radio into a known state through the
  protocol's own start (for example a purge or a handshake).
- Ask the user to unplug the radio and plug it in again.
- Use a native shell on another platform.

A device that needs a configuration other than its active one cannot be used natively on Windows.

## Device permissions on Linux

A user without special rights cannot open a USB device unless a device permission rule (udev) allows it. The product
has to install such a rule for the devices of its pack, and the rule has to apply to the device node that appears after
a re-enumeration as well.

- Native: `io: usb-permission-denied: open: ...` (or `claim interface: ...`). After a write, the same text can be the
  last failure of `reconnect-exhausted`.
- Browser: `usb-permission-denied: access to the USB device was denied; ...` (reason `io`). A refused claim reads
  `usb-claim-refused`.

## Interface classes that browsers block

Browsers do not let a page claim the interfaces of some device classes through WebUSB (for example human interface
devices, mass storage and audio). A product whose radio uses such an interface has to offer a native shell for it; no
setting of the page changes this.

- Browser: `usb-interface-blocked: the browser blocks the interface class of USB interface N; a native shell is needed`
  (reason `unsupported`).
- The native shells are not affected. For them only the driver binding and the device permissions above apply.

## A new device permission after re-enumeration

A radio can leave the bus after a write and come back as a new device. The read-back of a write needs the connection
again, within the pack's bounded attempts.

- Native: the device is found again by its USB match, so a product has to provide nothing beyond a driver binding or a
  permission rule that also covers the new device. When the attempts run out, the error is `reconnect-exhausted`; its
  message gives the attempt count and, after `last failure: `, the error of the last open, for example
  `device-not-found` or `usb-permission-denied`.
- Browser: the page's permission is bound to the device it was given. The device that comes back needs a new permission
  from a user gesture (`requestUsbDevice`), which cannot happen inside a running session. The reopen fails with
  `usb-device-replaced: ...` (reason `io`), and the write ends with `reconnect-exhausted`, whose message contains that
  text. The write has been sent but not verified: the product has to tell the user to grant the device again and to
  read the radio to check it.
