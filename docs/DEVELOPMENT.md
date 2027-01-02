# Development setup

Everything a developer machine needs to build, test and check this repository. There are two kinds of dependency:
**system tools** that you install once with your package manager, and **pinned dev tools** whose exact versions live in
`tools/build_deps.json` and that `just dev-tools` installs. A version already installed with
the same major version (the same minor version for 0.x) is accepted.

Development and the dev tests need Python 3.10 or newer, while the test product's wheel supports Python 3.9 or newer (abi3).

## System tools

| Tool | Why | macOS (Homebrew) | Debian/Ubuntu |
|---|---|---|---|
| rustup | the Rust toolchain pinned in `rust-toolchain.toml` | `brew install rustup` | the rustup installer or `apt install rustup` |
| uv | every Python tool in `tools/` (never `pip install` into the system Python) | `brew install uv` | the uv installer |
| just | the runbook (`just` lists the recipes) | `brew install just` | `apt install just` |
| Node.js (>= 26.0.0) | the JavaScript workspace (`packages/rigpack-js`) | `brew install node` | `apt install nodejs` |
| git, pre-commit | commits and the local hooks | `brew install git`. pre-commit runs through `uvx` (`just hooks`) | `apt install git` |

## Pinned dev tools (`tools/build_deps.json`, `just dev-tools`)

| Tool | Pinned | Why | Installed by |
|---|---|---|---|
| cargo-llvm-cov | 0.9.1 | Rust coverage and its floors | `cargo install --locked`, plus the rustup component `llvm-tools-preview` |
| cargo-deny | 0.20.2 | dependency policy: licences, advisories, bans, sources (`just audit`, `deny.toml`) | `cargo install --locked` |
| wasm-pack | 0.15.0 | builds `crates/rigpack-wasm` for `packages/rigpack-js` | `cargo install --locked`, plus the rustup target `wasm32-unknown-unknown` |
| pnpm | 12.15.0 | the JavaScript workspace | `npm install -g` |
| betterleaks | 1.10.1 | secret scan (`just secrets`, `tools/check_secrets.py`) | pinned release binary, SHA-256 checked, into `.local/bin` in the home folder (`--bin-dir` to change it) |

Adding a tool to either list is a dependency decision for the owner. A new pinned tool goes into `tools/build_deps.json` and
into the table above. A test checks that every pinned tool is listed here.

## The test runbook (`tools/ci.sh`)

`tools/ci.sh` takes `--integration`, `--coverage` and `--skip-text-checks`, in any order.

**Order and parallel steps.** The opening checks run one after another, and each must pass or skip before the next one
starts: deny list, no radio data, tracked paths, secret scan, action pins, ADR index and, last, rust toolchain. Only then
do the later steps start.
They run in parallel: tool tests, spec, fixtures, rust and dependency policy start together. python starts after rust
(one host build at a time in the cargo target directory), and with `--coverage` also after the tool tests, whose Python
coverage data its floor check reads. javascript starts after the tool tests, which read sources that its build generates.
Under the load cap the later steps run one after another instead, in the same order.

**Load cap.** `RIGPACK_CI_JOBS=N` (a positive whole number) caps every tool at N workers: cargo builds and test threads
(`CARGO_BUILD_JOBS`, `RUST_TEST_THREADS`), pytest (`-n N` instead of `-n auto`), vitest (`--maxWorkers=N`) and pnpm (one
workspace package at a time). The later steps then run one after another, so the cap holds for the whole run. A factory
gate run (`RCF_GATE_CHECK`, or `RCF_NESTED_SANDBOX` where the pack sets only that) is capped too: N is `RIGPACK_CI_JOBS`,
else the factory's `RCF_CHECK_JOBS`, else half the cores, and the run also lowers its own priority (`renice -n 10`).
`RCF_CHECK_JOBS` alone, outside a gate run, changes nothing. The run prints `load cap: N workers per tool` at the start. Without either variable,
interactive runs and GitHub CI keep full speed and the parallel steps. The cap exists so that the factory host stays
usable while a run checks rigpack (owner request, 2026-12-12).

**Rust toolchain.** The step runs `rustup toolchain install --no-self-update` (rustup 1.28 or later), which installs the
toolchain pinned in `rust-toolchain.toml` with the components that file names, and does nothing when they are there. It
runs alone before the parallel group because parallel installs of the pinned toolchain race in the rustup download
folder (a fresh CI runner has no toolchain yet). It does not install the target `wasm32-unknown-unknown`
(`just dev-tools` does). It is skipped with a note without `Cargo.toml`, without `rust-toolchain.toml` or without rustup
on `PATH` (a Rust from a package manager).

**Output and failure.** The heading and the whole output (stdout and stderr, both on stdout) of a later step are printed
as one block when it ends. The blocks always come in the order of the script, so a block can wait for an earlier, slower
step. A failure in an opening check ends the run at once. When a later step fails, no further step starts, the running
ones finish and are printed, and the run exits non-zero without `all steps done`.

**Timing summary.** Every run ends with one line per step that started, in the order of the script, with its time in
seconds and its result, then the total time. The results are `ran`, `skipped` (the step only printed a skip note) and
`failed`. A step that ran with one part skipped (for example without the browser tier) counts as `ran`.

**`--skip-text-checks`** skips six checks that do not depend on the platform: deny list, no radio data, tracked paths,
action pins, ADR index and the spec check. Each still prints its heading and a note that names the switch, and the deny
list then needs no secret. Every other step runs as without it, tool tests and fixtures included. The checks job still
runs the six checks; the switch is meant for the windows job, which repeats them (the workflow change is issue #293).

**Unattended javascript step.** It needs pnpm 12.15.0 and wasm-pack 0.15.0 (the pins of `tools/build_deps.json`), the
rustup target `wasm32-unknown-unknown` and Node.js as `engines` in `package.json` asks. Without pnpm or wasm-pack it is
skipped. With both, a missing target or a too old Node.js fails the step before the build, with the command that installs
it. Its commands have stdin closed and the install uses `--frozen-lockfile`. The step turns off automatic git
maintenance (`maintenance.auto`, through `GIT_CONFIG_*`) for its commands: a detached repack can remove objects of a test
repository while it is cloned. The browser tier and the UI end-to-end test
stay part of `--integration`; the runbook installs no browser. See "Browser tests" below.

**Browser tests.** The browser tier of rigpack-js and the UI end-to-end test of rigpack-ui get a browser in one of two ways.
(1) A local Chromium: `just browser-tier` installs it, and each test then runs as before. (2) A Playwright server: set
`PW_TEST_CONNECT_WS_ENDPOINT` to its WebSocket endpoint and both tests connect to it and launch no local browser; the pages
that the tests serve on the host's loopback address are exposed to the server, so a server in a container works.
`just browser-server` starts such a server in a container at the pinned Playwright version and prints the value to use
(`--engine podman` or `RIGPACK_CONTAINER_ENGINE` chooses another engine than docker; `--print-only` prints the image and the
version and starts nothing; the tool is `tools/browser_server.py`). The version has one pin, the `playwright` devDependency of
rigpack-js; the server tool and the messages of `tools/ci.sh` read it from there, and a unit test fails when the
`@playwright/test` pin of rigpack-ui differs. With the variable set, `tools/ci.sh --integration` first checks that the server can
be reached and has the pinned version. If not, the step fails with a message that names the endpoint, the version and the
recipe: it does not skip and does not fall back to a local browser. With the variable unset it checks for a local Chromium.
In an `--integration` run the timing summary has one line for each test, `browser tier (rigpack-js)` and `UI end-to-end test
(rigpack-ui)`, with the result `ran`, `skipped` or `failed`; both read `skipped` when the whole javascript step is skipped. A
skip prints a note that names both ways. When `CI` has a value, a skipped browser test fails the javascript step; without `CI`
a skip stays a note. A run without `--integration` prints neither line.

## Requirements (OpenSpec)

The requirements are kept with OpenSpec (ADR 0051). In this repository "spec" means the pack spec, so OpenSpec is always
called "the requirements". The CLI `@fission-ai/openspec` is pinned in the workspace package `tools/reqs`; `pnpm install` installs it.

- `just reqs ARGS` runs the pinned CLI with telemetry off (`just reqs list --specs`, `just reqs new change NAME`).
- `just reqs-validate` validates every capability (strict) and the archived changes.
- `tools/ci.sh` runs the same two validations in the javascript step, after the install. `--skip-text-checks` skips them. They
  are skipped with a note while `openspec/specs/` has no capability.
- `tools/tests/test_requirements.py` checks the house rules of `openspec/config.yaml` without Node: the ID `R<n>.<m>`, SHALL,
  a scenario with WHEN and THEN, one `Tests:` line with existing paths, and tests of both tiers for R8, R9, R10, R12, R13 and R14.

The change cycle: every change of behaviour is a change `openspec/changes/<issue>-<slug>/` (proposal, delta of the requirements,
design, tasks). It is built and archived (`just reqs archive <name>`) in the same pull request. A refactor, a tooling, CI or
docs change needs none. A hard-to-reverse decision is an ADR; the design of a change links it and does not restate it. The
agent skills are in `.agents/skills/openspec-*`, linked from `.claude/skills/`; they call the CLI through `just reqs`.

## The deny list

The deny list holds words and paths that must never appear in this repository. It is not stored here. It lives in the
git-ignored `.local/` directory, in a file that you keep, with one regular expression per line. Put the deny lists of both
products in it. Then export it:

```sh
export RIGPACK_DENY_LIST="$(cat .local/deny-list.txt)"
```

The `deny-list` pre-commit hook and `just deny` fail while the variable is unset or empty. CI reads it from the
`RIGPACK_DENY_LIST` secret.

`tools/ci.sh` runs the deny list as its first step (`--skip-text-checks` skips it). With the variable set and non-empty it
runs `tools/check_deny_list.py`. With the variable unset or empty it fails in GitHub CI (recognised by `GITHUB_ACTIONS=true`; a missing secret is an empty
string) and skips with a note on a developer machine. A factory run always exports the variable, so it always runs the
check. The next step, `tools/check_no_radio_data.py --tracked`, is skipped only by `--skip-text-checks`: a clone without
the pre-commit hooks is still checked for radio images, captures and vendor files.

## Tracked paths

`tools/check_tracked_paths.py` refuses committed test output and long paths. Test output is any path with a folder named
`.vitest`, `test-results`, `playwright-report` or `coverage`, or below a `.pytest_cache` folder. A file whose name only
contains the word (such as `tools/coverage_floors.json`) is fine. A tracked path may not exceed 150 characters, counted on
the repository-relative path with forward slashes (`MAX_PATH_LENGTH` in the tool). The reason: a product that pins the kit
as a cargo git dependency gets the whole tree checked out, and on Windows without long-path support the checkout prefix
plus a kit path must stay below 260 characters.

The tool has the three modes of the radio-data tool: `--tracked` (every tracked file), `--staged` (the git index, for a
pre-commit hook) and explicit paths (git is not consulted). It prints one line per refused path and a count, and exits
non-zero on a refusal. `tools/ci.sh` runs it with `--tracked` right after the radio-data step; only `--skip-text-checks` skips it.

## Secret scan

`tools/check_secrets.py` runs the pinned betterleaks scanner. Install it with `just dev-tools`: the installer downloads the
release asset of your platform, checks its SHA-256 before it extracts anything and installs only the binary into
`.local/bin` in the home folder (on Windows a folder under `%LOCALAPPDATA%`; `--bin-dir` overrides it). Put that folder on `PATH`.
The download is tried up to 3 times after a timeout or a server error (a 5xx status). Every other error and a wrong
checksum fail at once.

To install only the scanner, without building the cargo-installed tools, run
`uv run tools/install_dev_tools.py --only betterleaks` (add `--bin-dir DIR` to choose the folder). `--only` is repeatable and
takes a top-level key of `tools/build_deps.json`; an unknown name is refused with exit 2 and nothing is installed.

```sh
just secrets              # tree: the tracked files only (also a step of tools/ci.sh when betterleaks is installed)
just secrets --staged     # the staged changes (betterleaks git <root> --staged)
just secrets --history    # every commit of every ref
```

A deny pattern that betterleaks cannot compile (it uses RE2, so no lookaround or backreference) is skipped by its number with
the warning `secret scan: deny rule N skipped ...`, and the scan runs again with the other rules. `tools/check_deny_list.py`
still enforces a skipped pattern. A config the scanner cannot load for another reason (a broken `.betterleaks.toml`, say) ends
with exit 2 and `secret scan: betterleaks could not load its config`. No message carries a pattern or scanner output.

Run the history scan before the repository goes public. A secret that it finds is rotated, not removed by rewriting history.

The wrapper always redacts and never validates: it refuses flags that show or send values (validation, verbose, match
context, own config or report options) and every subcommand except `dir` and `git` (`stdin` is refused too). Staged mode runs `betterleaks git <root> --staged`. It prints rule id, file and
line plus a count, never a value. The config is `.betterleaks.toml` (default rules) plus one rule per `RIGPACK_DENY_LIST`
pattern. The rules are built in memory and reach the scanner only through the environment, never a file. Without the
variable the deny rules are skipped with a note. Exit codes: 0 clean, 1 findings, 2 refusal or tool error.

## The Python wheel of the test product

`products/testkit/py` builds the wheel `rigpack-testkit` (module `rigpack_testkit._testkit`) over `crates/rigpack-py`
(ADR 0024). It is a test product: nothing is published and there is no publish configuration. Everything runs through
uv in the project's own environment (`products/testkit/py/.venv`, git-ignored):

- `just py` builds the extension and runs both Python tiers. The steps behind it:
  - `uv run --project products/testkit/py maturin develop -m products/testkit/py/Cargo.toml --features fake-radios`
    builds the extension in debug mode into the environment. The feature `fake-radios` puts the recorded radios of
    `conformance/` behind the submodule `_fake`; only the tests turn it on. Without `--features fake-radios` the
    module has no fake and no data-base override, and that is how a wheel for anything but tests is built.
  - `uv run --project products/testkit/py pytest products/testkit/py/tests -m "not integration"` is the unit tier
    (data-free, in-memory inputs); `-m integration` is the integration tier (the conformance corpus through the built
    extension, with the fake radios).
- The lookup cases (`conformance/<pack>/lookup/`, schema `lookup_case.schema.json`, ADR 0031) are made by
  `tools/make_fixtures.py` and `tools/make_fixtures_toypacket.py` from their own twin of the lookup rules and the
  reference gate twin. They run through the Rust runner `rigpack_conformance::lookup::run`, the Python test
  `tests/integration/test_conformance_lookup.py` and `packages/rigpack-js/tests/integration/lookup.test.ts`.
- The schema cases (`conformance/<pack>/schema/`, schema `schema_case.schema.json`, ADR 0033 WP6) are invalid exports: a fixture export with one known mutation each, the format and mode to validate it in, and the expected violations as (path, keyword). `tools/make_fixtures_toypacket.py` (`schema_cases`) writes them; the expectation follows from the mutation and the JSON Schema keywords, not from the Rust code. Every shell validates them (`rigpack_conformance::schema::run`, the CLI, MCP, Python with the `jsonschema` library as a second opinion, JS).
- The port cases (`conformance/<pack>/ports/`, schema `port_case.schema.json`, ADR 0031 step 2) are made by the same
  generators from their own twin of the port rules and the link settings. They run through the Rust runner
  `rigpack_conformance::ports::run`, the Python test `tests/integration/test_conformance_ports.py` and
  `packages/rigpack-js/tests/integration/ports.test.ts`.
- `uv run --project products/testkit/py maturin build --release -m products/testkit/py/Cargo.toml` makes one wheel
  tagged `cp39-abi3` (no fake radios).
- `tools/ci.sh` runs the step "python" this way (`--integration` adds the integration tier, `--coverage` measures the
  package `rigpack_testkit` into `coverage/`; the floor is in `tools/coverage_floors.json`). The Rust code of
  `crates/rigpack-py` and of the testkit crate has no Rust test target and no Rust floor: the Python tiers test it.
- The radio calls are `ports()`, `read(radio, model, *, port=None, out=None, backup_dir=None, force=False)` and
  `write(path, *, ...)`. `model` is a required positional str, passed as `--model=<value>`; take the code from the
  pack's spec.
- The two binding crates are the only ones with `unsafe_code = "deny"` (the pyo3 macros expand to unsafe code).

## The JavaScript package of the test product

`packages/rigpack-js` is the first package of the pnpm workspace (`pnpm-workspace.yaml`: `packages/*` only). It needs Node
>= 26.0.0, pnpm 12.15.0 (the pinned tool; `packageManager` in the root `package.json` names the same version), wasm-pack
and the rustup target `wasm32-unknown-unknown` (`uv run tools/install_dev_tools.py`). The package is private; nothing is
published and there is no registry configuration (ADR 0025).

- `pnpm install --frozen-lockfile` installs the locked dev tools. The lock file `pnpm-lock.yaml` is committed. In factory runs the gate's lockfile step
  (`pnpm install --lockfile-only`) writes it; locally `pnpm install` writes it. Install scripts of
  dependencies do not run (`allowBuilds` in `pnpm-workspace.yaml`, every entry false).
- `pnpm -r build` builds the module (`rigpack-build-wasm <product crate>`, `scripts/build-wasm.mjs`; `gen:wasm` passes
  `products/testkit/wasm` with `--out-dir wasm-pkg --test-out-dir wasm-pkg-test`) into `wasm-pkg/`, then runs the package's
  `prepare` build: it copies the kit schemas and the binding dictionary to `kit/`, generates `src/generated/` from `spec/`
  and runs `tsc`. All of them are git-ignored build output. The package's own tests bind the module with `initRigpack`.
- `pnpm -r lint` runs eslint. `pnpm -r test` is the type check and the unit tier (data-free; it reads no `conformance/`
  file). `pnpm -r test:integration` is the integration tier: the conformance corpus through the built package, imported by
  its name.
- `tools/ci.sh` runs the step "javascript" this way (`--integration` adds the integration tier, `--coverage` makes one
  vitest coverage run into `coverage/js/` and `tools/check_coverage.py --js` applies the floors of the `js` section of
  `tools/coverage_floors.json`: 90 percent of lines of `packages/rigpack-js/src`, without `src/generated`). The glue of
  `crates/rigpack-wasm` (`lib.rs`) has no Rust floor; its plain-data core (`api.rs`, `radio.rs`) has 90 percent, from its native unit
  tests.
- `rigpack-wasm` and `rigpack-js` have radio access through the session core of rigpack-io: identify, read and write
  (the write is gated, dry run by default). They have no live get or set.
- The test module (ADR 0028): `pnpm -r build` also builds the same crate with its feature `fake-radios` into `wasm-pkg-test/`
  (git-ignored, not in the package's `files`). It adds fake stream and packet radios over rigpack-io's fakes, scripted by
  conformance transcripts. The integration tier (`tests/integration/radio.test.ts`) runs the JS pump over them for every
  identify, read and write scenario of both packs (`tests/integration/write.test.ts` for the write); the normal module has no fake. Tests build every path from a directory they create
  (`fs.mkdtemp` in `os.tmpdir()`, `std::env::temp_dir`) or from neutral placeholders, never from a literal home or temp path.
- The browser tier (`pnpm --filter rigpack-js run test:browser`): a vitest browser project on headless Chromium through
  playwright and `@vitest/browser-playwright`, with shims of `navigator.serial` and `navigator.usb` over the
  test module's fakes and a structural granted directory handle. The browser comes from `just browser-tier`
  (`playwright install chromium`, not from `pnpm install`) or from a Playwright server (`PW_TEST_CONNECT_WS_ENDPOINT`,
  `just browser-server`; see "Browser tests"). `tools/ci.sh --integration` runs the tier when one of them is there and
  otherwise prints a skip line.
- The optional peer `serialport` (>= 12) of the Node transport is declared, not installed (`autoInstallPeers: false`); the
  tests inject a port constructor.
- wasm-pack downloads the wasm-bindgen CLI that matches `Cargo.lock` into its cache (set `WASM_PACK_CACHE` to a
  writable folder when the default one is read-only).
- The two wasm crates and the two Python crates are the only ones with `unsafe_code = "deny"`.

### The UI shell (`packages/rigpack-ui`)

The package has two runtime dependencies, the SVAR grid and the SVAR core (ADR 0045), pinned exactly in `package.json`; the
lockfile resolves them. The unit tier runs the SVAR components in jsdom with a stub of `ResizeObserver` (`tests/unit/jsdom-setup.ts`);
the rendered grid, its keyboard and the focus are tested in Chromium (`tests/e2e/editor.spec.ts`).

`packages/rigpack-ui` (ADR 0030) is source-only: it has no build step, and its integration tier needs `pnpm -r build` first
(rigpack-js and its test module). It is run with the same commands as the rest of the workspace, or alone:

- `pnpm --filter rigpack-ui run lint` is eslint plus `svelte-check --fail-on-warnings`; `pnpm --filter rigpack-ui run typecheck` is
  `svelte-check` alone.
- `pnpm --filter rigpack-ui test` is the type check and the unit tier: data-free, a small fake API object and a recording Platform,
  component tests in jsdom (`*.component.test.ts`), logic tests in node. It reads no `conformance/` file and no built module.
- `pnpm --filter rigpack-ui run test:integration` is the integration tier over the built rigpack-js: the edit cases of
  `conformance/<pack>/api_edits/` through the App, the read panel and the write panel of the advanced shell over the fake radios of the test module (the writes, their refusals and the per-run secret, with the backup folder under the temporary folder).
- `tools/ci.sh` runs all three through `pnpm -r`; with `--coverage` one vitest run of rigpack-ui writes `coverage/ui/lcov.info` and
  `tools/check_coverage.py --js` applies its floor (`rigpack-ui`, 90 percent of lines of `src/**/*.ts`; v8 cannot remap the
  `.svelte` files).
- `pnpm --filter rigpack-ui run test:e2e` is the end-to-end test: Playwright in Chromium only, over the harness page of
  `packages/rigpack-ui/tests/e2e/harness/` (the App from source with the built rigpack-js and an in-memory Platform, served by
  Vite on one local port per run; no app build). The port is `RIGPACK_UI_E2E_PORT` when set (an integer from 1024 to 65535;
  any other value fails the run at config load with an error that names the variable and the value) and otherwise a free
  local port found at start, so two runs on one machine do not collide. Run `pnpm -r build` first and `just browser-tier` once to install Chromium, or set
  `PW_TEST_CONNECT_WS_ENDPOINT` to a Playwright server from `just browser-server` (the same Playwright version serves rigpack-js's
  browser tier). `tools/ci.sh --integration` runs it when one of them is there and otherwise skips it with a message that names
  both; `tools/ci.sh` without `--integration` never runs it. It
  is outside coverage: the floor and the vitest coverage scope are unchanged.
  The harness page reads the URL parameters `shell=advanced` or `shell=simplified` (that shell instead of the App; the simplified one with synthetic tasks and an in-memory host), `theme=second`,
  `scheme=dark` and `density=compact`; `/compare.html` is the comparison of three component bases (`docs/UI-PROTOTYPE.md`;
  `bits-ui`, `melt` and `@internationalized/date` are exact-pinned devDependencies used by that page only). `shell.spec.ts` writes the review
  screens to the review folder `packages/rigpack-ui/test-results/review/` (git-ignored); open it after a run to review the
  shell.

## Using the JS packages from a product (ADR 0036)

A product in another repository uses `rigpack-js` and `rigpack-ui` as pnpm git dependencies on a package sub-path, at the
same kit commit that pins its Cargo git dependencies. Nothing is published and no registry or token is needed.

`package.json` of the product (`<owner>/<repo>` is the kit's repository, `<commit>` the full commit hash):

```json
"dependencies": {
  "rigpack-js": "github:<owner>/<repo>#<commit>&path:packages/rigpack-js",
  "rigpack-ui": "github:<owner>/<repo>#<commit>&path:packages/rigpack-ui",
  "svelte": "5.63.1"
},
"devDependencies": {
  "json-schema-to-typescript": "17.0.2"
}
```

`json-schema-to-typescript` is the type generator's tool: the product lists it at the exact version of the `devDependencies` of
`packages/rigpack-js`, because an installed package has no dev tools.

A product with its own Svelte shell (see `docs/PRODUCT-UI.md`) also lists its Svelte build tools as dev tools: `svelte-check`,
`typescript`, `vite` and `@sveltejs/vite-plugin-svelte`, each at the exact version of the `devDependencies` of
`packages/rigpack-ui`. An installed package has no dev tools. The product test (`packages/rigpack-js/tests/integration/product.test.ts`)
installs them offline, type-checks a small product shell with `svelte-check` and builds it with Vite.

`Cargo.toml` of the product's wasm crate, at the same `<commit>` (`wasm-bindgen` is pinned to the exact version of the kit's
workspace manifest):

```toml
rigpack-codec = { git = "https://github.com/<owner>/<repo>", rev = "<commit>" }
rigpack-wasm = { git = "https://github.com/<owner>/<repo>", rev = "<commit>" }
wasm-bindgen = "=0.2.129"
```

The install runs the kit's `prepare` build (types and `tsc`, never wasm-pack). pnpm 12 runs the build of a git dependency
only when the product's `pnpm-workspace.yaml` allows it, under the package's full specifier (the same text as in
`package.json`, after `rigpack-js@`):

```yaml
allowBuilds:
  "rigpack-js@github:<owner>/<repo>#<commit>&path:packages/rigpack-js": true
```

The product builds its own crate (a `cdylib` with a `#[wasm_bindgen(start)]` function that hands over its static kit, and
`[package.metadata.wasm-pack.profile.release] wasm-opt = false`) into a directory it owns, and generates the types of its
own schemas. wasm-pack and the rustup target `wasm32-unknown-unknown` are the product's pinned dev tools, at the kit's
versions (`tools/build_deps.json`):

```sh
pnpm exec rigpack-build-wasm ./wasm --out-dir ./src/module [--test-out-dir ./test-module]
pnpm exec rigpack-gen-types --config ./types.config.json
```

`types.config.json` has the fields of the package's own config (`schemaDir`, `outDir`, optional `schemaIdPrefix`, `schemas`,
optional `contract`); its paths are relative to the file. A `$ref` to `https://rigpack.invalid/spec/schema/...` resolves to the
kit's schemas, one under the product's `schemaIdPrefix` to its `schemaDir`.

The product hands the module to the package once, before any other call. In Node, with the bytes:

```ts
import { readFile } from 'node:fs/promises';
import * as glue from './module/rigpack_wasm.js';
import { initRigpack } from 'rigpack-js';

await initRigpack(glue, await readFile(new URL('./module/rigpack_wasm_bg.wasm', import.meta.url)));
```

In a browser, with a URL (`initRigpack(glue)` alone uses the glue's own location):

```ts
import * as glue from './module/rigpack_wasm.js';
import wasmUrl from './module/rigpack_wasm_bg.wasm?url';
import { initRigpack } from 'rigpack-js';

await initRigpack(glue, wasmUrl);
```

A call before `initRigpack` throws a `RigpackError` of kind `internal`.

## Using the kit crates from a product (SPEC R7.10 and R7.11)

`examples/product/` is a worked example of a pack and a product in the shape of their own repository. It is a Cargo
workspace of its own, outside the kit workspace. Copy it as the start of a product repository.

- The workspace manifest names every kit crate once, in `[workspace.dependencies]`, as a git dependency at one URL and one
  tag: `rigpack-spec`, `rigpack-codec`, `rigpack-proto` and `rigpack-conformance`. The pack and product crates take them
  with `workspace = true`. Nothing refers to the kit by a path. `KIT_GIT_URL` and `KIT_TAG` are placeholders: replace them
  with the kit's repository and a release tag of it (a tag names one commit). The example needs a kit release that
  carries the 1.x kit schemas; v0.2.0 is too old. Until such a release exists, a product pins one commit with `rev` in
  every kit dependency.
- The pack crate (`packs/toyexample`) embeds its dictionaries with `embed_spec!` and implements `Pack` and `GatePack`.
  The product crate (`product`) holds the static `Kit` and a test that calls `Kit::validate()`.
- `rigpack-conformance` is a dev-dependency of the product crate only. Its integration test runs `files::run` and
  `gate::replay` over the product's own `conformance/toyexample/` folder and `conformance/MANIFEST.json`, and carries no
  copy of the harness helpers.
- The product makes its fixtures with its own generator, `tools/make_fixtures.py` (Python 3.9+, standard library only),
  which holds its own copy of the made-up facts. It runs before any build of the product: it finds the kit checkout of
  the pinned tag with `cargo metadata` (which resolves the git dependencies and compiles nothing; `--kit-root PATH`
  names a checkout instead) and imports that checkout's `tools/protocol_gate.py`, the reference gate twin, to decide every
  case of the gate corpus. `--check` compares the stored folder with a fresh run.
- The example does not track its generated `conformance/` folder or its `Cargo.lock`. A real product commits both.

`tools/tests/test_example_product.py` (integration tier) shows that this works from a clean directory. It snapshots the
kit working tree into a temporary git repository and tags it, copies the example into an empty folder, rewrites the URL
and tag placeholders, seeds the lock from the kit's `Cargo.lock` so that registry crates keep the kit's versions, runs the
generator twice (the output must be identical), and runs `cargo fmt --check` and `cargo test`. Cargo fetches the kit
crates from the local snapshot, so this test cannot run in Cargo's offline mode. A missing tool fails it.

## The command line and MCP binary of the test product

`products/testkit/cli` (package `rigpack-testkit-cli`) builds the binary `rigpack-testkit`: toyclone and toypacket behind
`rigpack-cli`, with their serial and USB radios. It has no fake transport. It is never released: no release or publish
configuration exists for it.

- `cargo build -p rigpack-testkit-cli` builds it (`target/debug/rigpack-testkit`).
- `cargo run -p rigpack-testkit-cli -- --help` lists the subcommands: the file, lookup (`lookup`, `search`, `describe`, `version`, `link`) and edit (`channels`, `settings`) subcommands and the radio subcommands. The edit tests replay `conformance/<pack>/api_edits/` through the CLI (`crates/rigpack-cli/tests/integration/shells.rs`), the Python wheel (`tests/integration/test_conformance_api_edits.py`) and the MCP doc tools.
- `cargo run -p rigpack-testkit-cli -- mcp` serves MCP over stdio, read-only. `cargo run -p rigpack-testkit-cli -- mcp
  --allow-write` adds the two write tools; the backups go to `--backup-dir` or to the product's default backup folder
  (ADR 0022).
- `cargo test -p rigpack-testkit-cli` is the unit tier (the product declaration and `tests/no_test_hook.rs`).
  `cargo test -p rigpack-testkit-cli --features integration` adds the integration tier: the built binary as a child
  process over the conformance fixtures, with `HOME`, `XDG_DATA_HOME` and `APPDATA` pointing at a temporary folder.
  Radio tests use no port.

## Releases

`uv run tools/release.py bump X.Y.Z` (`just release-bump X.Y.Z`) sets the one workspace version and writes the CHANGELOG
section; the owner signs the commit and the tag. The flow, the staged workflow in `tools/release/` and the undo are in
[RELEASING.md](RELEASING.md).

## What runs where

- GitHub CI runs the unit tier (`tools/ci.sh`) on Ubuntu, and on Windows too for pull requests.
- A pull request that touches a safety path (the `safety_paths` of the factory descriptor `.archon/factory.json`) also gets the CI
  job `safety`: the full tiers with coverage and cargo-deny (`tools/ci.sh --integration --coverage`), with the pinned
  cargo-deny and cargo-llvm-cov of `tools/build_deps.json`.
- Otherwise the full tiers run locally (`just dev-tools`, `just audit`, `just ci --integration --coverage`) and in
  factory runs.

## The capability-matrix check (factory oracle checks)

`tools/check_capability_matrix.py` checks a list of needed capability row IDs against the matrix in
[CAPABILITIES.md](CAPABILITIES.md) (SPEC R19). It uses only the Python standard library.

Arguments:

- exactly one source of the list: `--needs-file PATH`, or `--needs-command PROGRAM [ARG ...]`. Every argument after
  `--needs-command` belongs to the command, so it comes last. The command runs without a shell. The file and the
  command's stdout are UTF-8.
- `--name LABEL`: the label of the oracle in the output (default `unnamed`).
- `--matrix PATH`: another matrix file (default `docs/CAPABILITIES.md` of the repository).

The list is split on whitespace. A row ID is uppercase ASCII letters followed by digits. A repeated ID counts once.

Output: one summary line, `oracle <label>: <n> needed, <k> covered, <u> unknown, <p> not covered`, then one line per
failing ID in the order of the list: `unknown <ID>` (no row of the matrix) or `not-covered <ID> (<status>)` (a row whose
status is not `covered`). The tool never prints the command, a path, the command's stderr or any other text of the list.

Exit codes: 0 every ID is covered, 1 an ID is unknown or not covered, 2 usage or input error (the command failed, no
IDs, a token that is not a row ID, input that is not UTF-8, a need file or matrix that cannot be read).

CI never runs an oracle. Only factory runs do, through the oracle checks of the policy, and the results stay in the run
report. No counts go into the repository. The owner does two steps by hand:

1. set the `runner_env` variables in `.archon/.env` in the owner's home folder;
2. add one check entry per oracle to the factory descriptor `.archon/factory.json`, with this command (placeholders only):

```json
["uv", "run", "python", "tools/check_capability_matrix.py", "--name", "a", "--needs-command", "{oracle_runner}"]
```

## Extra data signatures

`tools/check_no_radio_data.py` blocks radio images, captures and vendor files by extension, directory and content. It ships no
signature of a real radio. To add some, put a JSON file at `.local/signatures.json` (or name another file in
`RIGPACK_EXTRA_SIGNATURES`). The format is in the docstring of the tool.

## Schema versions

`tools/spec_check.py` is the one check of schema versions (`spec/schema/versions.json`). The rules before 1.0: a schema edit bumps:

- the patch (0.x.y to 0.x.y+1) for a change that keeps every existing dictionary valid: an added optional property, a
  loosened constraint, a doc or unused-property change;
- the minor (0.x to 0.x+1, patch reset) when some dictionary must change to stay valid.

The protocol schema at 0.3.28 (ADR 0037) is an additive patch step: the optional `ble` and `events` sections only add
things. Every 0.3.x dictionary (toyclone's, at 0.3.26) still loads by the same-minor rule and behaves unchanged, while a
dictionary below 0.3.28 that uses `ble` or `events` is refused. `crates/rigpack-spec/src/schema.rs` and
`tools/spec_check.py` implement the one version rule and their tests pin the same cases.

Every schema edit updates `x-schema-version` in the schema and the version and sha256 row in `versions.json`, and nothing
else. The checks enforce the rule: the compatibility rule fails every dictionary that still declares the old minor, so a
minor bump forces the dictionary edits, and JSON Schema validation fails a patch bump that breaks a dictionary.

### Change classes after 1.0

Since 1.0 the kit schemas are frozen at major 1 (ADR 0041), and the semver rule of ADR 0005 stays. A schema change falls
in one of four classes:

| Class | Meaning | Bump | Effect under the compatibility rule |
|---|---|---|---|
| Editorial or no-op | a doc, description or unused-property change that no dictionary can see | patch | a patch is not compared; every dictionary stays valid |
| Additive optional property | a new optional property | minor | a dictionary with a lower minor stays valid after the bump; one that uses the property needs the new minor |
| New definition | a new definition (a new `$defs` entry) | minor | a dictionary with a lower minor stays valid after the bump |
| Breaking | anything that can make a valid dictionary invalid | major | dictionaries of the old major become invalid |

The owner approves every schema change after 1.0, whatever its class, editorial changes included. The approval is a new
approval line in the frozen record, in the same commit as the schema change. A factory run never counts as approval. A
breaking change also needs a new major version and a superseding or amending ADR.

### The freeze check

Since 1.0 the kit schemas are frozen (ADR 0041). `spec/schema/frozen.json` is the frozen record: the version and sha256 of
every schema, the approval-line format and the `approvals` list. It is a protected path that only the owner changes.
`tools/check_schema_freeze.py` (the spec step of `tools/ci.sh` runs it after the spec check) compares:

- every schema file with its record entry: the sha256 of the file bytes and `x-schema-version`. A version bump never makes
  a changed schema pass, because the record entry must change too; a schema without an entry and an entry without a
  schema fail;
- every approval line: exactly the fields `owner`, `date` (YYYY-MM-DD), `schema` (a kit schema file name) and `change`;
- the record with the record at the git base. An entry that changed, was added or was removed since the base needs a new
  approval line (not in the base record) whose `schema` is that entry's schema. One line covers one schema.

So an approved schema change after 1.0 updates the schema, its version, the record entry and adds the approval line in the
same commit. The base is the merge base of HEAD and `origin/main`, or the revision of `--base REF`. The check needs
`origin/main` fetched, with the full history (not shallow); when the base cannot be resolved (no git, no `origin/main`, a
shallow history) or has no record file, the check fails in every environment, locally too, and does not skip the approval
part. Run it on its own with `uv run tools/check_schema_freeze.py` (`-q` prints problems only, `--root DIR` names another
tree).

## First time

```sh
just dev-tools        # pinned dev tools
just hooks            # pre-commit hooks
just ci               # the unit tier. Also: just ci --integration, just ci --coverage
```
