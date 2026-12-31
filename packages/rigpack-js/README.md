# rigpack-js

The file functions of a rigpack kit for JavaScript: one Rust core compiled to WebAssembly behind plain functions. Files
are `Uint8Array`, documents and results are plain objects, and every type is generated from the kit's schemas
(`spec/schema/`) and its API dictionary (`spec/dictionary/binding_api.json`). The package is private and not published.

The packs in the module are the ones the product compiled in. This repository's test product holds the two synthetic
packs, toyclone and toypacket, and toypacket's Bluetooth-only variant toypacketble. No pack, spec or rule is loaded at run time: nothing a caller passes can add one.

There is no radio access in this package: no machine, no transport and no function that sends or receives frame bytes.

## Use

The package carries no module: a product builds its own crate and hands the generated glue to `initRigpack(glue, source?)`
once, before any other call (ADR 0036). Importing the package loads nothing and reads no file. `source` is the module's
bytes (Node) or a URL (a browser); without it the glue uses its own location. The same glue again resolves, a different one is
refused, and every function called earlier throws a `RigpackError` of kind `internal` that names `initRigpack`.

```ts
import { readFile } from 'node:fs/promises';
import * as glue from './module/rigpack_wasm.js';
import { initRigpack, specVersion } from 'rigpack-js';

await initRigpack(glue, await readFile(new URL('./module/rigpack_wasm_bg.wasm', import.meta.url)));
console.log(specVersion());
```

## Functions

```ts
import { detect, check, exportDocument, build, convert, diff, dump, regions, info, documentToYaml, documentFromYaml } from 'rigpack-js';
```

| Function | Result |
| --- | --- |
| `detect(bytes)` | the format of a file, by content |
| `check(bytes, { strict })` | the findings of the check rules; with `strict` `ok` is true only when there are none |
| `info(bytes)` | the facts of a file |
| `exportDocument(bytes, { lossless, options })` | the document of a file |
| `build(document, { template, to, force, options })` | the bytes of a file (`data`), with the facts of its build and check |
| `convert(document, toPack, to, { template, model, params, force, options })` | the same for another pack or format; `options` are the pack options of the target pack (an unknown name or value is a `request` error) |
| `diff(old, new)` | the differences of two files |
| `dump(bytes, region, { decoded })` | one region, as hex or decoded |
| `regions(bytes)` | the regions of a file |
| `documentToYaml(document)` / `documentFromYaml(text)` | the YAML form of a document |
| `documentSchema(format, { lossless, pack, layout })` | the generated JSON Schema (draft 2020-12) of the documents a format exports, from the pack's dictionaries |
| `validateDocument(document, { lossless, pack, format })` | check a document against that schema: `valid` and each violation's JSON Pointer `path`, `keyword` and `message` (no message repeats a value of the document) |
| `dictLookup(key, { limit, pack })` | the dictionary entries whose key or identifier is `key` (`limit` 1 to 200, default 50) |
| `dictSearch(query, { limit, pack })` | the entries that contain every word of the query |
| `specVersion()` | the versions of the kit, its schemas and the packs |
| `classifyPorts(ports)` | the class of each described serial port (`programming`, `candidate`, `excluded`, `unclassified`) under the packs' port rules; no USB id in the result |
| `linkSettings(pack)` | the serial settings of a pack's link (`unsupported` for a pack without a serial transport) |
| `commandDescribe(pack, frame)` | what a command key or a hex frame means, with the read and write gate verdicts (empty session) |
| `channelLists(pack)` / `channelsGet(document, list, { template })` / `settingsGet(document, { setting, template })` | the lists of a pack, the live entries of a list with its columns, the settings of a document; a column or setting carries the optional presentation keys `label`, `display_unit`, `display_format`, `group` and `order` when its field declares them |
| `channelsSet(document, list, slot, values, { template })` / `channelsDelete(document, list, slots, { template })` / `settingsSet(document, setting, value, { template })` | change a document; the result holds the edited document and the edited file under `data`, or the refusal (the input is not changed) |
| `channelsAdd(document, list, values, { at, template })` | add one entry from the values and the dictionary defaults, at the next free place or at `at` (a slot, a position or an id, as the list is addressed) |
| `channelsDuplicate(document, list, slot, { at, template })` | add a copy of a live entry |
| `channelsMove(document, list, slot, to, { template })` | move a live entry to another place; references follow or stay as the dictionary declares |
| `channelsSetMany(document, list, items, { template })` | change several live entries in one atomic step; each item is `{ slot, values }` and all are applied, or none |

Required arguments are positional; optional ones are properties of a trailing options object. An unknown option name or an
argument of the wrong type throws a `RigpackError` of kind `request`. `build` and `convert` check the built file and
refuse it (kind `refused`) when the check finds errors, unless `force` is true. `convert` needs exactly one of `template`
and `model` (with `params`).

## Radios: identify, read and write

`radios()` lists the radios the product registered at compile time, each with its link (a serial line or USB). 
`identify({ radio, transport, signal? })` asks the radio who it is; `read({ radio, model, secret?, transport, backup, onProgress?, signal? })` reads its
image and returns the read result with an `image` (`Uint8Array`). Both run the one session core of rigpack-io through an
async pump that holds no rule; there is no live get or set and no capture.

`read` and `write` take an optional `secret` (a string; ADR 0040 WP-A4): the secret of this run only, for a product whose unlock entry covers the radio. The
core checks it before anything opens (`secret-missing` without it where the slot is required, `secret-invalid` for the wrong length or encoding), uses it only to
fill the declared unlock field and drops it at the run's end. It is never part of a result, an event or an error, nothing is remembered for a later run, and it
widens no gate. A value that is not a string throws a `request` error before any session is created. `identify` takes none.

`identify`, `read` and `write` take an optional `signal` (an `AbortSignal`). While it is aborted the pump answers each progress
step of the core with `interrupted`, and the core ends the run with the driver error `interrupted` (exit code 1) after sending
the radio's declared leave frame once; an identify returns no identity. A write aborted before its last write frame runs no
read-back; once the last write frame has gone out, the read-back runs to its end and a still aborted signal then ends the run
with `interrupted`. The pump sends nothing of its own.

`write({ radio, image, transport, live, backup, allBlocks, confirmVariant, allowUnverified, clone, allowSecretChange, operatorValues, expectedPlan?, secret?, onProgress?, signal? })` writes an image (a `Uint8Array`, the core's input
file; no function takes bytes to send). It is a dry run unless `live === true` (any other value, `1` or `'true'` included, is a
dry run). The core's order of rules decides everything: pack id, image checks, dry run, backup folder, a full backup read and
stored before any write frame, identity, size and firmware, the image policy, the gated write, then the read-back. A live write
needs a backup target as a read does (Node: `backup.dir` or the default folder; browser: only a granted directory handle that is
not in the origin-private file system, everything else ends with `backup-dir-missing` before anything is opened). The result is
the `dry-run`, `written` or `unchanged` report; a refusal throws a `RigpackError` of kind `driver` with the core's `code` and an
`exitCode` (3 read-back differs, 4 refused by the gate, model, variant confirmation, firmware, size or policy, otherwise 1: the CLI's table).
A radio whose model differs from the image's only in the variant fields that the product declares ends with `variant-confirmation-required` unless `confirmVariant === true` (any other value, `'true'` included, does not confirm); the dry run lists the declared `variants` of the image's model and `variant_confirmed`. The confirmation is per write and widens no gate.

A model that the product lists but has not verified ends with `model-unverified` after the backup read, before any write frame, unless `allowUnverified === true` (any other value does not allow). The flag is per write, is checked by the driver only and widens no gate. A model the product does not list (`model-unknown`) and a model whose declared allowance is false (`model-write-not-allowed`) stay refused with the flag. The dry run reports `model_status` and `allow_unverified`.

`clone === true` writes as a clone (P44): the product's declared radio-owned parts of the write kind `clone` are taken from the radio's backup as well, after the model checks and before the policy check, the write and the read-back. The option is per write and off by default; a product that declares no clone parts refuses it with `clone-not-declared`, also in a dry run. The result carries `preserve`: the chosen set, the write kind and each applied range and merge with its changed-byte count; the dry run lists the declared sets and the clone parts.

`allowSecretChange === true` lets, for this write only (P48), an image whose secret bytes differ from the radio's privileged backup be written (any other value does not). Without it such a write rejects with the driver error `secret-differs` (exit code 4) after the privileged backup read, before the backup is saved and before any write frame; the error names the secret view, the range and the layout region, never a byte value. The option is per write and off by default, reaches only the driver's secret guard and the reports, and widens no gate, allowlist, write set or image policy. The dry run lists the declared `secret_views` and `allow_secret_change`; the `written` report carries `secret_guard` (`checked`, `allow_secret_change` and the `differing` views). A product without a secret view is never refused by the guard.

`expectedPlan` (ADR 0044 S2) is the `plan_digest` of the dry run that the user confirmed (the `dry-run` result carries it). A live write builds its own plan and, when that plan has another digest, rejects with the driver error `plan-differs` (exit code 4) before the transport is opened: no backup read, no stored file and no frame. A dry run ignores the option. It must be a string (anything else is a `request` error), it is never kept for a later write, and it widens no gate. There is no restore with an expected plan.

`operatorValues` (P52) is a record of slot key to a safe non-negative integer or a decimal string: the operator values of this write only, for a product that declares slots for the image's identity. They are checked before anything is opened, also in a dry run (which lists the slots and the supplied values in `operator_values`): a missing required value rejects with `operator-value-missing`, a value that is not a decimal unsigned integer or lies outside the declared range with `operator-value-invalid`, a key the identity does not declare with `operator-value-unknown` (exit code 2). A value is filled into the declared field of a frame the product's write set already admits; it is never a permission and widens no gate, allowlist, write set or image policy. The `written` report lists the values used. Nothing is stored or remembered for a later write; there is no restore with values.

A live write also stores, with no option (P49), the exact payload that the write session sends and the plan of the write in the backup folder, after the backup and before the first write-path frame, and never overwrites them. The `written` and `unchanged` results carry `stored_payload` (`payload`, `sha256`, `size`, `plan`, `plan_sha256`). A different file already under the same name rejects the write with the driver error `payload-exists-different`, a store failure with `payload-io`, each before any write-path frame. A dry run stores nothing.

Transports: `nodeSerial(path, options?)` (Node; the optional peer dependency `serialport` >= 12, which this workspace does
not install), `webSerial(port)`, `webUsb(device)` and `webBluetooth(device, options?)` (browsers), with `requestPort()`,
`requestUsbDevice(radio)` and `requestBluetoothDevice(radio)`. A transport
of the wrong kind for the radio, an unknown radio and an unknown model are `request` errors before anything is opened. A
transport sends only a `SendFrame` that the pump took from a send step of the core: no `Uint8Array` is accepted. A
`SendFrame` or `VendorCall` can be taken only once: a second send or vendor call with the same object is refused with a
`TypeError` before any byte is written, on every transport, also when the first attempt failed.

Bluetooth (ADR 0038): a radio whose packet link has `ble` is reached over Web Bluetooth. A link with `ble` and no `usb`
is reached only that way: `webUsb` and `requestUsbDevice` refuse it. `requestBluetoothDevice(radio)`
opens the browser's chooser for the declared service. It needs a user gesture: call it first in the handler, before any
other awaited call. `webBluetooth(device, { mtu })` is a packet transport that writes the frame in slices of the MTU minus
3 bytes. The browser does not report the MTU, so it is the pack's declared minimum unless you pass a larger `mtu` (up to
517) that you know the device negotiates. The API exists in a secure context in Chromium-based browsers, not in Firefox or
Safari.

```ts
const device = await requestBluetoothDevice(radio); // in a click handler
await identify({ radio, transport: webBluetooth(device) });
```

A read stores a full backup first. In Node the folder is `backup.dir`, or the product's default folder (ADR 0022). In a browser
the only usable target is a `FileSystemDirectoryHandle` the user granted (`backup.handle`); the origin-private file system,
IndexedDB, a cache and downloads are refused, and so is no option: the read ends with a `driver` error of code
`backup-dir-missing` before anything is opened. A driver error has `kind` `driver` and its `code`.

## Errors

Every failure is a `RigpackError` with `kind` (one of `ERROR_KINDS`, from the dictionary's `error_kinds`) and, for a parse
error, `offset` and `region`, and for a driver error, `code`. Anything that is not an error of the core, including a trap of the WebAssembly module (a Rust
panic), is kind `internal`. After a trap the module may be unusable; load the page or process again.

## Build

```sh
pnpm install --frozen-lockfile
pnpm -r build     # wasm-pack on the product crate, the generated types, tsc
pnpm -r lint
pnpm -r test              # type check and the unit tier (data-free)
pnpm -r test:integration  # the conformance corpus through the built package, and the pump over the fake radios
pnpm --filter rigpack-js run test:browser  # headless Chromium (just browser-tier installs it), or the Playwright server
                                           # of PW_TEST_CONNECT_WS_ENDPOINT (just browser-server starts one in a container)
```

A product uses the package as a pnpm git dependency at the kit commit (docs/DEVELOPMENT.md, ADR 0036). Installing it runs the
`prepare` build: it copies the kit's schemas and the binding dictionary to `kit/`, generates the types and runs `tsc`; it
never runs wasm-pack. Two bins serve a product:

- `rigpack-build-wasm <crate> [--out-dir <dir>] [--test-out-dir <dir>]` builds the product's crate with wasm-pack into
  `--out-dir` (default: `wasm-pkg/` of the package). The module with the fake radios is built only with `--test-out-dir`.
- `rigpack-gen-types [--config <file>]` generates TypeScript types from JSON Schemas. Without `--config` it generates the
  kit's own types; a product's config has the fields of `scripts/types.config.json`, and a `$ref` to a kit schema id resolves to the
  kit's schemas. It needs `json-schema-to-typescript`, which the product lists in its devDependencies at the version of this
  package's devDependencies (an installed package has no dev tools).

The build makes two modules: the normal one in `wasm-pkg/` (in the package) and the test module with the fake radios in
`wasm-pkg-test/` (git-ignored, never in the package).

`scripts/build-wasm.mjs <product crate> --out-dir wasm-pkg --test-out-dir wasm-pkg-test` builds the module from the crate that declares the product's static kit and hands
it to `rigpack-wasm`; `pnpm run gen:wasm` passes the test product's crate. It needs wasm-pack and the
`wasm32-unknown-unknown` target (`uv run tools/install_dev_tools.py`, docs/DEVELOPMENT.md). The generated `src/generated/`,
`kit/` and `wasm-pkg/` are build output and are not committed.
