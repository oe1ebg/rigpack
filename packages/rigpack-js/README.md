# rigpack-js

The file functions of a rigpack kit for JavaScript: one Rust core compiled to WebAssembly behind plain functions. Files
are `Uint8Array`, documents and results are plain objects, and every type is generated from the kit's schemas
(`spec/schema/`) and its API dictionary (`spec/dictionary/binding_api.json`). The package is private and not published.

The packs in the module are the ones the product compiled in. This repository's test product holds the two synthetic
packs, toyclone and toypacket. No pack, spec or rule is loaded at run time: nothing a caller passes can add one.

There is no radio access in this package: no machine, no transport and no function that sends or receives frame bytes.

## Functions

```ts
import { detect, check, exportDocument, build, convert, diff, dump, regions, info, documentToYaml, documentFromYaml } from 'rigpack-js';
```

| Function | Result |
| --- | --- |
| `detect(bytes)` | the format of a file, by content |
| `check(bytes, { strict })` | the findings of the check rules; with `strict` `ok` is true only when there are none |
| `info(bytes)` | the facts of a file |
| `exportDocument(bytes, { lossless })` | the document of a file |
| `build(document, { template, to, force })` | the bytes of a file (`data`), with the facts of its build and check |
| `convert(document, toPack, to, { template, model, params, force })` | the same for another pack or format |
| `diff(old, new)` | the differences of two files |
| `dump(bytes, region, { decoded })` | one region, as hex or decoded |
| `regions(bytes)` | the regions of a file |
| `documentToYaml(document)` / `documentFromYaml(text)` | the YAML form of a document |

Required arguments are positional; optional ones are properties of a trailing options object. An unknown option name or an
argument of the wrong type throws a `RigpackError` of kind `request`. `build` and `convert` check the built file and
refuse it (kind `refused`) when the check finds errors, unless `force` is true. `convert` needs exactly one of `template`
and `model` (with `params`).

## Errors

Every failure is a `RigpackError` with `kind` (one of `ERROR_KINDS`, from the dictionary's `error_kinds`) and, for a parse
error, `offset` and `region`. Anything that is not an error of the core, including a trap of the WebAssembly module (a Rust
panic), is kind `internal`. After a trap the module may be unusable; load it again.

## Build

```sh
pnpm install --frozen-lockfile
pnpm -r build     # wasm-pack on the product crate, the generated types, tsc
pnpm -r lint
pnpm -r test              # type check and the unit tier (data-free)
pnpm -r test:integration  # the conformance corpus through the built package
```

`scripts/build-wasm.mjs <product crate>` builds the module from the crate that declares the product's static kit and hands
it to `rigpack-wasm`; `pnpm run gen:wasm` passes the test product's crate. It needs wasm-pack and the
`wasm32-unknown-unknown` target (`uv run tools/install_dev_tools.py`, docs/DEVELOPMENT.md). The generated `src/generated/`
and `wasm-pkg/` are build output and are not committed.
