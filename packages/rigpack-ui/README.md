# rigpack-ui

The UI shell of rigpack (SPEC R15, ADR 0030): Svelte 5 components over plain TypeScript logic modules. A product's host (a web
page, a desktop app) mounts it with two values it owns:

- the **API object** (`RigpackApi`): the functions of `rigpack-js` the UI calls (the file functions, the ten edit functions; the four list edits `channelsAdd`, `channelsDuplicate`, `channelsMove` and `channelsSetMany` are optional,
  `radios`, `identify` and `read`, and optionally `write`), imported by the host together with its WebAssembly module.
  rigpack-ui imports types only from `rigpack-js` and loads no WebAssembly. The one key that can change a radio is the
  optional `write`: without it the advanced shell has no Write section. There is no key for restore, live get or live set.
- the **Platform**: `openFile`, `saveFile`, `requestTransport`, an optional backup target (`backup`) and an optional
  `requestBackup`, which asks the user for a backup folder and returns a backup option of rigpack-js (nothing when the user
  cancels). The UI never touches a file system, a dialog, a serial port, a USB device or a Bluetooth device itself.

The radio picker has one entry per radio, and a second **Bluetooth entry**, `<name> (Bluetooth)`, for a radio whose
descriptor has a `ble` link (ADR 0038). The Platform gets the way of the chosen entry as the second argument of
`requestTransport(radio, way)` (`serial`, `usb` or `bluetooth`; a Platform may ignore it). It is the first awaited call of
a read and of an identify, so a host can open the browser's chooser within the user gesture:

```ts
requestTransport: async (radio, way) => {
  if (way !== 'bluetooth') return otherTransport(radio);
  // from rigpack-js; pass { mtu } only when you know the device negotiates a larger MTU than the pack's minimum
  return webBluetooth(await requestBluetoothDevice(radio.id));
},
```

```ts
import { mount } from 'rigpack-ui';
mount({ target: document.getElementById('app')!, api, platform });
```

- Source-only package (no build step): the host's Vite compiles it. `rigpack-ui/logic` exports the logic layer alone (no
  Svelte, no DOM).
- Views: findings first, overview, channel grid (columns from `channelsGet`), settings form (fields from `settingsGet`), byte
  view (regions from `regions`), diff view, lossless and YAML export and import, and a radio panel that reads (descriptors from
  `radios()`). Only the advanced shell has the one write panel of the kit (ADR 0044): a dry run, the plan as the core returns
  it, the typed model name, then the live run with the digest of the confirmed plan as `expectedPlan`. The App and the read
  panel have no write control. The panel passes values to `write` and shows what the core answers; it has no control for
  `confirmVariant`, `allowUnverified` or `clone`, and no restore, live get or live set. See `docs/SAFETY.md`, "The UI write
  workflow".
- The package holds no radio fact: lists, columns, enums, radios and models all come from the API object at run time.

```bash
pnpm -r build                              # rigpack-js (and the test module) first, for the integration tier
pnpm --filter rigpack-ui test              # type check and the unit tier (vitest, data-free)
pnpm --filter rigpack-ui test:integration  # the UI over the built rigpack-js, the conformance edit cases and the fake radios
pnpm --filter rigpack-ui lint              # eslint and svelte-check
pnpm --filter rigpack-ui test:e2e          # the end-to-end test in Chromium (`pnpm -r build` first); a browser comes from
                                           # `just browser-tier` (local Chromium) or PW_TEST_CONNECT_WS_ENDPOINT (`just browser-server`)
```

## The simplified shell (ADR 0043)

`mount({ target, api, platform, shell: 'simplified', tasks, host })` starts a landing page and guided tasks over the same
session and UI state as the advanced shell. The product defines the tasks (`TaskDefinition`). The optional `host`
(`HostStorage`) keeps recent files and the chosen shell. The shell has no control that changes a radio. See section 7 of
`docs/UI-EDITOR.md`.

## Product navigation and views (ADR 0043, decisions 2 and 3)

The advanced shell takes two more mount options: `navigation` (a list of entries, each with an `id`, a `label` and exactly one of
`list` or `view`) and `views` (product views: `id`, `label`, a Svelte `component` and `needsDocument`). A product view gets the
props `session`, `api` and `platform` and changes the document only through the session's edit functions, so Undo and Redo cover
it. The simplified shell and the `App` ignore both options. `mount` throws, before it mounts anything, for a duplicate id, an
entry that names an unknown view, or a view without a component or label. What a product supplies, with the rules and an
example, is in [docs/PRODUCT-UI.md](../../docs/PRODUCT-UI.md).

## The advanced shell and the design tokens (ADR 0043)

- `mount({ target, api, platform, shell: 'advanced' })` starts the advanced shell (toolbar, navigation, workspace, inspector, a
  findings area that takes no space when empty, a status line with file, changes, check and radio items) over the same session.
  Without `shell` the existing `App` starts. The shell also takes `scheme` (`light` or `dark`), `density` (`comfortable` or
  `compact`) and a `header` snippet for the named header slot.
- `import 'rigpack-ui/tokens.css'` loads the design tokens: CSS custom properties with the prefix `--rp-` for colour, type, font
  family, spacing, radius and focus. `data-rp-scheme="dark"` and `data-rp-density="compact"` choose the dark scheme and the
  compact density. A product themes the kit by redeclaring these properties, never by styling a kit class.
- The shared UI state (selection, find text, radio status) is in `src/state/`, without Svelte.
- The harness page reads the URL parameters `shell=advanced`, `theme=second`, `scheme=dark` and `density=compact`. The review
  screens of the end-to-end scenarios go to `test-results/review/` (git-ignored). The comparison of three component bases is on
  `/compare.html` of the harness and written up in `docs/UI-PROTOTYPE.md`. The target is accessibility by keyboard, visible focus
  and text labels; the package claims no conformance to a standard.

## The channel editor and the SVAR components (ADR 0045)

The advanced shell has a **channel editor**: the entry grid is the SVAR grid, and the inspector, the buttons and the delete
confirmation use SVAR core components. The package has two runtime dependencies, `@svar-ui/svelte-grid` 2.7.7 and
`@svar-ui/svelte-core` 2.6.3, both MIT and pinned exactly; the licences of their transitive packages are listed in
`docs/UI-EDITOR.md`. The kit's own state decides which entries are visible and in which order (search, sort, filter), so the
grid never holds a second copy of the document. One style sheet, `src/shells/svar.css`, maps the SVAR variables to the design
tokens, so a product still themes the kit through the `--rp-` tokens only. The theme component runs with its fonts turned
off: nothing loads from the network. The editor offers add, duplicate, move, bulk set and delete with a confirmation, each as
one undo step, and a finding that names a field links to it. The gaps of the components and the accessibility results are in
`docs/UI-EDITOR.md`.

`tests/e2e/` holds the end-to-end tests (Playwright, Chromium only): a harness page that mounts the App from source with the
built rigpack-js and an in-memory Platform. The tests edit synthetic images and run the views through the page. See
`tests/e2e/README.md`. It is outside coverage.

## Findings, settings and shared states of the advanced shell

- **Findings** is the first section. It names the file and its verdict, and after an edit also the check of the edited document.
  A finding that names a setting or a field of a list entry is a button that opens it. Findings of an earlier state of the
  document have no link. The findings area above the workspace is absent while this section is shown.
- **Settings** shows the settings in their declared groups and order, with labels and display units, all from `settingsGet`.
  A number with a display format is typed in its display unit, also in the existing `App`, which uses the same form. The view has
  its own search over label, key and group. The inspector explains the current setting. A secret setting is a placeholder
  without a control.
- **Shared states**: loading, empty, error and partial-failure states use one component. A pending open, import or compare can be
  cancelled; a file that arrives later is ignored. A failed read of one part offers "Try again" and leaves the other parts
  usable. A failed check after an edit keeps the edit and offers "Check again". The dictionary's help text of a field is not shown.

Tests of these parts:

- Unit (`tests/unit/`): `settingsView.component.test.ts` (groups, search, display units, help, the link from a finding),
  `FindingsSection.component.test.ts`, `StatePanel.component.test.ts` and `shellStates.component.test.ts` (loading, empty,
  error and partial-failure states).
- Integration (`tests/integration/settings.component.test.ts`): a setting edit of each synthetic pack through the advanced
  shell, over the real rigpack-js, with the saved file compared with its conformance case.
- Chromium (`tests/e2e/settings.spec.ts`): see `tests/e2e/README.md`.

## Membership, order and reference editors

A column or setting with `references` is edited with a membership editor, an order editor or a reference picker, in the advanced
shell and, for settings, in the `App`. A grid cell of a reference shows the name of its target next to the stored number.
`docs/UI-EDITOR.md` section 6 names what each one does and what stays open.
