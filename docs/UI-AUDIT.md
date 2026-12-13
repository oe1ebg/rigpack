# UI audit: baseline of the UI shell

UI workstream, step 1 (SPEC R15). A read-only audit of `packages/rigpack-ui` and of what it builds on. It changes no code, no
test, no schema and no lockfile. It is the baseline for the ADR of step 3. Everything below was read from tracked files of this
repository; where a statement comes from reading code and not from running it, the text says so. Examples name only the
synthetic packs `toyclone` and `toypacket`.

## 1. Baseline

- Audit commit (base of the run): `26747c3e0aa2416f14ce7493c8183b8e0db31cfa` (2026-12-12).
- Package: `rigpack-ui` 0.1.0, private, Svelte 5 over plain TypeScript logic modules, source-exported (`./` and `./logic`),
  `node >= 26`.

### 1.1 Direct dependencies (from `packages/rigpack-ui/package.json`)

| Kind | Name | Range |
|---|---|---|
| runtime (`dependencies`) | none | none |
| peer | `rigpack-js` | `*` |
| peer | `svelte` | `5.59.2` |
| dev | `@eslint/js` | `10.0.1` |
| dev | `@playwright/test` | `1.65.1` |
| dev | `@sveltejs/vite-plugin-svelte` | `7.3.2` |
| dev | `@testing-library/svelte` | `5.4.2` |
| dev | `@types/node` | `26.6.11` |
| dev | `@vitest/coverage-v8` | `5.1.2` |
| dev | `eslint` | `10.16.0` |
| dev | `eslint-plugin-svelte` | `3.24.1` |
| dev | `jsdom` | `31.0.1` |
| dev | `rigpack-js` | `workspace:*` |
| dev | `svelte` | `5.59.2` |
| dev | `svelte-check` | `4.7.8` |
| dev | `typescript` | `6.0.3` |
| dev | `typescript-eslint` | `8.74.0` |
| dev | `vite` | `8.4.0` |
| dev | `vitest` | `5.1.2` |

Counts: 0 runtime, 2 peer, 16 dev. The package has no runtime dependency: the host hands in `rigpack-js` as a value and
`svelte` is a peer.

### 1.2 Resolved packages (from `pnpm-lock.yaml`)

- The importer entry `packages/rigpack-ui` lists the 16 dev dependencies (the peers are resolved through the dev entries of the
  same names). `rigpack-js` resolves to `link:../rigpack-js`, a workspace link.
- Resolved packages of rigpack-ui: **266**. Derivation: start from the importer's entries other than the workspace link, follow
  `dependencies` and `optionalDependencies` of each entry in the `snapshots:` section transitively, and count the distinct
  snapshot keys reached. The 266 snapshot keys are also 266 distinct `name@version` pairs.
- For scale: the whole lockfile (three importers) has 277 `packages:` entries.

## 2. Inventory of components and logic modules

Test files are under `packages/rigpack-ui/tests/`. Unit tier: `tests/unit/` (vitest project `unit`, node, `*.component.test.ts`
under jsdom). Integration tier: `tests/integration/` (vitest project `integration`, over the built rigpack-js and the
conformance corpus). The integration component tests mount `App` only, so a component's integration column says "through
App".

| Source | Role | Unit tests | Integration tests | In e2e |
|---|---|---|---|---|
| `src/index.ts` | Package entry: `mount({target, api, platform, session?})`, re-exports logic and components. | `index.component.test.ts`, `package.test.ts` | none | yes (the harness mounts the App from source) |
| `src/App.svelte` | The shell: tab bar (Findings, Overview, Channels, Settings, Bytes, Compare, Export / import, Radio), file bar, empty state. | `App.component.test.ts` | `flows.component.test.ts` | yes |
| `src/app.css` | Global styles. | none | none | indirect |
| `src/env.d.ts` | Vite client types. | none | none | no |
| `src/components/BytesView.svelte` | Byte strip, coverage table and paged hex view of the opened file. | `BytesView.component.test.ts` | none | no |
| `src/components/ChannelGrid.svelte` | List picker, table of entries, detail form with Apply, Delete this entry and Create (by slot number). | `ChannelGrid.component.test.ts` | through App (`flows.component.test.ts`) | yes (`edit-export`) |
| `src/components/DiffView.svelte` | Compare the opened file with a second file or with the file built from the edits. | `DiffView.component.test.ts` | none | no |
| `src/components/ExportImport.svelte` | Save the document as JSON or YAML, import a document text, build and save the file. | `ExportImport.component.test.ts` | through App | yes (`edit-export`) |
| `src/components/FileBar.svelte` | Open, file name, edited chip, Undo, Redo, Revert, Save edited file. | `FileBar.component.test.ts` | through App | yes |
| `src/components/FindingsTable.svelte` | Table of check findings. | `FindingsTable.component.test.ts` | through App | yes |
| `src/components/Overview.svelte` | Facts of the opened file (`info`), the findings summary and the edit state. | `Overview.component.test.ts` | none | no |
| `src/components/RadioPanel.svelte` | Radio picker (serial, USB, Bluetooth entries), model choice, Identify and Read through the Platform's transport. Read only. | `RadioPanel.component.test.ts` | through App (read and Bluetooth identify) | yes (`bluetooth`) |
| `src/components/SettingsForm.svelte` | Settings form built from `settingsGet`: choice, boolean, text and number inputs, lock reasons, side-effect hints. | `SettingsForm.component.test.ts` | through App | yes (`edit-export`, `dependency-rules`) |
| `src/logic/bytemap.ts` | Region list to segments, coverage, tiling issues and hex rows. | `bytemap.test.ts` | via `session.test.ts` (byte map of an opened file) | no |
| `src/logic/channels.ts` | View model of the channel grid: kinds, columns, locks and effects as text, cell parsing. | `channels.test.ts` | via the flows | yes (through the grid) |
| `src/logic/diffView.ts` | Turns a `DiffReport` into rows. | `diffView.test.ts` | none | no |
| `src/logic/doc.ts` | Plain-data helpers for documents (`packOf`, `radioOf`, `getPath`, `looksLikeDocument`). | `doc.test.ts` | via the session | indirect |
| `src/logic/errors.ts` | `Outcome<T>`, `attempt`, `attemptAsync`, `describeError`. | `errors.test.ts` | indirect | indirect |
| `src/logic/fileNames.ts` | Stem, extension, document and edited file names, text sniffing. | `fileNames.test.ts` | indirect | indirect |
| `src/logic/findings.ts` | Summary and rows of a `CheckReport`. | `findings.test.ts` | indirect | yes (through the Findings view) |
| `src/logic/format.ts` | `hex`, `formatBytes`, `shortValue`, `plural`. | `format.test.ts` | indirect | indirect |
| `src/logic/index.ts` | Re-exports of the logic modules (the `./logic` export). | `package.test.ts` | none | no |
| `src/logic/platform.ts` | Types only: `RigpackApi`, `Platform`, `OpenedFile`, `SaveRequest`, `RadioWay`. | `platform.test.ts` (shape and fakes) | none | no |
| `src/logic/radio.ts` | Radio panel logic: entries, link summary, read options, `runIdentify`, `runRead`. | `radio.test.ts` | `flows.component.test.ts` | yes (`bluetooth`) |
| `src/logic/session.ts` | The `Session` class and `createSession`: open file, edits, undo and redo, build, diff, export (section 3). | `session.test.ts` | `session.test.ts`, `flows.component.test.ts` | yes |
| `src/logic/settingsForm.ts` | Settings form model: field kinds, coercion of typed input. | `settingsForm.test.ts` | via the flows | yes |
| `src/logic/store.ts` | A minimal `writable` store (the Svelte store contract without Svelte). | `store.test.ts` | none | no |

Test helpers: `tests/unit/support.ts`, `tests/unit/component-support.ts`, `tests/integration/support.ts`. The unit test
`e2ePort.test.ts` checks the port choice of the e2e configuration, not a source file.

### 2.1 End-to-end specs (Playwright, Chromium, harness page; `tests/e2e/`)

- `edit-export.spec.ts`: opens the basic synthetic toyclone image; checks that Findings come first; edits the name of slot 1
  and the `squelch` setting through the page; exports the lossless document as JSON; saves the edited file; compares both with the
  generated case `ui_e2e`.
- `dependency-rules.spec.ts`: opens the basic toypacket image; sees the dependent settings (`volume`) disabled with the reason
  naming `language`; changes the language; sees them unlocked and the side effect shown; sets the volume; exports and saves;
  compares with the generated case.
- `bluetooth.spec.ts`: a fake `navigator.bluetooth` is injected; each Bluetooth entry of the picker is chosen and Identify is
  clicked; the test checks the one service filter, the error naming the missing service, and that nothing is written.
- Support: `harness/` (page, `main.ts`, Vite config; in-memory Platform), `support/corpus.ts`, `port.ts`.

## 3. The session

`src/logic/session.ts` (487 lines). The `Session` class is a store (`subscribe`, `state`) over one `SessionState`.

### 3.1 State

- Source file: `source` = `{name, bytes, detected, kind: 'file' | 'document'}`; `info` (facts of a binary file; `null` for a
  document); `second` (the file of the diff view).
- Document: `document` is the working lossless document (`exportDocument(bytes, {lossless: true})` for a file, or the parsed
  text for a document). The document is plain data and is replaced, never mutated.
- Checks: `inputReport` (the check of the opened input, shown first) and `report` (the check of the working document).
- Dirty state: the session keeps a saved mark, the working document that counts as saved (private `savedDocument`). `dirty` is
  true when the working document is not the saved document. Opening a file (also revert and import) sets the mark to the opened
  document, `close` clears it. When `Platform.saveFile` resolves after `saveEdited` or `saveBuilt`, the document the file was
  built from becomes the saved mark. Edit, undo and redo set `dirty` by the same rule (section 8, defect D2, fixed).
- `log` (what the edits did, newest last), `error`, `effects` (side effects of the last applied edit as text), `diff`,
  `diffLabel`, `built`.
- Private: `undoStack`, `redoStack`, a `WeakMap` of templates (the file each edited document was built into, the template for the
  next edit) and a byte-map cache.

### 3.2 Public operations

| Operation | What it does |
|---|---|
| `subscribe`, `state` | Store contract and the current state. |
| `clearError()` | Clears `error`. |
| `open(name, bytes)` | Detects by content, runs `check`, exports the lossless document; resets history; a failure keeps the open document and sets `error`. |
| `openWith(platform)` | Asks the Platform for a file and opens it; a cancelled dialog changes nothing. |
| `close()` | Back to the empty state, history cleared. |
| `revert()` | Opens the opened file again: edits and history are lost. |
| `lists()` | The editable lists of the working document's pack (`channelLists`). |
| `channels(list)` | Current entries and columns of a list (`channelsGet`). |
| `setChannel(list, slot, values)` | `channelsSet`; creates the entry when the slot is empty; no-op if nothing changed; a refusal sets `error`. |
| `deleteChannels(list, slots)` | `channelsDelete` for several slots at once. |
| `settings()` | Settings with field data and values (`settingsGet`). |
| `setSetting(key, value)` | `settingsSet`; side effects are kept in `effects` and the log. |
| `undo()`, `redo()` | Step through the history (3.3). |
| `documentText(format)` | The working document as JSON or YAML text. |
| `saveDocument(platform, format)` | Hands the document text to `Platform.saveFile`. |
| `importText(text, name)`, `importWith(platform)`, `importFile(file)` | Build a document given as text and open the result as a new file (history reset, not dirty). |
| `build({force?})` | `build` of the working document over the opened file as template; sets `built`. |
| `saveEdited(platform)`, `saveBuilt(platform)` | Build and save, or save the last build. |
| `setSecond(name, bytes)`, `openSecondWith(platform)` | Diff the opened file against a second file. |
| `diffWithBuilt(force?)` | Diff the opened file against the file built from the edits. |
| `byteMap()` | The cached byte map of the opened file; an error for a document. |
| `openImage(name, bytes)` | Open an image read from a radio like a file. |

Module-level: `createSession(api)`, `loadSource(api, name, bytes)`, `documentBytes(doc)`, `effectText(effect)`, `refusal(findings)`.

### 3.3 Undo and redo

Undo and redo exist (`session.ts:311`, `:319`; buttons in `FileBar.svelte`). The history is a stack of whole-document
snapshots: unbounded depth, no merge of consecutive edits. They cover the three edit operations (`setChannel`,
`deleteChannels`, `setSetting`); an edit that changes nothing pushes nothing, and a new edit empties the redo stack. `open`,
`close`, `revert`, `importText` and `openImage` clear the history. Undo does not cover build, diff, second file or import.

### 3.4 Reuse list

Reusable unchanged:
- The edit path: every change goes through the six functions of the API object, results come back as plain data; the session
  has no DOM and no Svelte (it uses the local `writable`).
- `open` / `loadSource`, `build`, `diff`, `byteMap`, document export and import: they depend only on `RigpackApi` and `Platform`.
- The undo and redo stacks: snapshots of plain documents.
- The logic modules around it (`channels`, `settingsForm`, `findings`, `doc`, `errors`, `fileNames`, `format`, `bytemap`).

Reusable with change:
- Dirty state: needs a "saved" mark (clear on save, compare with the saved snapshot), a close guard and, for a desktop shell,
  a window-title hook.
- Edits: `setChannel` on a missing slot is the only way to add; the session offers no duplicate, reorder or bulk set (section 4).
- Single document: one open file per session; a shell with several windows or tabs needs one session per document (the class
  has no global state, so this is a host decision).
- History depth: unbounded snapshots of large documents; a limit or a patch-based history may be needed.

Shell-specific:
- `openWith`, `openSecondWith`, `importWith`, `saveEdited`, `saveBuilt` and `saveDocument` take a `Platform` and name suggested
  files; they are thin and belong to the shell's flow rather than the core of the session.
- The tab, selection and form drafts live in the components, not in the session.

## 4. Edit operations: core, binding, UI session

Sources: `crates/rigpack-codec/src/edit.rs` (the `Edit` engine) and `edit_api.rs` (the six public functions),
`packages/rigpack-js/src/api.ts`, `packages/rigpack-ui/src/logic/session.ts`. The same six functions are exposed by the wasm
crate, the Python crate and the CLI (`channels`, `settings`).

| Edit kind | Core | Binding (rigpack-js) | UI session |
|---|---|---|---|
| Add (create) an entry | `Edit::Add` (`edit.rs:604`); through the API as `channels_set` on a free slot (`edit_api.rs:741`, creation at `:819-917`) | `channelsSet` creates when the slot is empty (`api.ts:331`); no separate add | `setChannel` (creates), the grid's Create button by slot number |
| Delete entries | `Edit::Delete` (`edit.rs:697`); `channels_delete` (`edit_api.rs:922`), atomic over several slots | `channelsDelete(…, slots[])` (`api.ts:352`) | `deleteChannels(list, slots[])`; the grid deletes one |
| Move / reorder | `Edit::Move` (`edit.rs:788`; refuses sorted tables); not reachable through `edit_api.rs` | none | none |
| Duplicate | none | none | none |
| Set fields of an entry | `channels_set` | `channelsSet` (one slot per call) | `setChannel` |
| Set a setting | `settings_set` (`edit_api.rs:1030`) | `settingsSet` (`api.ts:383`) | `setSetting` |
| References between tables | The engine renumbers or falls back on add, delete and move (`Engine::remap` `edit.rs:367`, `fallback_value` `:419`) and refuses dangling references (`:434`) | indirect (through delete) | indirect (through delete); no view of the references |
| Derived values | `Engine::recompute` (`edit.rs:845`); dependency rules lock fields and apply side effects (`dependencies.rs`, `edit_api.rs:800`, `:1093`); checksums at build | results carry `editable`, `blocked_by`, `condition`, `effects`, `locked`, `effects` of the result | shown (lock reasons, effect hints, `effects` list); not edited |
| Bulk over several entries | `Kit::edit` takes a slice of edits (`pack.rs:417`) but no API function passes more than one; `channels_delete` is the only multi-entry function | `channelsDelete` only; `channelsSet` has one slot | `deleteChannels` accepts several slots, the grid deletes one; no multi-select, no set over many |

Confirmed from the code: the starting point "the core has add, delete and move; the UI session offers set and delete of an
entry and set of a setting" is right, with one correction: the UI session does create entries (`setChannel` on an empty slot,
the Create button), because the core's create is a case of `channels_set`.

Gaps:
- G-E1 Move / reorder: in the core, not in any binding, not in the UI.
- G-E2 Duplicate: in no layer.
- G-E3 Bulk set (one change over several entries): in no layer; bulk delete exists in the core and the binding, and the session
  accepts it, but no view uses it.
- G-E4 An explicit add (choose position or let the core pick the free slot): the grid asks for a slot number; the core can pick
  the lowest free slot of a slot table but the binding has no call for "add at the next free place".
- G-E5 Cross-table references: no UI to show or change a reference; the effect of a delete on references is not shown before
  it is applied.

## 5. Host contract

`src/logic/platform.ts`. The host (a product) hands the shell a `RigpackApi` and a `Platform`. The shell never touches a file
system, a dialog, a port or a USB device, and `rigpack-js` is imported for types only.

### 5.1 `RigpackApi` (a `Pick` of the rigpack-js module)

| Member | Purpose |
|---|---|
| `detect` | Find the format of bytes by content. |
| `check` | Run the checks; the findings. |
| `info` | Facts of a file (model, size, versions). |
| `exportDocument` | The lossless or plain document of a file. |
| `build` | Build a file from a document, over a template. |
| `diff` | Compare two files. |
| `dump` | Dump of regions and fields (picked, not used by the session). |
| `regions` | The region list for the byte map. |
| `documentToYaml`, `documentFromYaml` | Document text conversion (the same functions read JSON). |
| `channelLists`, `channelsGet`, `channelsSet`, `channelsDelete` | The list edit functions. |
| `settingsGet`, `settingsSet` | The settings edit functions. |
| `radios` | The descriptors of the radios of the product. |
| `identify` | Identify a radio (read path). |
| `read` | Read a radio image (read path). |

There is no key that changes a radio: no `write`, no `restore`, no live get or set.

### 5.2 `Platform`

| Member | Purpose |
|---|---|
| `openFile()` | Ask the user for a file; `null` or nothing on cancel. |
| `saveFile({data, suggestedName})` | Offer bytes or text for saving. |
| `requestTransport(radio, way?)` | Obtain a transport (`serial`, `usb` or `bluetooth`); the first awaited call of a read or identify, so a browser host can open its chooser within the user gesture. |
| `backup?` | Where the full backup of a read goes, handed to `read` unchanged. |

### 5.3 Candidate additions (proposals for the ADR, not decisions)

| Candidate | Needed by | Open question |
|---|---|---|
| Recent files (list, add, clear) | desktop and mobile shells | Who owns the store and the file handle (a path on desktop, a handle or a bookmark elsewhere)? Does the Platform return handles that the session can reopen? Privacy of the list. |
| A stored preference (get and set of small values: last radio, theme, view) | all shells | Key space and typing; synchronous or asynchronous; is it part of `Platform` or a second interface? |
| Save as vs save (a remembered target) | desktop shell | `saveFile` has only a suggested name; does the Platform return where it saved, so the next save goes there? |
| Window and title hooks (dirty marker, document name) | desktop shell | Does the shell push state out (an event or a callback) or does the host subscribe to the session? |
| File-association or launch-with-file hook | desktop and mobile shells | The host calls `session.open` itself (works today) or the Platform offers an `onOpenRequest` event? |
| Close guard | all shells | Needs a saved mark in the session (3.4); who asks the user? |
| Save result | all shells | `saveFile` returns nothing, so the session cannot tell a cancel from a save (see D2). |
| Write and restore calls | a later write shell | Out of scope of the read-only shell; the safety rules of `docs/SAFETY.md` and the owner's approval apply. |

## 6. Presentation data

There are no separate "channels" or "settings" schemas: the dictionary schemas are `spec/schema/fields.schema.json` (fields,
tables, dependencies) and `enums.schema.json`. The get results are `FieldInfo`, `SettingInfo`, `ChannelList`,
`ChannelsGetResult` and `SettingsGetResult` (`packages/rigpack-js/src/generated/contract.ts`; produced by `edit_api.rs`).

| Attribute | In the dictionary schema | In the get results | Used by the UI |
|---|---|---|---|
| Label (display name) | no for fields and tables; enum values have `display` (`enums.schema.json`) | no | no (raw keys are shown) |
| Unit | yes, `unit` on a field and on an enum | yes, `unit` (field unit, enum fallback) | yes (range hint) |
| Group, category, section | no | no | no (the settings form is one flat list) |
| Help text | `doc` on fields, tables, dependencies and enums | no | no |
| Choices | enum value names | `choices` (names only) | yes |
| Range | `range` with `min`, `max`, `step` | `range` (raw) | `min` and `max` only; `step` ignored |
| Default | `default` on a field | no | no (the core fills new entries) |
| Read only | `derived` fields | `read_only` | yes |
| Order | array order; `sort` on a table | dictionary order | yes (core order kept) |
| Condition | `dependency.condition` | `condition`, `blocked_by`, `editable`, `locked` | yes (lock reason) |
| Side effects | `dependency.effects` | `effects` | yes (hint and applied effects) |

Examples (synthetic packs only): toyclone `tc.settings.squelch` has the range 0 to 9 and shows it as a hint; toyclone
`tc.settings.step` has the unit Hz; toypacket `volume` is locked by `language` and shows the reason and the side effect;
toyclone `tc.settings.lock_code` has `doc` text ("Four decimal digits") that no view shows.

Gaps:
- G-P1 No display label for fields and tables (only the key).
- G-P2 No group or category: no way to order a long settings form into sections.
- G-P3 Help text exists in the dictionary (`doc`) but the get results do not carry it.
- G-P4 `default` is not exported (the UI cannot show "reset to default").
- G-P5 `range.step` is exported but ignored; enum `display` is not exported.
- G-P6 No explicit display order or widget hint beyond array order.

## 7. UI state recorded in SWITCHOVER and SEED

This section uses only `docs/SEED.md` and `docs/SWITCHOVER.md`. Product-side gaps (what the first product's own UI has that the
kit's does not) are deferred to step 2 (#347).

- Taken: the UI shell of the first product, 64 files, read-only, no history copied (SEED lines 428-435). The components
  BytesView, ChannelGrid, DiffView, ExportImport, FileBar, FindingsTable, Overview, RadioPanel and SettingsForm were carried
  over; App was generalised (no convert tab); the logic modules bytemap, channels, diffView, doc, errors, fileNames, findings,
  format, platform, radio, session, settingsForm and store were carried over, generalised or rewritten (SEED 439-502). The e2e
  tier: 13 files, merged into three specs and a harness (SEED 513-534). SWITCHOVER counts the shell as 55 files and the e2e tier
  as 8.
- Left out, with the reason recorded:
  - The browser Platform: "the products own their hosts and their Platform" (SEED).
  - The convert panel and its test: conversion between radios is not a function of the shell (SEED).
  - The menu-generator test: the settings form is built from `settingsGet` at run time (SEED).
  - The test of real-radio model data (SEED): it tests model data of real radios.
  - The write-plan and write-flow tests and write host: the shell has no write call, no live flag and no write plan (SEED).
  - The e2e global setup: there is no app build, the harness page is served from source (SEED).
  - The e2e radio flow and serial mock: no radio flow and no serial mock in this step (SEED).
  - The e2e write-plan and refused-write specs: the shell has no write call (SEED).
  - The Firefox e2e project: the test runs in Chromium only (SEED).
  - Model names, read plans, extra keys and baud rates: they come from the descriptors of `radios()` (SEED).
- Recorded as not yet in the kit: the write path in the shell (SEED); the freeze entry of the shell, "not installed yet"
  (SWITCHOVER 128-130).

## 8. Known defects

- **D1 (#345): a redacted secret shows as "[object Object]".** A setting whose value is a redacted secret
  (the marker object `{"redacted": true}`, `crates/rigpack-codec/src/secrets.rs:21-23`; `settingsGet` reads the default export,
  `edit_api.rs:981`) is shown in the settings form as the text `[object Object]` instead of a placeholder. Cause: the form takes
  the field kind from the type string (`channels.ts:75-83`, `kindOfType`; a secret keeps its ordinary type, for example
  toyclone `lock_code` is a `bcd_be` field, kind `number`), `fieldOf` passes the value on unchanged
  (`settingsForm.ts:25-42`), and `SettingsForm.svelte:59` renders `value={String(f.value)}` in a text input (the choice branch,
  line 52, does the same). A read-only or complex field goes through `shortValue` and shows the JSON, not a placeholder. The
  channel grid's draft uses the same `String(v)` (`ChannelGrid.svelte:44`); whether an entry can carry the marker there was not
  checked. The fix is tracked separately under #345 and is not part of this change.
- **D2: the edited mark stayed after a save (fixed).** `saveEdited` and `saveBuilt` did not change `dirty`, so the "edited" chip
  and the enabled Revert, Save and Compare buttons stayed after the file was saved. Now the session keeps a saved mark (section
  3.1) and sets it when `saveFile` resolves; `Platform` and `SaveRequest` are unchanged. Known limit: a host that resolves
  `saveFile` after the user cancelled its dialog also clears the mark, because `saveFile` returns nothing and the session cannot
  tell a cancel from a save. Whether `saveFile` should return a result is left to the step 3 ADR (#348).
- **D3: an import is not an edit.** `importText` (`session.ts:361`) opens the built result as a new file: history is cleared and
  `dirty` is false, so an import cannot be undone and is not marked as an unsaved change. Read from code, not run; this may be
  intended.
- No other defect was found by this audit. The unit and integration suites and the e2e specs were not run for it.

## 9. Scope note for the owner

### 9.1 Reuse map

- Reuse unchanged for any second shell: the whole `./logic` export (session, channels, settings form, findings, bytemap,
  radio, store) and the `RigpackApi` contract; the components are thin over it.
- Reuse with a change: dirty and saved tracking, history depth, the `Platform` (section 5.3).
- Shell-specific: the tab layout of `App.svelte`, the components' CSS, and the `*With(platform)` flows.

### 9.2 Gaps (consolidated)

- Edit (section 4): G-E1 move, G-E2 duplicate, G-E3 bulk set, G-E4 add at the next free place, G-E5 references.
- Host contract (section 5.3): recent files, stored preference, save result and save-as target, window and title hooks,
  file-association hook, close guard.
- Presentation (section 6): G-P1 labels, G-P2 groups, G-P3 help text, G-P4 defaults, G-P5 `step` and enum `display`,
  G-P6 display order and widget hints.
- UI state (section 7): the write path and the freeze entry of the shell, as recorded.
- Defects (section 8): D1 (#345, separate fix), D2, D3.

### 9.3 Risks

- Presentation data needs a schema change (labels, groups, help): after the 1.0 freeze (ADR 0041) the owner approves each
  schema change, so the data model should be decided before the shells are built on it.
- New edit kinds (move, duplicate, bulk) touch the core's edit functions and every binding that exposes the six functions
  (rigpack-js, wasm, Python, CLI, MCP); one design for all of them avoids a second loop.
- Snapshot history on large documents can grow; the planned shells (mobile) have less memory.
- A shell that adds recent files or a stored preference to the `Platform` widens the host contract that products already
  implement.
- Secrets in the UI: the fix of D1 must not show or log a value of a secret anywhere else (the log and the effect texts use
  `JSON.stringify` of old and new values, `session.ts:307`, `:471`).

### 9.4 Questions for the ADR of step 3

1. Is the session the shared core of all planned shells, one session per document or window? (3.4, section 3)
2. Which dirty model: a saved mark, and who clears it: the session after `saveFile` returns, or the host? Does `saveFile`
   return a result? (D2, 5.3)
3. Which edit kinds does the UI need first: move, duplicate, bulk set, add at the next free place? Do they become new
   functions of the edit API, in every binding, or stay session logic over `channelsSet`? (section 4, G-E1 to G-E4)
4. Does the UI show references between tables and their effect before a delete? (G-E5)
5. Where does presentation data (label, group, help, default) live: in the dictionary schema, as a new optional property
   (a schema minor under the freeze), or in the product? (section 6, G-P1 to G-P6)
6. Which of the candidate host additions are in the `Platform` and which in a second interface: recent files, stored
   preference, save-as target, window hooks, file association? (5.3)
7. Is the history bounded, and is it a snapshot or a patch history? (3.3)
8. How does the shell show a secret: a placeholder, a masked field, or hidden? Is it ever editable? (D1)
9. What does the UI take from the product-side comparison of step 2 (#347)? (section 7)
