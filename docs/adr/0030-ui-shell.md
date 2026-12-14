# 0030. UI shell

**Status:** accepted; the folder split of section 3 and the `saveFile` result of section 4 are superseded in part by [ADR 0043](0043-two-ui-shells-and-the-kit-product-split.md)
**Date:** 2026-11-26

## Context

SPEC R15 reads: "**UI shell** (`packages/rigpack-ui`, Svelte): file open with findings first, channel grid,
settings form generated from the dictionary, byte view coloured by region kind, diff view, export and import, read
panel. The radio list and the read options come from pack descriptors, not from code. The products own their apps
(web, Tauri)." Its acceptance criterion reads: "Component tests. An end-to-end test with the synthetic packs opens a
fixture, edits one channel and one setting, exports, and gets the expected document." Milestone K4 ends when that
end-to-end test passes.

What exists today:

- `packages/rigpack-js` has the file API and, since ADR 0028, `radios`, `identify`, `read` and `write` over the
  session core. `rigpack-wasm` and the test product's wasm crate are its source.
- The binding-API dictionary (`spec/dictionary/binding_api.json`) lists twelve functions as `planned`: `spec_version`,
  `dict_lookup`, `dict_search`, `command_describe`, `channel_lists`, `channels_get`, `channels_set`,
  `channels_delete`, `settings_get`, `settings_set`, `classify_ports` and `link_settings`. No shell implements
  an edit function, so a UI cannot show a channel grid or a settings form yet.
- `Kit::edit` (ADR 0016) edits a document through a request, renumbers references and recomputes derived values.
- `packages/rigpack-ui` does not exist. `docs/SEED.md` records no UI seed.
- jayt, the first product, has a UI package. It has these components: App, Overview, FindingsTable, ChannelGrid,
  SettingsForm, BytesView, DiffView, FileBar, ExportImport, ConvertPanel and RadioPanel. It has these logic modules:
  `channels.ts`, `settingsForm.ts`, `bytemap.ts`, `diffView.ts`, `findings.ts`, `store.ts`, `doc.ts`, `logic.ts`,
  `platform.ts`, `radio.ts` and `session.ts`. It has a menu generator script (`scripts/gen-menu.mjs`), component tests
  and flow tests, and an `apps/web` host with a WebSerial adapter. Its devDependencies are svelte,
  `@sveltejs/vite-plugin-svelte`, svelte-check, eslint-plugin-svelte, `@testing-library/svelte`, jsdom and
  `@playwright/test`, next to the shared TypeScript, vite, vitest and eslint tools.
- The jayt edit logic lives in its document edit module, the get, set and delete parts of its API module, and three
  tests (list editing, channel deletion and setting enums). It carries radio facts that must not enter rigpack.
- SPEC's build handoff requires the owner to confirm every seed commit.

## Decision drivers

- Spec first: a table (columns, enum choices, ranges, menus) is defined once, in the pack dictionary. The UI loads it.
- rigpack holds no radio facts. No component, logic module or test may name a radio, a model or a link setting.
- The UI must work with a product's own wasm build, so it must not load wasm itself.
- Radio safety: nothing in the K4 UI may write to a radio.
- Every code path is tested in both tiers (R16). CI never talks to a radio.
- The products own their apps; the test product is never released (ADR 0029).
- Few new dependencies, each one decided by the owner.

## Considered options

Edit API (how the grid and the form get their data):

- (E1) Build the UI on `check`, `info` and `export` only, and edit the exported YAML in the UI. Rejected: edits in
  the UI would bypass `Kit::edit`, renumbering and derived values, and a second implementation of the rules would
  appear.
- (E2) Implement the six edit functions as a prerequisite, once in `rigpack-codec`, and expose them in the
  shells. Chosen.

End-to-end host:

- (a) A test-product web app. Rejected: products own their apps, the test product is never released, and a web app
  there would grow into a product.
- (b) A harness page inside `packages/rigpack-ui/tests`. Chosen.
- (c) A product-neutral demo app in the kit. Rejected: it would be a second app that the kit has to maintain and
  that no product uses.

UI package form:

- (P1) A built library (a bundle and type declarations). Rejected: it needs a build step and a packaging decision,
  and a product's Vite would bundle the result a second time.
- (P2) Source export, compiled by the product's Vite Svelte plugin. Chosen.

## Decision

### 1. The edit API is a prerequisite (delivery step 1)

In K4 these six functions change from `planned` to `available`: `channel_lists`, `channels_get`, `channels_set`,
`channels_delete`, `settings_get` and `settings_set`. The other six stay `planned`, because no K4 component needs
them:

| Function | Reason it stays planned |
|---|---|
| `spec_version` | The UI shows the document's own version from `info`; no component asks for the spec version. |
| `dict_lookup` | The form gets the field data it needs from `settings_get`, the grid from `channels_get`. |
| `dict_search` | No search view in K4. |
| `command_describe` | Protocol commands are not shown in the UI. |
| `classify_ports` | The port list is the host's concern (Platform), not the UI's. |
| `link_settings` | The serial settings come from the `radios()` descriptor's link. |

The logic lives once, in a new sans-IO module of `rigpack-codec`, over a parsed document and its pack dictionary.
`channels_delete`, and a `channels_set` that adds an entry to a table sized at run time, go through `Kit::edit`
(ADR 0016, R21), so that references are renumbered and derived values are recomputed. A set on an existing entry
changes the fields in place and then rebuilds through the codec. Every result is a new document. An input is never
changed.

The result of `settings_get` carries the field's dictionary data that the form needs: type, enum choices, range,
unit and read-only flag. The result of `channels_get` carries the columns of the list from the dictionary. Both
shapes are defined once, in the binding-API schema, and the TypeScript types are generated from it.

In the step that builds them, the six dictionary entries change from `planned` to `available`, and a test asserts
that every `available` function is exported by the wasm binding and by rigpack-js.

Seed. The proposed shell-layer seed commit is jayt `a781aa1583f5c8df21cfab21e742019fe719ab53`. The owner confirmed
it for the edit API and the UI (owner decision at the approval of this ADR's specification). The sources and their
targets:

| jayt source | rigpack target |
|---|---|
| `crates/jayt-core/src/edit.rs` (document edit module) | a new module of `rigpack-codec`, generalised to the pack dictionary |
| get, set and delete parts of `crates/jayt-core/src/api/mod.rs` | `rigpack-wasm` and the test product's wasm crate (thin glue over the codec module) |
| `tests/edit_lists.rs` | rewritten against the toyclone and toypacket fixtures, `rigpack-codec` unit tier and `rigpack-conformance` integration tier |
| `tests/delete_channels.rs` | the same, for delete and the dangling-reference refusal |
| `tests/settings_enum.rs` | the same, for enum and range settings |

The code is generalised: no list name, setting name, enum, layout or model of a real radio comes over. The seeded
tests run against the synthetic fixtures only. `docs/SEED.md` records each jayt-to-rigpack path mapping, as R2
requires, in delivery step 1, the step that copies the files.

Shells in step 1: `rigpack-wasm`, the test product's wasm crate and rigpack-js are required. `rigpack-py`, the CLI
and the MCP server are not part of K4 (see Consequences).

### 2. The radio descriptor

The `radios()` descriptor, today `{id, link}`, gains two fields. It is defined in the binding-API schema and added
to `rigpack-wasm` and rigpack-js in delivery step 1.

| Field | Shape | Source |
|---|---|---|
| `id` | string (as today) | `GatePack::ID` |
| `link` | as today | the pack's link |
| `name` | string | the pack's display name |
| `models` | list of `{code: string, name: string}` | the pack's compiled data; `code` is what `read` already accepts |

The read panel renders the radio list from `radios()`, the model choice from `models` and the backup choice from
the Platform. It then calls `read` through the API object and opens the result like a file. The read panel holds no
radio list and no option in code. No component or logic module names a radio, a model or a link setting. A
pack-declared list of extra read options is a follow-up that needs its own ADR, when a product needs it.

### 3. `packages/rigpack-ui`

A private ESM package named `rigpack-ui`.

- Folder split: Svelte 5 components in `src/components`, over plain TypeScript logic modules in `src/logic`. A logic
  module does not import Svelte.
- Exports: `.` (the components) and `./logic`, both from source. There is no build step. Product apps compile the
  components through their Vite Svelte plugin, and `svelte-check` runs the type check.
- Types and API: rigpack-ui declares rigpack-js as a workspace peer dependency and imports only its types. The
  host passes in the API object (the file functions, the edit functions, and `radios`, `identify` and `read`). A
  product's own wasm build therefore works, and rigpack-ui never loads a wasm module itself.
- There is no generated menu file and no copy of a dictionary table. The channel grid columns and the settings form
  are built at run time from `channels_get` and `settings_get`. The reason is the spec-first rule: a table is
  defined once, in the pack dictionary.

### 4. The host Platform interface

The UI never touches a file system, a port or a USB device. It calls the host through this interface:

| Operation | Argument | Result |
|---|---|---|
| `openFile` | none (the host shows its picker) | `{bytes: Uint8Array, name: string}`, or nothing when cancelled |
| `saveFile` | `{data: Uint8Array \| string, suggestedName: string}` | nothing; the host writes or downloads |
| `requestTransport` | a radio descriptor from `radios()` | a transport, stream or packet as the descriptor's `RadioLink` says, or nothing when cancelled |

For reads, an optional backup target is passed through to rigpack-js `read` (ADR 0022). The interface carries no
radio-specific option: no model-specific read plan, no extra key, no command-set option and no fixed baud rate.
Serial settings come from the descriptor's link.

### 5. Write is out of K4

rigpack-ui has no write call, no live flag and no write plan view. A write stays with rigpack-js `write` (dry run
by default, live only for the literal `true`, a backup folder or granted handle) and with the product apps. A later
ADR may add a write panel. That ADR must keep these four conditions, and it needs the owner's approval:

1. Dry run is the default.
2. An explicit live control and a typed confirmation are required.
3. The backup folder is required.
4. The driver's refusals are shown.

### 6. The end-to-end host

Option (b), a harness page in `packages/rigpack-ui/tests`. The reasons: the products own their apps, the test
product is never released (ADR 0029), and rigpack-js is already built from the test product's wasm.

The harness page implements the Platform with in-memory files: the test supplies the fixture bytes and reads back
what was saved. A Playwright test drives it through Vite: open a toyclone fixture, check that the findings are shown
first, edit one channel and one setting, export, and compare with an expected document that the fixture generator
(`tools/make_fixtures.py`) writes into `conformance/`.

The test runs in Chromium only, because Firefox has no WebSerial or WebUSB and the extra CI minutes buy no coverage
of the shell. It is part of the integration tier in `tools/ci.sh`, which skips it with a message when Playwright's
Chromium is not installed, as it does for the rigpack-js browser tier.

### 7. Seed split of the jayt UI

Copied after a radio-fact check, with only imports and names adapted:

| File | Note |
|---|---|
| `FindingsTable` | shows findings; data-driven |
| `BytesView` with `bytemap.ts` | colours by region kind |
| `DiffView` with `diffView.ts` | |
| `FileBar` | |
| `findings.ts`, `store.ts` | |

Generalised:

| File | Why it changes |
|---|---|
| `App`, `Overview` | wired to the neutral Platform and API object |
| `ChannelGrid` with `channels.ts` | columns come from `channels_get`, not from code |
| `SettingsForm` with `settingsForm.ts` | built from `settings_get`; no generated menu |
| `ExportImport`, `doc.ts`, `logic.ts` | drop format specifics, use the API object |
| `platform.ts` | becomes the neutral Platform of section 4 |
| `radio.ts`, `session.ts`, `RadioPanel` | read only, driven by the extended descriptor |

Left out:

| File | Why |
|---|---|
| `ConvertPanel` | convert stays in the API and the CLI; a follow-up may add a panel |
| `scripts/gen-menu.mjs` | menus come from the dictionary at run time |
| every write-plan and refused-write part | write is out of K4 (section 5) |
| the whole of `apps/web`, including `webRadio.ts` | a product app |

Component tests and flows follow the same split. Every copied or generalised file is recorded in `docs/SEED.md` in
delivery step 2, the step that copies it.

### 8. Delivery steps

Each step is one run, with tests in both tiers (R16).

1. **Edit API** (R12, R21, R2). The codec module, the wasm and js functions, the descriptor extension, the
   binding-API schema and dictionary status change, and `docs/SEED.md`. Unit tests sit next to the code. The
   integration tests go through `rigpack-conformance` over both synthetic packs: each edit kind gives the expected
   document, and a dangling reference is refused with a finding. Paths: `crates/rigpack-codec`, `crates/rigpack-wasm`,
   `products/testkit/wasm`, `packages/rigpack-js`, `spec/`, `conformance/`, `docs/SEED.md`. Size: large.
2. **`packages/rigpack-ui`** (R15). Components and logic from section 7. Unit tier: component tests with
   `@testing-library/svelte` in jsdom, and logic-module tests. Integration tier: the component harness and flows
   over rigpack-js built from the test product, with the read panel going through the test module's fake radio.
   `tools/ci.sh` runs both tiers. `tools/coverage_floors.json` gets a floor of 90% lines for rigpack-ui, enforced by
   `tools/check_coverage.py`. Paths: `packages/rigpack-ui`, `pnpm-workspace.yaml`, the lockfile, `tools/`,
   `docs/SEED.md`. Size: large.
3. **The end-to-end test** (R15, R16). The harness page, the Playwright test and the fixture generator's expected
   document. Paths: `packages/rigpack-ui/tests`, `tools/make_fixtures.py`, `conformance/`, `tools/ci.sh`. Size: medium.

### 9. New dependencies

Each is a devDependency of rigpack-ui, except svelte, which is also a peer dependency. The versions are the ones jayt
uses. The shared tools stay at rigpack's current versions. rigpack has no JS licence audit, and the Rust `deny.toml`
does not cover npm. The owner approved all seven now, for steps 2 and 3 only; none is added in step 1 or in the
run that writes this ADR.

| Package | Version | Licence | Kind | Step |
|---|---|---|---|---|
| svelte | 5.57.3 | MIT | devDependency and peer dependency | 2 |
| @sveltejs/vite-plugin-svelte | 7.3.1 | MIT | devDependency | 2 |
| svelte-check | 4.7.8 | MIT | devDependency | 2 |
| eslint-plugin-svelte | 3.23.1 | MIT | devDependency | 2 |
| @testing-library/svelte | 5.4.2 | MIT | devDependency | 2 |
| jsdom | 30.1.3 | MIT | devDependency | 2 |
| @playwright/test | 1.64.1 | Apache-2.0 | devDependency | 3 |

## Consequences

- K4 is three runs, and step 1 comes first. Until it is merged, no UI component has data to show.
- The edit rules exist once, in `rigpack-codec`. Every later shell is a thin wrapper.
- rigpack-js and the test product's wasm crate grow six functions and a larger descriptor. The test that every
  `available` function is exported keeps the dictionary and the shells in step.
- `rigpack-py`, the CLI and the MCP server get the edit functions after K4, each in its own run. Until then the
  binding-API dictionary marks the six functions `available` for the wasm and js shells only, and the follow-ups
  are listed in `SPEC.notes.md`.
- The UI cannot write to a radio. A user writes through a product app and rigpack-js `write`.
- A pack that needs extra read options has no way to say so yet. That needs its own ADR.
- Convert has no panel in the UI.
- The e2e test covers Chromium only. WebSerial and WebUSB behaviour is the product apps' to test.
- The ADR stays `proposed` until the owner accepts it on its PR. The owner has confirmed the seed commit and the
  seven packages, and has confirmed that write is out of K4, that the e2e test uses a harness page in Chromium only,
  and that Python, CLI and MCP follow after K4.
