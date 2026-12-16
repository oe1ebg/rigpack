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
| Duplicate an entry | G-E2 | covered | `duplicateChannel` over `channelsDuplicate` |
| Move an entry (by position, to a free slot) | G-E1 | covered | `moveChannel` over `channelsMove`; the refusal of the core is shown |
| Set one field of several entries in one step | G-E3 | covered | `setChannels` over `channelsSetMany`; one undo step |
| Delete several entries after a preview of the effect | G-E5 | covered | `previewDelete` (trial delete) and `deleteChannels` after confirmation |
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
| grid | no link from a finding to its field | the kit selects the entry and puts the focus in the inspector | `AdvancedShell.component.test.ts` |

The result of each accessibility criterion of the grid, the input controls and the dialog is recorded here when the Chromium
tests have run on the rendered components.
