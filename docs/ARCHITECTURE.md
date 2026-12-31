# Architecture

rigpack has radio-neutral layers. A product links them with its packs. A pack supplies one radio family's spec and radio-specific code.

## Crates and packages

| Path | Contents | Milestone |
| --- | --- | --- |
| `crates/rigpack-spec` | schema types, embedding helpers, schema versions | K1 |
| `crates/rigpack-codec` | field codec, regions, documents, diff, YAML, dump, normalise, check framework; the sans-IO lookup module (`lookup.rs`, ADR 0031): `dict_lookup`, `dict_search`, `spec_version` and `command_describe` over the packs' compiled dictionaries. The `doc_schema` module generates the JSON Schema (draft 2020-12) of the documents a pack's format exports, in plain and lossless mode, at run time from the loaded dictionaries (never committed), and validates an export against it with the kit's own evaluator in `rigpack-spec` (ADR 0033 WP6, F38; `Kit::document_schema`, `Kit::validate_document`; the shells expose them as `document_schema` and `validate_document`, the CLI `schema` and `validate`, the MCP read-only tools `file_schema` and `file_validate`; no violation repeats a value of the document). It holds no dictionary content, and the gate verdicts of describe reach it through a callback (it does not depend on `rigpack-proto`); the one generic verdict function is `rigpack_io::explain` | K1 |
| `crates/rigpack-proto` | machines, framers, block-clone and live-memory kinds, the sans-IO `link` module (schema 0.3.5: the port rules and the flow control of `protocol.json`, and the functions `classify_ports` and `link_settings`; ADR 0031), the gate, the image-level write policy and the driver pack trait | K2 |
| `crates/rigpack-io` | transport traits, serial, USB, fake, transcript, capture, `pcapng` and `wire_log` (pcapng export and import of transcripts, and a crash-safe wire log that writes and flushes one block per event through a passive sink of the capture tap; a log cut off inside a block reads up to its last complete block; P50), driver; `capture_import`, the offline import of foreign captures (P37): two generic input kinds, a USB monitor capture (JSON records) and a wire log (text, one chunk per line), both defined in `capture_import.schema.json`; bridge control requests are kept in a list apart from the data chunks; the chunks are reassembled with the pack's framers, paired into requests and answers, the frames no read step explains are listed, and the pack's read machine is driven offline to rebuild the image and to compare its planned frames with the captured ones; it opens no port, uses no transport and creates no gated frame | K2 |
| `crates/rigpack-conformance` | dev-only (`publish = false`, only a dev-dependency): the shared conformance file runner and the gate-corpus replay that every pack's integration tier calls | K2 |
| `crates/rigpack-cli` | the CLI shell library (`publish = false`, no binary): the file subcommands detect, check, info, dump, diff, export, import and convert, the lookup subcommands `lookup`, `search`, `describe`, `version` and `link` (`lookup_cmd.rs`, over the core functions of the binding API), the edit subcommands `channels` (list, get, set, delete, add, duplicate, move, set-many) and `settings` (get, set) (`edit_cmd.rs`, one glue over `edit_api` that the MCP doc tools share; an edit never changes its input), and an extension point described in rigpack's own argument description (ADR 0019; an extension that declares `opens_radio` runs through `run_radio` and takes Ctrl-C, R13.14, ADR 0054). The radio subcommands `ports` (every port with its class: programming, candidate, excluded or unclassified, `offered`, the reason and the packs; only offered ports without `--all`; no USB id), `identify`, `read` (with `--mode`), `write` (with `--confirm-variant`, `--host-name` and `--adapter-address`) and `restore` (a file, `--radio`, repeatable `--set KEY=VALUE`, `--live`, `--backup-dir`, `--host-name`, `--adapter-address`; a `--port` is never picked) run the gated driver of `rigpack-io` on the radios a product declares as `RadioEntry` values (ADR 0020), over transports that a `RadioIo` supplies; `report` (R13.12: one support report file for a pack developer, made from a radio file or from one read-only session with a radio, in `report.rs`; it follows the schema `support_report`, holds codes, offsets, lengths and the content of undecoded ranges that the pack has not seen, and no frame bytes, secrets, private device-info values, message texts or decoded values; a failed session still writes it, with the failure and the list of the null parts); `capture decode`, `capture import` (the foreign capture import, or a pcapng wire log turned into a transcript, found by content) and `capture export` (a transcript or capture as pcapng), all offline: no port, no transport, take a file and send nothing; `--wire-log FILE` on the radio subcommands writes the wire log of the run. The `mcp` subcommand is the MCP server (R14, ADR 0021): read-only by default, with the lookup group (`lookup_key`, `lookup_search`, `lookup_command`, `lookup_version`, `lookup_link`) and the ten `doc_*` edit tools in that tier (they call the CLI's own glue, return values, write no file and open no port), with `--allow-write` (and an optional `--backup-dir`) also the write tier with plan tokens (`radio_restore_plan` and `radio_restore` for the restore run, one token for the whole run; the write-plan options `confirm_variant`, `allow_unverified`, `clone`, `allow_secret_change`, `operator_values`, `host_name` and `adapter_address`), and `mcp_with` serves on byte streams a test gives (it adds `rmcp` and `tokio`, used by this crate only). `identify` and the MCP tool `radio_identify` run the read-only identity read of the driver (ADR 0023). Without a port, `identify` and `read` (and their MCP tools) use the one port that the radio's own pack classes as programming, and are refused with none or several; a write never picks a port | K3 |
| `crates/rigpack-py` | the Python binding (also the four lookup functions, `classify_ports`, `link_settings` and the ten edit functions `channel_lists`, `channels_get`, `channels_set`, `channels_delete`, `channels_add`, `channels_duplicate`, `channels_move`, `channels_set_many`, `settings_get` and `settings_set`; ADR 0031) as a library over a product's static `Product` (`publish = false`; ADR 0024): the pyo3 functions for the dictionary's `available` operations, plain-data conversion and the exception classes. `ports`, `read`, `write` and `restore` run as the product's own commands (`write` takes `confirm_variant`, `allow_unverified`, `host_name` and `adapter_address`) through `rigpack_cli::run_with` and return JSON results; Python has no machine and sends no frame | K3 |
| `crates/rigpack-wasm` | the WebAssembly binding as a library over a product's static `rigpack_codec::Kit` (`publish = false`; ADR 0025): a plain-data core of the dictionary's `available` file functions, native unit tests, and the wasm-bindgen glue. It depends on no transport and no shell crate, so it compiles for wasm32; it has no machine and sends no frame | K3. Since ADR 0028 steps 2 and 3 it also has access to a radio: a product registers its radios at compile time (`RadioEntry::of`), and `identify`, `read` and `write` make a `Session` over the session core of rigpack-io (`start`, `step`, `free`). The write options are `confirmVariant`, `hostName` and `adapterAddress`, the read option `mode`; there is no restore run. A send step carries only the bytes of a gated frame the core made; a write takes the image as the core's input file, and there is no live get or set, rate search or session constructor. The fake radios exist only in the test module, built with the feature `fake-radios` of the test product. Since ADR 0030 step 1 it also has the four lookup functions (`dictLookup`, `dictSearch`, `specVersion`, `commandDescribe`; ADR 0031) and the two link functions `classifyPorts` and `linkSettings`, and the ten edit functions (`channelLists`, `channelsGet`, `channelsSet`, `channelsDelete`, `channelsAdd`, `channelsDuplicate`, `channelsMove`, `channelsSetMany`, `settingsGet`, `settingsSet`), thin glue over the module `edit_api` of `rigpack-codec` (lists are the dictionary's tables, settings the fields of the `settings` section; a refusal by the dictionary's rules is `applied: false` with findings), and `radios()` lists `{id, link, name, models}`. |
| `packages/rigpack-js` | the JavaScript package (private, ESM, strict TypeScript): the file functions in camelCase over the module that wasm-pack builds from a product crate and that the product hands over once with `initRigpack(glue, source?)` (importing loads nothing), one `RigpackError`, types generated from `spec/`; a product installs it as a pnpm git dependency at the kit commit (`prepare` build, bins `rigpack-build-wasm` and `rigpack-gen-types`; ADR 0036) | K3. It also has `identify`, `read` and `write` (an async pump over the wasm `Session`, no rule of its own; a live write needs `live === true`) and the transports `nodeSerial` (optional peer `serialport`), `webSerial`, `webUsb` and `webBluetooth` (ADR 0038); a transport sends only a `SendFrame` the pump took from a send step. `write` takes `confirmVariant`, `hostName` and `adapterAddress`, `read` takes `mode`. There is no restore run and no live get or set. Since ADR 0030 step 1 it exports the ten edit functions of the dictionary (`channelLists`, `channelsGet`, `channelsSet`, `channelsDelete`, `channelsAdd`, `channelsDuplicate`, `channelsMove`, `channelsSetMany`, `settingsGet`, `settingsSet`), and `RadioInfo` is the generated `RadioDescriptor` shape. |
| `packages/rigpack-ui` | the UI shell (private, source-exported Svelte 5 over plain TypeScript logic modules; ADR 0030): the host passes an API object (the file functions, the ten edit functions, `radios`, `identify` and `read` of rigpack-js, imported for types only, and the optional `write`) and a neutral Platform (`openFile`, `saveFile`, `requestTransport`, an optional backup target `backup` and an optional `requestBackup` that asks the user for a backup folder). Views: findings first, overview, channel grid, settings form, byte view, diff view, lossless and YAML export and import, and a radio panel that reads. The advanced shell alone has the one write panel of the kit (ADR 0044, `docs/SAFETY.md` "The UI write workflow"): the logic is `src/logic/write.ts`, the one module that calls `write`; the App and the read panel have no write control, and there is no restore, live get or live set. An advanced shell (toolbar, navigation, inspector, findings area, status line; `mount({ shell: 'advanced' })`) runs over the same session and the Svelte-free shared UI state in `src/state/`; the design tokens (`--rp-` custom properties) are exported as `rigpack-ui/tokens.css` (ADR 0043, `docs/UI-PROTOTYPE.md`). It holds no radio fact: lists, columns, enums, radios and models come from the API object at run time. Its end-to-end test (Playwright, Chromium, a harness page) is outside coverage | K4 (steps 2 and 3) The advanced shell has the channel editor on the SVAR grid and SVAR core components (ADR 0045, `docs/UI-EDITOR.md`): the package has two runtime dependencies, `@svar-ui/svelte-grid` and `@svar-ui/svelte-core`, and one style sheet maps their variables to the design tokens. The advanced shell reaches every view, including a Findings section whose findings open the setting or list field they name, shows the settings in their declared groups with labels and display units, their own search and contextual help in the inspector, and shows loading, empty, error and partial-failure states in one form. Unit tests (`tests/unit/`), an integration test per synthetic pack (`tests/integration/settings.component.test.ts`) and Chromium tests (`tests/e2e/settings.spec.ts`) cover these parts. A simplified shell over the same session and UI state (ADR 0043) has a landing page and guided tasks from typed product definitions, with no control that changes a radio; the two shells switch in place, and an optional host interface keeps recent files and preferences |
| `examples/product` | a worked example of a pack (`toyexample`) and a product in the shape of their own repository: a Cargo workspace outside the kit workspace that names the kit crates as git dependencies at one tag, its own fixture generator and conformance folder. Not a member of the kit workspace; built by an integration test only | K1 |
| `packs/toyclone`, `packs/toypacket` | synthetic packs with their `spec/` | K1, K2 |
| `products/testkit` | test product: CLI, MCP server, wheel and npm package from the two synthetic packs (the wasm product also registers toypacket's Bluetooth-only variant). Never released. `products/testkit/py` is present: the wheel `rigpack-testkit` (module `rigpack_testkit._testkit`, built with maturin); `products/testkit/wasm` is present: the `cdylib` that wasm-pack builds into `packages/rigpack-js`; `products/testkit/cli` is present: the binary `rigpack-testkit`, CLI and MCP server | K3 |
| `conformance/` | synthetic fixtures, fake-radio transcripts, `MANIFEST.json` | K1 |
| `tools/` | ci, spec check, docs generator, fixtures, release tool (`release.py`) with the staged release workflow (`tools/release/release.yml`), hooks | K0 on |

What a product supplies to the UI (platform, API object, host storage, tasks, labels, header, tokens, and the advanced shell's `navigation` entries and `views`) is in [docs/PRODUCT-UI.md](PRODUCT-UI.md).

The crates that hold no I/O (`spec`, `codec`, `proto`) use no `std::net`, serial port, async or `unsafe`.

## Layers

```
product binary / wheel / npm package
  shells: rigpack-cli, rigpack-py, rigpack-wasm, rigpack-js, rigpack-ui
    rigpack-io   (transports, run_session, driver: write and read rules)
    rigpack-proto (machines, gate)
    rigpack-codec (field codec, documents, checks, lookup)
    rigpack-spec  (schemas)
  packs (compiled in): spec data + radio-specific code
```

The diagram shows the direct dependencies of the nine kit crates and packages, as stated in their `Cargo.toml` and `package.json` files. An arrow points from the depending crate to the one it needs. The three sans-IO crates form the lowest group. `rigpack-js` is built from a product's wasm crate, so it names no crate as a dependency; `rigpack-ui` takes it as a peer.

```mermaid
flowchart TD
    subgraph sansio["sans-IO crates (no I/O)"]
        spec["rigpack-spec"]
        codec["rigpack-codec"]
        proto["rigpack-proto"]
    end
    io["rigpack-io"]
    cli["rigpack-cli"]
    py["rigpack-py"]
    wasm["rigpack-wasm"]
    js["rigpack-js"]
    ui["rigpack-ui"]
    codec --> spec
    proto --> spec
    io --> spec
    io --> codec
    io --> proto
    cli --> spec
    cli --> codec
    cli --> proto
    cli --> io
    py --> spec
    py --> codec
    py --> cli
    wasm --> spec
    wasm --> codec
    wasm --> proto
    wasm --> io
    ui --> js
```

## Pack and kit boundary

A product depends on rigpack and on its pack crates. It builds its binaries from a static pack list. A pack embeds its spec with `include_str!`, so rigpack never parses a spec that came from outside the binary. The trait split of the pack interface is decided in an ADR before K1.

The diagram shows the example of the synthetic packs. Each pack embeds its own spec. The test product links the kit and both packs at compile time and builds its CLI, wheel and WebAssembly crate from that static list; the npm tarball is `rigpack-js` built from its wasm crate. Nothing is loaded at run time.

```mermaid
flowchart LR
    kit["rigpack kit crates"]
    toyclone["pack toyclone"]
    toypacket["pack toypacket"]
    specclone["embedded spec of toyclone"]
    specpacket["embedded spec of toypacket"]
    subgraph product["test product: products/testkit"]
        cli["CLI and MCP binary"]
        wheel["Python wheel"]
        wasmcrate["WebAssembly crate"]
    end
    js["rigpack-js npm tarball"]
    toyclone --> specclone
    toypacket --> specpacket
    kit -->|compile time| product
    toyclone -->|compile time| product
    toypacket -->|compile time| product
    wasmcrate --> js
```

## Seed

K1 copies the radio-neutral modules of jayt at one commit (`645c729`), without history. [SEED.md](SEED.md) records the jayt commit, the mapping of jayt paths to rigpack paths, what was generalised, what was dropped, and where the pack interface differs from ADR 0008.

The comms layer was seeded in K2 part 1 at jayt `ab883f2` (see [SEED.md](SEED.md#comms-layer-k2)). `rigpack-proto` is sans-IO:
a machine takes events (`start`, `feed`, `tick`, `disconnected`, with the time passed in) and returns actions (`Send`,
`Wait`, `Progress`, `SaveBackup`, `Done`, `Failed`, `Configure`). A `Send` carries plain frame bytes. The gate, which
alone may turn them into transport values, is built new in `rigpack-proto` (K2, ADR 0012).

## Cargo features of rigpack-io

`rigpack-io` has a `serial` feature, on by default: it brings `serialport` and the `serial` module (`list_ports`,
`SerialOpener`, `SerialTransport`). `usb` stays off by default (below). With `--no-default-features` the session core
and the driver depend on neither, and build for wasm32; `tools/ci.sh` builds `rigpack-io` for
`wasm32-unknown-unknown` without default features and fails when that dependency tree contains `serialport`. It skips
the build with a message when the target is missing (`just dev-tools`).

## USB packet transport

`rigpack-io` has a `usb` cargo feature, off by default; without it the crate does not depend on `nusb` (`tools/ci.sh`
fails when the default dependency tree contains it). With it, `usb/` holds:

- `UsbPacketTransport` (a `PacketTransport`): a `GatedFrame` is one bulk OUT transfer, one receive is one bulk IN
  transfer. A zero-length packet is sent only when `zero_length_packets` is set and the frame is a non-zero multiple of
  the endpoint's max packet size; a received zero-length packet is an empty packet. A disconnect ends the transport.
- `UsbOpener` (a `PacketOpener`, `transport.rs`): finds the device by the declared vendor and product id (P13), refuses
  more than one match, claims the interface and, when the device went away, re-finds it by its match (not its old bus
  address) within the declared `reenumeration` bounds, waiting on the injected `Clock` before each search. Packet
  sessions run through `rigpack_io::run_session` over a `PacketLink` (P15 stays partial).
- `UsbAdapter`: maps the typed `Control` values to typed `UsbOperation`s (configuration, claim, reset, timeout), or,
  for a bridge, to inert `VendorRequest`s (`vendor_requests`, ADR 0015). The kit has one adapter, `PlainUsb`, which
  refuses `Line` and `ModemLines` and maps nothing to vendor requests. A bridge chip's adapter is compiled into the
  product or pack that needs it; the kit holds none. No public item takes raw bytes to send or the request, value,
  index or data of a control transfer: `UsbOperation::Vendor` and the transports' `vendor` take only a
  `GatedVendorRequest`, which only `Gate::check_vendor` creates from the pack's `vendor_control` table. The backend
  issues it as a vendor-type, device-recipient control transfer; an IN transfer returns at most the gated length.
- The platform limits a product has to know (driver binding, device permissions, blocked interface classes, a new
  permission after re-enumeration, the device controls reset and set configuration that are unsupported on Windows) and
  their errors are in [USB.md](USB.md).
- A held interface is refused (P35): when an operating-system driver holds the declared interface, the claim fails
  as busy and the opener returns `IoError::InterfaceHeld` (code `interface-held`, the message names the interface)
  before any frame. rigpack never detaches a driver: the internal device trait and `UsbOperation` have no detach
  operation, the system backend claims only with the plain claim of `nusb` (a unit test reads its source and refuses
  any detach call), and the fake backend shows the interface still held after the refusal. A refusal leaves nothing
  behind: a later `open` on the same opener claims the interface once it is free.
- An observed endpoint (P36): when `usb.observed_endpoint_in` is declared (schema 0.3.7), the transport collects the
  packets that have arrived on that IN endpoint after every send and receive, without waiting and without moving the
  session clock. Each packet is an `Observation` (endpoint, clock time, bytes) in a log that the opener owns
  (`UsbOpener::observations`; transports of one opener share it, also after re-enumeration). The log is apart from the
  protocol: observed bytes never reach a receive, a machine step, a recorded transcript, a capture or a result, and an
  error on the observed endpoint only stops the observation of that transport. The CLI debug capture (`--capture`)
  holds each observed packet as a line `<ms> observe <endpoint> <hex>` (R13.13): `PacketTransport::observed` hands the
  packets collected since the last call to the capture tap, which writes them after the operation. `parse_capture`
  skips the line, so a replay and `capture decode` never see it; without an observed endpoint the capture is unchanged.
- Purge and reset (P21, P22): a sequence may declare `purge` (schema 0.3.8). The session core carries it out on a stream
  link as a drain receive followed by the typed `Control::Purge`, and a declared `reset` as modem lines off and on plus a
  settle sleep. None of them sends a frame or passes the gate; the drained bytes are kept in the session end and in a
  capture. The serial transport also sets the pack's flow control when it opens.
- Diagnostic, prepared and record reads (P40, P41, P46): `diagnostic_read`, `prepared_read` and `record_read` (schema
  0.3.20) are three read declarations with their own sans-IO machines in `rigpack-proto`. Every frame of them is an entry
  of the pack's `read_allowlist`, the driver runs them on the one session core with `run_session`, and the read-path gate
  admits them like any other read frame. A diagnostic blob is saved in the backup folder apart from image backups; a
  record read saves nothing; the read mode `prepared` takes the image size from the prepare answer, and with schema 1.1.0 it can enter and leave a declared mode and repeat a failed block read. The CLI has
  `read-diagnostic` and `read-record`, the MCP read-only tier `radio_read_diagnostic` and `radio_read_record`, Python
  `read_diagnostic` and `read_record`; wasm and JS know the mode names `prepared` and `prepared-announced` (the same read, with the size that the prepare answer announces as the expected size, R8.11).
- The read-only file session (P42): `file_session` (schema 0.3.23) declares open, count, entry, optional select, chunk and
  close steps; `FileSession` in `rigpack-proto` lists the entries or exports one in chunks, with pack hooks. The driver
  (`Driver::files`, `driver/files.rs`) runs it as a side read on the one session core behind the read-path gate and
  stores an export in the caller's folder under the entry's name; a delete or a write is refused with
  `file-change-refused` before anything is opened. The CLI has `files list|export`, the MCP read-only tier
  `radio_files_list` and `radio_files_export`, Python `files_list` and `files_export`; wasm and JS have none of them.
- Device info (P47): `device_info` (schema 0.3.21) declares named, typed entries (ASCII or UTF-16LE text, `uint` of 1 to 4 bytes, `bytes`) taken from records of the record read, each with an optional `private` flag. The sans-IO decoding is in `rigpack-proto` (`device_info.rs`); the read is in `rigpack-io` (`device_info.rs`), outside the driver: it reads each needed record once through the public record read, so it uses only the read-allowlist entry of the record read and changes no gate, write policy or driver. Private entries are left out of the result (their names are listed) unless the caller asks. Their bytes are replaced with the placeholder byte in every recording (transcript recorder, debug capture, wire log) whether or not they were asked for: the tap counts the received bytes from the first byte after the request of a record that holds a private entry (`PrivateMask`), and a recorder keeps each span as a redaction of kind `private` (transcript schema 0.1.3). The CLI has `device-info` (`--include-private`, `--wire-log`), the MCP read-only tier `radio_device_info` (`include_private`), Python `device_info`. A record read of a record that holds a private entry is refused in the shells.
- An interface and endpoint table (P51): `usb.layouts` (schema 0.3.19) adds product ids of the vendor id, each with its own
  interface and bulk endpoints; the top-level fields stay the row of `match.product_id`. The opener finds the device by
  the vendor id and any product id of the table, and refuses a device of the vendor id whose product id has no row
  (`usb-layout-mismatch`, the device is never opened). After the open, and before any configuration, claim, reset or
  transfer, it reads the device descriptor (`UsbDevice::layout`, on the nusb backend from the active configuration) and
  checks the row's interface and its bulk OUT, bulk IN and observed IN endpoints; any difference is the same error. On a
  composite device only the row's interface is claimed, an OS driver on another interface is left alone, and a reset
  (which resets every interface) is refused.
- Padded requests (P38, schema 0.3.22): an allow entry of the gate may name `request_framing`, the key of a `fixed_padded`
  framing of the pack. The entry then admits only a frame of that framing's size with a valid length, pure pad bytes up
  to the checksum and the sum8 of the declared coverage; its match, opt-in, targets, bounds and refinement decide on the
  valid bytes, and deny entries are checked against the whole frame and the valid bytes. The gated frame is the whole
  padded frame. The member comes only from the compiled-in protocol; the Rust gate loader and the Python twin refuse the
  same bad uses, and the driver does not change.
- A small internal backend trait carries every device call. `nusb_backend.rs` is the only file that forwards to `nusb`
  (excluded from the coverage floor); `fake.rs` serves the tests and the integration tier.

The settings come from the optional `usb` object of `protocol.json` (schema 0.3.0, `UsbSettings` in `rigpack-proto`).

`PacketStream` (`crates/rigpack-io/src/packet_stream.rs`, not behind the feature) is a `StreamTransport` over any
`PacketTransport`: a stream protocol runs over a USB bridge through it. A send is the gated frame as one packet,
unchanged; a receive strips the pack's `usb.in_header_bytes` from each IN packet (schema 0.3.3), skips empty and
header-only packets and refuses a shorter one (`short-packet`). Controls and vendor requests pass through. The one
session loop gates the vendor requests of every control with the session's gate before it performs any of them
(`docs/SAFETY.md`).

`GattTransport` (`crates/rigpack-io/src/ble.rs`, ADR 0037, not behind a feature) is a `PacketTransport` over a small
`GattBackend` trait that a Bluetooth stack implements: one written characteristic value, and one notification or
indication, is one packet. It checks at open that the backend offers the declared service and characteristics with
their kinds and an MTU of at least the declared minimum (`protocol().ble()`, schema 0.3.28). A send writes the gated
frame as consecutive slices of at most the negotiated MTU minus 3 bytes, with nothing added; the pack's framer puts
replies back together. `GattFake` is the fake peer of the tests, scripted by a packet transcript on the virtual clock.
A product or a shell hands the driver its links through `GattOpener`, and `Driver::identify_gatt`, `read_gatt` and
`write_gatt` wrap each backend in a `GattTransport` for the pack's declared `ble`, with a receive of at most 514 bytes.
They keep the one session core and the rule order of the USB packet entries; there is no second loop.
`GattPeerOpener` is the opener over fake peers for tests.
RFCOMM needs no code: it is a serial port, so it runs over the stream transport with the pack's length-prefixed framer.
The browser backend is `webBluetooth` of rigpack-js (`packages/rigpack-js/src/radio/webbluetooth.ts`, ADR 0038): a
TypeScript packet transport over `navigator.bluetooth`, which slices at the declared minimum MTU minus 3 unless the host
passes a larger `mtu`; `radios()` carries the pack's `ble` declaration in the packet link. A radio whose pack declares
`ble` without `usb` has a packet link with `ble` alone: the wasm `Session` runs it over the GATT step cores of
`driver::step`, whose open step asks for 514 bytes, `webUsb` refuses it and the UI offers it only as a Bluetooth entry.
A pack with both keeps its USB receive size, which `webBluetooth` does not use. A native backend is a
follow-up. Unsolicited frames that a pack declares in `events` are set aside
by the shared machine core (`Core`, `Machine::take_events`), never as an answer, a stray or a deadline.

The session core takes them after every session of an identify, read, write or restore run and keeps one list in arrival
order (`RadioEvent`: session name, event id, arrival time on that session's link clock, frame). `Driver::take_events`
and the session core's `Core::take_events` hand it out. Every report of these runs carries it as `events`, and so does
their driver error (machine results schema 0.1.21, MCP results schema 0.1.17); other runs carry no such member. The
list is information only.

A session that unlocks (schema 0.3.33) and also subscribes (ADR 0040 WP-E2) runs its frames in one order: unlock,
subscribe, data, cancel, re-lock, leave. The session core sends the unlock before the machine starts, so before every
subscribe frame; it sends every cancel frame before the re-lock and the re-lock before any leave frame; after a
disconnect it sends no re-lock.

The unlock secret is redacted in every output (ADR 0040 WP-A3, `docs/SAFETY.md`): the admitted unlock frame (`GatedFrame`,
`rigpack-proto` `gate/frame.rs`) carries the byte ranges of the secret field and of the checksums over it (computed from the
layouts by `UnlockEntry::secret_ranges`), and the taps and fakes of `rigpack-io` overwrite them with the placeholder byte
and record them as redactions of the kind `secret`, without ever holding the secret.

## Serial rate search and rate change

`Driver::search_rate` (`rigpack-io`, `driver/search.rs`) finds the line rate of a radio from the pack's optional
`rate_search` (schema 0.3.2): one line per candidate rate, a bounded number of probes from `DriverPack::probe_machine`
on each, every probe frame on the read-path gate of the empty session. Inside a session a block-clone machine may change
the rate after its ident (`rate_change`): the order rule of `Action` then allows one `Configure` after the first `Send`,
directly after the accepted rate-change answer and before the next `Send`, and the session loop applies it in batch
order when the pack declares its rate (`configure-rate` otherwise, `docs/SAFETY.md`).

## The credential frame class, the per-run secret and the unlock order

A radio that wants a secret before it talks declares an `unlock` entry (schema 0.3.31) and, from schema 0.3.33, a
`credential_allowlist`: a third gate section next to `read_allowlist` and `write_set`. A credential entry admits only the
unlock or the re-lock frame of its unlock entry, on a path of that entry, and only in a gate that the run built after the
caller supplied a secret (`Gate::new_with_secret`, `rigpack-proto` `gate/credential.rs`). That constructor takes the secret
as proof and never reads it: the gate holds a marker, no value. Without the marker every credential frame gets the
ordinary refusal "not admitted", so no refusal kind was added, and deny entries still win. A frame that sets or changes a
secret matches no rule of any section and is refused on both paths.

The secret is one explicit per-run input of the driver (`Driver::with_secret`, `rigpack-io` `driver/unlock.rs`). It lives
in the kit type `SecretValue`, which has a fixed Debug placeholder and no text conversion, and it is dropped when the run
ends. The pack never sees it: `DriverPack` supplies the unlock frame without the secret, the re-lock frame and the check
of the answers (`unlock_frame`, `relock_frame`, `accepts_unlock_answer`, `accepts_relock_answer`), and the kit fills the declared
field with the encoding and pad and recomputes the declared checksum. Pack hooks take no secret type.

The order inside a run: before anything opens, the driver checks the secret against the slot (`secret-missing`,
`secret-invalid`); a secret for an identity with no applicable unlock entry is dropped at once. Every session on a declared
path then starts with one unlock exchange through that session's marked gate, before the first frame of the pack's machine
(a backup read, a write session and a read-back each carry their own). The pack's check judges the answer; a refusal, a
missing or late answer or a dropped link ends the run with `unlock-refused`, with exactly one unlock frame sent and no
retry. An entry with a re-lock sends one re-lock frame at the end of the session's data work, after success, failure or
interrupt but not after a disconnect, and before the leave frame; a refused re-lock ends the run with `relock-failed`. The
machine core and the session core never repeat a credential frame in a block-read retry or after a reconnect. Identify
runs without an unlock. The shells hand the secret over per run (P63, ADR 0040 WP-A4): the CLI `read` and `write` take it from the one source the run names (`--secret-prompt`, `--secret-stdin`, `--secret-env NAME`; no value option, no default variable, no file), Python takes `secret` or `secret_env`, the wasm/JS `read` and `write` take the option `secret` and give it to the session core (`Core::with_secret`), and the MCP server takes none and refuses a read, write or restore whose identity has a required unlock slot before any port opens (`rigpack-cli` `secret.rs`, `mcp.rs`). The reasons and limits are in `docs/SAFETY.md`; the made-up locked toy radio is in
`conformance/toypacket/unlock/`.

## The driver and the session loop

`rigpack-io` has one session core, with `run_session::<P>` (`driver/session.rs`) as its native pump: one machine, one gate path,
one `Identity`, over a `SessionLink` (`StreamLink`, `PacketLink`), with the gate of `pack_gate::<P>`
(`Gate::<P>::new(path, &P::session(identity))`). A write-path session needs a `SavedBackup`, which only `save_backup`
creates. The driver is built with `Driver::<P>::new(options)` and names its backup files with `GatePack::ID`. Its
entries all run on that loop: `write` and `write_packets` (backup, write, read-back), `read` and `read_packets` (read
and save the image of a radio of an expected identity) and `search_rate` (ADR 0014, `docs/SAFETY.md`).

The diagram shows the frame path. A machine returns plain frame bytes. Only the gate turns them into a gated value, and only that value reaches a transport. The driver entries and the wasm/JS `Session` all run on the one session core; `run_session` is its native pump. No second path leads from a machine to a transport.

```mermaid
flowchart LR
    driver["driver entries"]
    session["wasm/JS Session"]
    core["session core of rigpack-io (native pump: run_session)"]
    machine["machine"]
    gate["gate"]
    transport["transport"]
    driver --> core
    session --> core
    core --> machine
    machine -->|plain frame bytes| gate
    gate -->|gated value| transport
```

The next diagram shows the order of a live write, as the driver table of [SAFETY.md](SAFETY.md#the-driver) states it. Without the live flag the run ends after the dry-run plan and opens nothing.

```mermaid
sequenceDiagram
    participant Caller
    participant Driver
    participant Radio
    Caller->>Driver: write request
    Note over Driver: no live flag: dry-run plan, nothing opened
    Note over Driver: live flag and backup folder checked before any open
    Driver->>Radio: backup read on a read-path session
    Radio-->>Driver: backup image
    Note over Driver: model, firmware and size checks, before the backup save
    Note over Driver: backup saved
    Note over Driver: image policy approves the image
    Driver->>Radio: write session
    Driver->>Radio: reconnect
    Driver->>Radio: read-back on a fresh read-path session
    Radio-->>Driver: image
    Note over Driver: comparison with the approved image
    Driver-->>Caller: result
```

## Schema versions and the 1.0 freeze

Since 1.0 the kit schemas are frozen at major 1 (ADR 0041). The frozen record `spec/schema/frozen.json` holds the version
and sha256 of every schema. A schema change after 1.0 is one of four classes, and the class sets the version bump (the
semver rule of ADR 0005, which ADR 0041 keeps): editorial or no-op (patch), additive optional property (minor), new
definition (minor) and breaking (major). The owner approves every schema change after 1.0, whatever its class, through an
approval line in the frozen record, and the freeze check (`tools/check_schema_freeze.py`) enforces the record. The details
are in [Schema versions](DEVELOPMENT.md#schema-versions) of the development guide.
