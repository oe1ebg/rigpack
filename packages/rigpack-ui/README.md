# rigpack-ui

The UI shell of rigpack (SPEC R15, ADR 0030): Svelte 5 components over plain TypeScript logic modules. A product's host (a web
page, a desktop app) mounts it with two values it owns:

- the **API object** (`RigpackApi`): the functions of `rigpack-js` the UI calls (the file functions, the six edit functions,
  `radios`, `identify` and `read`), imported by the host together with its WebAssembly module. rigpack-ui imports types only
  from `rigpack-js`, loads no WebAssembly, and its type has no `write`.
- the **Platform**: `openFile`, `saveFile`, `requestTransport` and an optional backup target. The UI never touches a file
  system, a dialog, a serial port or a USB device itself.

```ts
import { mount } from 'rigpack-ui';
mount({ target: document.getElementById('app')!, api, platform });
```

- Source-only package (no build step): the host's Vite compiles it. `rigpack-ui/logic` exports the logic layer alone (no
  Svelte, no DOM).
- Views: findings first, overview, channel grid (columns from `channelsGet`), settings form (fields from `settingsGet`), byte
  view (regions from `regions`), diff view, lossless and YAML export and import, and a read-only radio panel (descriptors from
  `radios()`). There is no write to a radio, no live flag and no write plan.
- The package holds no radio fact: lists, columns, enums, radios and models all come from the API object at run time.

```bash
pnpm -r build                              # rigpack-js (and the test module) first, for the integration tier
pnpm --filter rigpack-ui test              # type check and the unit tier (vitest, data-free)
pnpm --filter rigpack-ui test:integration  # the UI over the built rigpack-js, the conformance edit cases and the fake radios
pnpm --filter rigpack-ui lint              # eslint and svelte-check
pnpm --filter rigpack-ui test:e2e          # the end-to-end test in Chromium (`just browser-tier` once; `pnpm -r build` first)
```

`tests/e2e/` holds the end-to-end test (Playwright, Chromium only): a harness page that mounts the App from source with the
built rigpack-js and an in-memory Platform, and one test that edits a synthetic image through the page. See
`tests/e2e/README.md`. It is outside coverage.
