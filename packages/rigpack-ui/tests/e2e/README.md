# End-to-end test of the UI shell

Playwright in headless Chromium (one project) over a harness page. SPEC R15, ADR 0030 step 3.

- `harness/` is test code only: `index.html`, `main.ts`, `vite.config.ts`, the second theme `second-theme.css`, `fakeRadio.ts` and the comparison
  page (`compare.html`, `compare.ts`, `Own.svelte`, `Bits.svelte`, `Melt.svelte`). The page reads the URL parameters `shell`
  (`advanced`), `theme` (`second`), `scheme` (`dark` or `light`) and `density` (`compact`) and `product` (`view`: one navigation entry and one product view over toyclone); without them it mounts the existing App. The page mounts the App from `../../src` with the
  API object of rigpack-js (the workspace package built by `pnpm -r build` from the test product) and an in-memory Platform.
  `openFile` hands out the files the test queued; `saveFile` records every request; `requestTransport` counts and resolves
  nothing, except for the way `bluetooth`: then it calls `requestBluetoothDevice` and returns `webBluetooth` over the chosen
  device. The test reaches them through one hook, `window.rigpackHarness`. The page never touches a file system, a port or a
  USB device. With the opt-in URL parameter `radio=fake`, `fakeRadio.ts` takes the radio functions from the git-ignored test
  module of rigpack-js (the fake radios), in the API form of a browser, with an in-memory granted folder as the backup
  folder (`requestBackup`); the test arms the fake radio with the recorded sessions of a conformance scenario and reads what
  it saw through `radioLog()`. Without the opt-in the page is as before.
- `views.spec.ts` runs the product view of the harness (`?shell=advanced&product=view`, `harness/ProductView.svelte`) by keyboard
  only: open a toyclone file, reach the view through the navigation, rename a channel in it, undo, redo and save. The saved file
  equals the file that the core builds from the same edit.
- `bluetooth.spec.ts` injects a fake `navigator.bluetooth` before the page loads, chooses the picker's Bluetooth entry and
  clicks Identify. It checks the one service filter of the request, the error that names the missing service and that
  nothing was written. The fake is not a full device: Playwright has no Web Bluetooth device emulation and the default harness page has no
  fake radio, so its device offers no matching service. The identify over a fake GATT device runs in the browser tier of
  rigpack-js and in the UI's integration tier.
- `edit-export.spec.ts` opens the basic synthetic image, checks that the Findings view comes first, edits the name of slot 1
  and the squelch setting through the page, exports the lossless document as JSON and saves the edited file. It compares both
  with the expected case `conformance/toyclone/ui_e2e/` that `tools/make_fixtures.py` writes.
- `shell.spec.ts` runs the review scenarios (a file with a finding, open, find, edit, undo, save) on the advanced shell in the
  light scheme, the dark scheme and the second theme, a keyboard-only run, the focus and 200 percent text size checks, the URL
  parameters and the second theme. It writes one screenshot per step to the review folder `test-results/review/`, inside the
  git-ignored Playwright output folder; nothing there is committed.
- `write.spec.ts` runs the write panel of the advanced shell in the `radio=fake` mode over the fake radio of the toyclone
  `success` scenario: the dry run, the typed model name, the live run, the written result, the digest of the live call equal to
  that of the dry run and the backup stored before the first write-path frame; a second case that changes the document after
  the dry run and checks that the plan and the confirmation are gone and that the fake radio has zero opens and zero frames;
  and a check that the page of the existing App shows no write control.
- `keys.spec.ts` checks the row keys of the channel editor and their ARIA states on a long list, a bulk set, a duplicate and a
  move by keyboard alone, and Escape in the delete confirmation, for both synthetic packs.
- `compare.spec.ts` checks the comparison page: keyboard use, visible focus and accessible names for each of three candidates,
  and the second theme on each. See `docs/UI-PROTOTYPE.md`.
- `harness/size.vite.config.ts` measures the bundle size of one candidate per run (the command is in `docs/UI-PROTOTYPE.md`).
- `support/corpus.ts` reads the synthetic files in Node, relative to this folder.

Run: `pnpm -r build`, then `just browser-tier` (once), then `pnpm --filter rigpack-ui run test:e2e`. Instead of a local
Chromium, set `PW_TEST_CONNECT_WS_ENDPOINT` to a Playwright server that `just browser-server` started: the test then connects to
it. `tools/ci.sh --integration` runs it when one of the two is there and skips it otherwise (with `CI` set, a skip fails the run). The vitest projects never collect this folder, and its files are
not part of the coverage numbers.

`references.spec.ts` covers the membership, order and reference editors for both synthetic packs: a run without a mouse, the
focus outline on every Tab stop in the second theme, and no cut-off or overlapping control at a text size of 200 percent.

`settings.spec.ts` covers the advanced shell: the toyclone case `channel_and_setting` from the Findings section to the saved
files, a keyboard-only search, edit and undo of a setting, a text size of 200 percent, the setting link of the toypacket check
fixture `range_out_of_bounds`, and wide views at a viewport of 1280 pixels in both densities.
