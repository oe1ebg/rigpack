# 0025. WebAssembly binding: a library over a kit, the test product's package and no radio access in 5e1

**Status:** accepted (owner, 2026-11-27); the line "No radio access" and the dependency list of the line "Split" are superseded in part by [ADR 0028](0028-radio-sessions-in-the-js-binding.md); the line that the 11 functions marked `available` are exported and the planned functions and the dictionary's `machines` are absent is superseded in part by [ADR 0030](0030-ui-shell.md) for the six edit functions and by [ADR 0031](0031-binding-api-completion.md); the open point on the package name and scope for GitHub Packages is answered by [ADR 0029](0029-releases.md): rigpack publishes no kit npm package; loading the module from the package's own folder when the package is imported is superseded by [ADR 0036](0036-js-packages-as-git-dependencies.md)
**Date:** 2026-11-25

## Context

SPEC R12 asks for a JavaScript binding next to the CLI and the Python binding. The seed has one: a crate `jayt-wasm` that
compiles the core to WebAssembly with wasm-bindgen, and a package `jayt-js` with the file functions, the protocol
machines as classes, two serial transports and a browser test tier. rigpack differs in three ways.

Products add packs at compile time, so the module must be built by a product from its own crate. The Python binding is
a library over `rigpack_cli::Product` (ADR 0024). `rigpack-cli` pulls in `rigpack-io`, `serialport`, `nusb`, `tokio` and
`rmcp`, and none of them targets `wasm32-unknown-unknown`. And a radio session runs on the one public loop
`rigpack_io::run_session` (SAFETY invariant 5); machines and transports for JavaScript are the work of 5e2 under ADR 0013,
not of this change.

The change is the first part (5e1) of the JavaScript shell: the file functions, the first pnpm workspace and the test
product's package.

## Decision drivers

- One session loop, and no JavaScript path that builds, receives or sends frame bytes (G3, R10) until the radio layer is
  decided.
- Nothing at run time supplies a pack, a spec, a dictionary, an allowlist or a gate rule (invariant 8).
- The file API needs only the kit, so the module should compile for `wasm32-unknown-unknown` without the shell's crates.
- The test product proves the binding over both synthetic packs in CI.
- `unsafe` only in generated glue; few new dependencies; every type generated from the schemas and the dictionary.

## Considered options

1. **A. A library over a static `rigpack_codec::Kit`** (chosen): `rigpack-wasm` holds the conversions and a plain-data
   core; a product crate declares its kit and hands it over.
2. **B. A library over `rigpack_cli::Product`, as the Python binding.** Rejected: `rigpack-cli` and `rigpack-io` do not
   target wasm32 (a serial port, USB, tokio and an MCP server), and the file API does not need them. Leaving them out
   also guarantees that 5e1 has no radio path.
3. **C. The seed's machines in 5e1.** Rejected: the machines and their transports belong with the radio layer of 5e2
   (ADR 0013), where the gate and the one session loop are settled for JavaScript. A machine here would bypass them.
4. **D. A second module variant without the write path (the seed's web build).** Rejected for 5e1: there is no write
   path in the module at all, so there is nothing to leave out.
5. **E. An optimisation step (wasm-opt) after wasm-pack.** Rejected for now: the optimiser (binaryen) is not a pinned
   tool of rigpack, and wasm-pack's own step would download an unpinned one.

## Decision

- **Split.** `crates/rigpack-wasm` (`publish = false`, an rlib) is a library over a `&'static rigpack_codec::Kit`. Its
  `api` module is a plain-data core (bytes, `serde_json::Value`, a binding error `{kind, message, offset?, region?}`) with
  native unit tests; `lib.rs` is the wasm-bindgen glue and converts values and nothing else. The kit is set once with
  `init(&'static Kit)`: the same kit again is accepted, a different one is refused, and a call before `init` is an
  `internal` error. Its dependencies are `rigpack-spec`, `rigpack-codec`, `serde`, `serde_json`, `wasm-bindgen`, `js-sys`
  and `serde-wasm-bindgen`.
- **Test product.** `products/testkit/wasm` (`rigpack-testkit-wasm`, a `cdylib`, never released) declares one static kit of
  toyclone and toypacket and hands it to `init` from a `#[wasm_bindgen(start)]` function. No function, environment
  variable, file or JavaScript argument supplies a pack, a spec or a rule.
- **Package.** `packages/rigpack-js` (ESM, strict TypeScript, private) builds a product crate that is named when the
  build runs (`node scripts/build-wasm.mjs <crate>`; `pnpm run gen:wasm` passes the test product's) with wasm-pack into
  `wasm-pkg/`. A product in another repository runs the same script on its own crate.
- **Functions.** The 11 functions that `spec/dictionary/binding_api.json` marks `available`, in camelCase (`export` is
  `exportDocument`). Required arguments are positional; optional ones are properties of a trailing options object, whose
  names are checked (an unknown one is a `request` error). `build` takes `{template, to, force}`; `convert` takes
  `{template, model, params, force}` as in ADR 0024. A built file is checked and refused (`refused`) on errors unless
  `force`; the result holds the facts and `data: Uint8Array`. Planned functions and the dictionary's `machines` are absent.
- **Errors.** One class `RigpackError` with `kind`, `offset` and `region`. `ERROR_KINDS` is generated from the dictionary.
  The glue throws a plain object; anything else, including a trap of the module (a Rust panic), becomes `internal`, and a
  trap may leave the module unusable.
- **Types.** Generated, never copied: json-schema-to-typescript over `spec/schema/`, and a small generator that turns the
  dictionary into the error kinds, the shapes, the options and the option-name table. The output is not committed.
- **No radio access.** No machine, no transport and no function that sends or receives frame bytes, in the glue or in the
  package. The package has one export, `.`, and no dependencies or peer dependencies. A test checks the manifests and
  the sources. ADR 0013 stays the rule for 5e2.
- **No wasm-opt step.** The crate's manifest turns wasm-pack's own optimiser off; the build script runs no other.
- **Dependencies.** Rust: `wasm-bindgen =0.2.129`, `js-sys =0.3.106`, `serde-wasm-bindgen 0.6.5` (owner-approved, at jayt's
  versions). JavaScript dev tools at jayt's versions: typescript, vitest with its v8 coverage and vite, eslint with
  typescript-eslint, `@types/node`, json-schema-to-typescript, and pnpm 12.15.0 (already pinned in
  `tools/build_deps.json`). `vite` 8.3.7 is a devDependency of `packages/rigpack-js`: it is the peer that vitest requires, and
  the workspace does not install peers by itself (`autoInstallPeers: false`). The owner approved it on 2026-11-25.
  wasm-pack downloads the wasm-bindgen CLI that matches `Cargo.lock`.
- **Unsafe.** `rigpack-wasm` and `rigpack-testkit-wasm` set `unsafe_code = "deny"` (the macros of wasm-bindgen expand to
  unsafe code) and rigpack-wasm allows it once, in `lib.rs`, for the generated glue. No unsafe code is written by hand. The
  workspace keeps `forbid`.

## Consequences

- Good: the module has no radio code at all, and it does not compile the shell's crates.
- Good: the file functions of Python and JavaScript are the same functions over the same kit, and the same dictionary
  describes both.
- Good: the module is as small as the file API needs.
- Bad: the plain-data core of `rigpack-wasm` and the one of `rigpack-py` are similar. A shared crate could hold it.
- Bad: JavaScript cannot drive a radio yet; 5e2 adds a radio layer beside this one.
- Bad: the module is not optimised; the size is what wasm-pack's release profile gives.
- Open: the package name and scope for GitHub Packages (R17), and how a product in another repository runs
  `build-wasm.mjs` on its own crate.
