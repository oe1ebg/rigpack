# The channel editor of the advanced shell

The channel editor is part of the advanced shell of `packages/rigpack-ui` (SPEC R15, ADR 0043, ADR 0045). It works over the
one session and the edit functions of the API object. It names no radio: only the synthetic packs `toyclone` and `toypacket`
test it.

## 1. Needs of channel lists

Status is *covered* (with the function that covers it) or *open* (with what is missing). Identifiers `G-E` and `G-P` are the
gaps of `docs/UI-AUDIT.md`.

| Need | Audit gap | Status | Function or missing part |
|---|---|---|---|
| Set a field of one entry | none | covered | the inspector, through `setChannel` |
| Add an entry at the next free place or at a given place | G-E4 | covered | `addChannel` over `channelsAdd`; offered where the list allows creation |
| Enter the values of a new entry that the dictionary gives no default for | G-E4 | covered | the new-entry form of the entry list: the shell opens it when the core answers an add without values with a request error; a field left empty is not sent; the refusal of the core is shown in the form |
| Enter a required structured value in the new-entry form | G-E4 | open | the form has no editor for a structured, read-only or secret field; where such a field is required, Add shows the refusal of the core |
| Duplicate an entry | G-E2 | covered | `duplicateChannel` over `channelsDuplicate` |
| Move an entry (by position, to a free slot) | G-E1 | covered | `moveChannel` over `channelsMove`; the refusal of the core is shown |
| Set one field of several entries in one step | G-E3 | covered | `setChannels` over `channelsSetMany`; one undo step |
| Delete several entries after a preview of the effect | G-E5 | covered | `previewDelete` (trial delete) and `deleteChannels` after confirmation |
| Save a file that still has error findings | none | covered | `saveEdited` shows the refusal of the core; `saveWithErrors` (the button Save with errors) is the explicit second step, offered only after a refused save of the current document |
| Replace an unknown enum code by a listed name | none | open | the core refuses it, because the old value is a number and the new one is text; the shell shows the refusal and keeps the raw code |
| Sort by keyboard | none | covered | the select Sort by and the select Sort direction beside the grid show the same state as the column header |
| Open the field of a finding from the findings list | none | covered | the link of a finding with a document path selects the entry and puts the focus on the field |
| Show the effect of a delete on values in other lists and in settings | G-E5 | covered | the list of changes of `previewDelete` |
| Show and change a reference between lists | G-E5 | open | a reference is shown as the value of its field; there is no picker that lists the target entries |
| Label of a field | G-P1 | covered | `labelOf`, from the presentation data |
| Group and order of the fields | G-P2, G-P6 | covered | `groupFields` |
| Display unit and display format | G-P1 | covered | `toDisplay` and `fromDisplay`, in integer arithmetic |
| Help text of a field | G-P3 | open | the get results do not carry `doc` |
| Default of a field and "reset to default" | G-P4 | open | the get results do not carry `default` |
| `step` of a range and the display name of an enum value | G-P5 | open | not exported by the core |
| Search, sort and filter of the entries | none | covered | the grid view; the document does not change |
| Keep an unknown enum value and a structured value | none | covered | shown as the raw code or as text, never dropped |
| Lock reason of a field that does not apply | none | covered | the reason of the core with the label of the blocking field |
| Secret fields | none | covered | the placeholder, no control, no value in any text |
| Move in a list that the dictionary sorts or that has a secret field | none | covered | offered; the core refuses and its reason is shown |
| Comparison with the result of step 2 (#347) | none | open | a later issue does it |
| History depth limit (ADR 0043) | none | open | not built yet |
| A finding without a document path offers a link | none | open | such a finding stays listed with its region and offset |
| Navigation that shows more than the list keys | none | open | the navigation keeps showing list keys |

## 2. Runtime dependencies (ADR 0045)

The package has two runtime dependencies, pinned exactly: `@svar-ui/svelte-grid` 2.7.7 and `@svar-ui/svelte-core` 2.6.3.
The licence test `tests/unit/licences.test.ts` walks every transitive runtime dependency as installed and compares its
licence with the allow list of `deny.toml`. The packages as the registry names them:

| Package | Version | Licence |
|---|---|---|
| `@svar-ui/core-locales` | 2.6.3 | MIT |
| `@svar-ui/grid-data-provider` | 2.7.7 | MIT |
| `@svar-ui/grid-locales` | 2.7.7 | MIT |
| `@svar-ui/grid-store` | 2.7.7 | MIT |
| `@svar-ui/lib-data-provider` | 1.7.4 | MIT |
| `@svar-ui/lib-dom` | 0.14.2 | MIT |
| `@svar-ui/lib-state` | 1.10.1 | MIT |
| `@svar-ui/lib-svelte` | 0.5.3 | MIT |
| `@svar-ui/svelte-core` | 2.6.3 | MIT |
| `@svar-ui/svelte-grid` | 2.7.7 | MIT |
| `@svar-ui/svelte-menu` | 2.6.3 | MIT |
| `@svar-ui/svelte-toolbar` | 2.6.3 | MIT |

## 3. Gaps of the component base

Each entry names the component, the missing function or failed criterion, what the kit does instead and the test that proves it.
No text of the UI claims conformance to an accessibility standard.

| Component | Gap | What the kit does | Test |
|---|---|---|---|
| grid | no form built from field data | the inspector builds its controls from `channelsGet` | `Inspector.component.test.ts` |
| grid, inputs | no lock reason of a field | the reason of the core with the label of the blocking field | `Inspector.component.test.ts` |
| grid | no display of secret and structured values | the placeholder, or the value as text | `Inspector.component.test.ts` |
| dialog | no preview of the effect of a delete | the trial delete and its list of changes | `session.test.ts` |
| dialog, inputs | no form built from the column data of a list | the new-entry form: one text input or native select per editable field, with the label, choices, range and display unit of the inspector | `editor.spec.ts`, `tests/integration/editor.test.ts` |
| grid | the sort is on the column header and the mouse | the selects Sort by and Sort direction beside the grid; the header cells leave the Tab order, so the grid is one Tab stop | `editor.spec.ts` |
| grid | no link from a finding to its field | the kit selects the entry and puts the focus in the inspector | `AdvancedShell.component.test.ts` |
| grid | no accessible name for the grid as a whole | the kit wraps the grid in a region named after the list | `EntryTable.component.test.ts` |
| grid | sorts and selects inside its own state | the kit stops the grid's own sort and takes the selection over, so the kit's view state decides the rows; the grid shows only what the state says | `EntryTable.component.test.ts` |
| grid | a row with the id 0 is taken as no row | the kit gives the entry at position n the row id n + 1 | `AdvancedShell.component.test.ts` |
| grid | no row height from design tokens (a pixel number only) | the kit measures a probe as high as a control and passes that number | `editor.spec.ts` |
| dialog | the SVAR dialog has no role, no name and does not keep Tab inside | the kit sets `role="dialog"`, `aria-modal` and the name, starts the focus on Cancel, wraps Tab and returns the focus to the first command | `EntryTable.component.test.ts`, `editor.spec.ts` |
| inputs | the SVAR dropdown has no native select semantics | a native select on the design tokens for the choice of an enum, the single case that the kit fills with a native control | `Inspector.component.test.ts` |
| inputs | no label tied to a field | the kit gives each SVAR input an id and a text label with `for` | `Inspector.component.test.ts` |
| grid, inputs, dialog | the focus ring of SVAR is its own | one rule in the map of the SVAR variables gives every SVAR element the focus tokens of the kit | `editor.spec.ts` |

## 4. Accessibility results

These are the results of each criterion for the rendered components. The unit tier (jsdom) checks the roles, names and states
that the markup has. The Chromium test `editor.spec.ts` checks the focus, the keyboard and the layout on the rendered page.
No text of the UI or of this document claims conformance to an accessibility standard.

| Criterion | Grid | Input controls | Dialog |
|---|---|---|---|
| role and name | pass: `grid`, `row`, `columnheader`, `gridcell`; the kit names the region around it | pass: a text label with `for` on each input; the group of a field is a `fieldset` with a `legend` | gap, filled: the kit sets `dialog`, `aria-modal` and the name |
| selected and sort state | pass: `aria-sort` on the header, the kit shows the sort text | not applicable | not applicable |
| total count | pass: `aria-rowcount` of the grid and the count text of the kit | not applicable | not applicable |
| keyboard | arrow keys move the selection (SVAR hotkeys); the grid is one Tab stop: the kit takes the header cells out of the Tab order, and the sort by keyboard is the select Sort by and the select Sort direction; `editor.spec.ts` checks that no column header is a Tab stop and that the controls and the header show one sort state; the Tab order of the editor is run in `shell.spec.ts`. The row keys (arrow keys, Home, End, extended selection) are the SVAR hotkeys; no run of this change has proven them | native inputs and SVAR text inputs | `editor.spec.ts` checks that the focus starts on Cancel and stays inside after Tab; Escape cancels (SVAR) |
| focus indicator | pass: one rule gives the focus tokens to SVAR elements; `shell.spec.ts` compares the outline of every Tab stop with the tokens | pass: same rule | pass: same rule |
| focus after close | not applicable | not applicable | pass: the focus goes to the first command of the list (`editor.spec.ts` checks that it is not on the page body) |
| text size 200 percent | the toolbar and navigation are measured in `shell.spec.ts`; the entry commands and the sort and filter controls are measured in `editor.spec.ts`; the grid cells are not measured | `editor.spec.ts` measures the inspector inputs and labels | `editor.spec.ts` measures the delete confirmation and, on toypacket, the new-entry form |

The Chromium tests of `editor.spec.ts` ran green over both synthetic packs in this change. The row keys are the one result in the table that no test of the repository proves.
