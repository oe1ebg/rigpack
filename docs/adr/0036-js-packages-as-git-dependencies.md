# 0036. The JS packages as git dependencies of a product

**Status:** proposed
**Date:** 2026-12-05

## Context

Issue 164: a product in another repository (jayt, a later Hytera product) must use `rigpack-js` and `rigpack-ui`.
ADR 0029 decided that rigpack publishes no npm package until a product needs one and left a follow-up open: how pnpm
consumes the packages. The Cargo side is settled: a product depends on the kit crates through git dependencies at one
commit (ADR 0029).

Three facts of ADR 0025 stop a product today:

- The package loads its WebAssembly module when it is imported, from its own `wasm-pkg/` folder (a top-level await). A
  product's module is built from the product's own crate, so the package cannot know where it is.
- The build script writes into the package's own folder, and the type generator reads only the kit's schemas and writes only
  into the package.
- The package has no runnable JavaScript in a checkout: `dist/`, the generated types and the module are build output.
  `rigpack-ui` names `rigpack-js` as `workspace:*`, which a product outside the workspace cannot resolve.

## Decision drivers

- One commit ties the Rust and the JavaScript side of a product to the same kit. The pin must be the same commit.
- No token, registry or release step for a product's install or CI (the repository is public, ADR 0034).
- The package stays product-neutral: no pack, spec or rule comes from a caller.
- A product's CI needs exactly the dev tools the kit already pins (`tools/build_deps.json`), nothing unpinned.

## Considered options

A. **A pnpm git dependency on a package sub-path at the pinned kit commit**, for example
   `github:<owner>/<repo>#<commit>&path:packages/rigpack-js`. Same commit as the Cargo git dependencies. Pro: one pin,
   no token, no publish. Con: the install builds the package (a `prepare` script), which needs the pinned dev tools and a
   pnpm setting that allows the build.
B. GitHub Packages. Rejected: installing needs a token, also in every product's CI, even for a public repository.
C. npmjs. Rejected: it is a public release that needs an owner go each time (AGENTS.md), and the package version would
   replace the commit as the link to the Cargo git dependencies, so the one-commit link of ADR 0029 breaks.
D. A tarball attached to a GitHub release. Rejected: it adds a release step and a second pin next to the commit.

## Decision

Option A. Nothing is published.

- **ADR 0029 still holds.** "No npm package until a product needs one": rigpack publishes no package, and both packages
  stay `private: true`. The package names stay `rigpack-js` and `rigpack-ui`.
- **The out-of-workspace wasm build.** The product crate is a `cdylib` that depends on the kit crates through Cargo git
  dependencies at the same commit. It declares its static kit and hands it over from a `#[wasm_bindgen(start)]` function,
  as the test product does. It pins `wasm-bindgen` to the exact version that the kit's workspace manifest pins, and turns
  wasm-pack's optimiser off in its manifest. It is built with the package bin `rigpack-build-wasm` into a directory the
  product owns. wasm-pack and the rustup target `wasm32-unknown-unknown` are the product's pinned dev tools, at the kit's
  versions.
- **Module hand-over: `initRigpack(glue, source?)`.** The main entry no longer loads a module when it is imported. The
  product builds its crate and hands the generated glue to `initRigpack` once (Node: the module's bytes as `source`;
  browser: a URL, or nothing for the glue's own location). The module is bound once; the same glue again resolves, a
  different one is refused. Every function called earlier throws a `RigpackError` of kind `internal` that names
  `initRigpack`. Reason: the package cannot know the product's module, and an explicit call keeps import free of
  side effects and of file reads. The function takes no pack, spec or rule argument (AGENTS.md).
- **Runnable JS: a `prepare` build.** A git dependency is installed from the tracked tree, which holds no build output.
  A `prepare` script runs the type generator and `tsc`, with the exactly pinned dev tools of the package. It never runs
  wasm-pack and never needs a product crate. It also places a copy of the kit schemas and the binding dictionary in the
  package (`kit/`), because an installed package has no `spec/`. Reason: it is the one step that turns the tracked tree
  into what `exports` names, without a registry and without a second build path.
- **The `rigpack-ui` peer is a plain range (`*`).** The commit pin, not a version range, ties the two packages together,
  and `workspace:*` cannot be resolved outside the workspace. The workspace keeps `workspace:*` as a dev dependency.
- **Product type generation: `rigpack-gen-types --config <file>`.** The config has the fields of the package's own
  `types.config.json`. A `$ref` to the kit's id prefix resolves to the kit schemas (the repository's `spec/schema` in the
  workspace, the package's `kit/` copy when installed); a `$ref` to the product's `schemaIdPrefix` resolves to its
  `schemaDir`. Reason: a product's schemas reference the kit's, and the types must come from the schemas, never from a
  second copy.
- `rigpack-build-wasm <crate> [--out-dir <dir>] [--test-out-dir <dir>]` builds the module with the fake radios only when
  `--test-out-dir` is given.

## Consequences

- Once this ADR is accepted, it supersedes the part of ADR 0025 that loads the module from the package's own folder when
  the package is imported, and it answers the follow-up of ADR 0029 on how pnpm consumes the package (a sub-path at a
  commit). The status lines of ADR 0025 and ADR 0029 should name it then.
- A product install runs the kit's `prepare` build, so the product's pnpm settings must allow it (`allowBuilds` for
  `rigpack-js`), and the install pulls the package's pinned dev tools.
- Every in-workspace consumer of `rigpack-js` calls `initRigpack` with the test product's module. An integration test
  builds a test product outside the workspace, from a local git repository at one commit, offline.
- A product pins one commit for Cargo and pnpm. Moving the kit is a change of that commit in both manifests.
