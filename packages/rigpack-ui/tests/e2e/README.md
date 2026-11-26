# End-to-end test of the UI shell

Playwright in headless Chromium (one project) over a harness page. SPEC R15, ADR 0030 step 3.

- `harness/` is test code only: `index.html`, `main.ts` and `vite.config.ts`. The page mounts the App from `../../src` with the
  API object of rigpack-js (the workspace package built by `pnpm -r build` from the test product) and an in-memory Platform.
  `openFile` hands out the files the test queued; `saveFile` records every request; `requestTransport` resolves nothing and
  counts. The test reaches them through one hook, `window.rigpackHarness`. The page never touches a file system, a port or a
  USB device, and never calls a write function.
- `edit-export.spec.ts` opens the basic synthetic image, checks that the Findings view comes first, edits the name of slot 1
  and the squelch setting through the page, exports the lossless document as JSON and saves the edited file. It compares both
  with the expected case `conformance/toyclone/ui_e2e/` that `tools/make_fixtures.py` writes.
- `support/corpus.ts` reads the synthetic files in Node, relative to this folder.

Run: `pnpm -r build`, then `just browser-tier` (once), then `pnpm --filter rigpack-ui run test:e2e`. `tools/ci.sh --integration`
runs it when Chromium is installed and skips it otherwise. The vitest projects never collect this folder, and its files are
not part of the coverage numbers.
