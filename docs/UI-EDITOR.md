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
| Show and change a reference between lists | G-E5 | covered | the reference picker and the collection editors (section 6, with its open items) |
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
| grid | the selected state of a row (`aria-selected`) is set only in tree mode | the kit writes `aria-selected` true or false on each rendered data row, again after each change of the rows | `keys.spec.ts`, `gridAria.component.test.ts` |
| grid | `aria-rowcount` and `aria-rowindex` count only the rendered part of a list | the kit writes the row count as the entries of the view plus the header row, and the row index as 1 on the header and n + 1 on the n-th entry of the view | `keys.spec.ts`, `gridAria.component.test.ts` |
| grid | Home and End do not select the first and the last row, and Shift+Arrow does not extend the selection | the kit handles the arrow keys, Home, End and Shift+Arrow through the public `hotkeys` property, scrolls the row into view and keeps the focus in the grid | `keys.spec.ts`, `gridKeys.test.ts` |
| grid, inputs, dialog | the focus ring of SVAR is its own | one rule in the map of the SVAR variables gives every SVAR element the focus tokens of the kit | `editor.spec.ts` |

## 4. Accessibility results

These are the results of each criterion for the rendered components. The unit tier (jsdom) checks the roles, names and states
that the markup has. The Chromium tests (`editor.spec.ts`, `keys.spec.ts`, `shell.spec.ts`, `tokens.spec.ts`) check the focus,
the keyboard, the states and the layout on the rendered page. No text of the UI or of this document claims conformance to an
accessibility standard.

| Criterion | Grid | Input controls | Dialog |
|---|---|---|---|
| role and name | pass: `grid`, `row`, `columnheader`, `gridcell` (`keys.spec.ts`); the kit names the region around it (`EntryTable.component.test.ts`) | pass: a text label on each input (`Inspector.component.test.ts`); the fields of a group are a `fieldset` with a `legend` (`EditorFlows.component.test.ts`) | gap, filled: the kit sets `dialog`, `aria-modal` and the name (`EntryTable.component.test.ts`) |
| selected state | gap, filled: SVAR sets `aria-selected` only in tree mode, the kit sets it on each data row (`keys.spec.ts`) | not applicable | not applicable |
| sort state | pass: `aria-sort` on the header, and the controls of the kit show the same state (`editor.spec.ts`) | not applicable | not applicable |
| total count | gap, filled: SVAR gives a wrong count (the rendered rows), the kit sets `aria-rowcount` and `aria-rowindex` (`keys.spec.ts`); the count text is the kit's own | not applicable | not applicable |
| row keys | gap, filled: Arrow Up, Arrow Down, Home, End and Shift+Arrow, in the order of the view (`keys.spec.ts`) | not applicable | not applicable |
| keyboard use | the grid is one Tab stop: no column header is one (`editor.spec.ts`); sorting by keyboard is Sort by and Sort direction (`editor.spec.ts`); a bulk set, a duplicate and a move run by keyboard alone (`keys.spec.ts`) | Enter commits a text or number field and the focus stays (`keys.spec.ts`, `tests/integration/editor.component.test.ts`) | the focus starts on Cancel and stays inside after Tab (`editor.spec.ts`); Escape cancels (`keys.spec.ts`) |
| focus indicator | pass: `shell.spec.ts` compares the outline of every Tab stop with the tokens | pass: `tokens.spec.ts` checks the outline of an inspector input | not tested |
| focus after close | not applicable | not applicable | pass: the focus is not left on the page body (`editor.spec.ts`) |
| text size 200 percent | the toolbar and navigation are measured in `shell.spec.ts`; the entry commands and the sort and filter controls in `editor.spec.ts`; the grid cells are not measured | `editor.spec.ts` measures the inspector inputs and labels | `editor.spec.ts` measures the delete confirmation and, on toypacket, the new-entry form |

## 5. Settings, findings and shared states

The advanced shell has a Findings section, a grouped settings form with its own search and help in the inspector, and one form
for loading, empty, error and partial-failure states. `packages/rigpack-ui/README.md` describes their behaviour. The contextual
help uses the field data of `settingsGet`; it does not show the dictionary's help text, because the get results do not carry it.
The browser tests are in `packages/rigpack-ui/tests/e2e/settings.spec.ts`. Import as one undoable edit and the close guard stay
open (ADR 0043 decision 9).

## 6. Membership, order and reference editors (slice 2)

A field or setting for which the core returns `references` has one of these editors. Everything they show comes from the column or
setting data (`type`, `references`, `limits`) and from the entries of the target lists. The package names no list, field or limit.

| Editor | Component | What it does | Uses in the synthetic packs | Survey needs |
|---|---|---|---|---|
| Membership | `MembershipEditor` | adds and removes members of a collection | toyclone `scan_list`; toypacket `tp.lists` `members`, `tp.crews` `crew`, `tp.teams` `members` | N1, N5, N7 |
| Order | `OrderEditor` | moves a member of a collection with a stored order | toyclone `scan_list`; toypacket `tp.lists` `members`, `tp.crews` `crew` | N3 |
| Reference picker | `ReferencePicker` | picks one target by name | toypacket `tp.lists` `priority`, `tp.teams` `lead` | N5, N6 (in part) |

- A `bitmap` collection states that the order is not stored. Every other collection states that the order is stored and that the
  dictionary does not declare its effect. A limit that the core does not give is shown as not declared.
- One tag beside a whole list of plain values names the list of every member. Another list is offered only while the
  collection of an entry is empty, and the edit then sends the tag with the members.
- The name of a target is the column that the reference's `name_key` names (the `name` of the target table, ADR 0048). Without
  one it is the first text column of the target list, and the editor says which column it uses. The address is always shown. A
  redacted column is never a name or a substitute.
- A name is empty when it is missing, or when its text is empty or only whitespace. One function of the shared logic decides
  this, and the picker, the grid cell and the membership editor use its result. An empty name with a declared `substitute_key`
  shows the substitute, marked with the text `(substitute)`, as `3: 433.500 MHz (substitute)`: a number in its display format
  with the display unit (0 is a value), text as it is. A substitute is never shown as a name, and a name is shown without the mark
  also when a substitute is declared. When the substitute is missing or empty too, the target looks as it did before. The search
  of the picker matches the substitute text and the address. The mark is text, so it is part of the accessible name of the option
  and of the controls of a member.
- The value that the UI writes for a reference has the form that the document stores: `{index, name}` where the document holds
  that, a bare number everywhere else. The key `name_key` says where a name comes from, not how a value is stored. A bulk set
  over entries with different values and the new-entry form write a bare number, which the core accepts for every reference.
- A target that is a member already is not offered again. Repeats that a file holds are shown and kept.
- A grid cell of a reference shows each stored number with the name of its target (`2: Beta`), by the same rule as the picker;
  a collection cell lists its members. A value without a target or a name, and a `none` value, stay the stored value. Search,
  sort and filter work on the stored value, so a filter does not match a target's name.
- In a bulk set of a tagged reference, the picker offers the list of the tag that the entries share. When their tags differ it
  offers the list chosen in "Target list" (the first one until then), and each write carries that tag.
- The delete confirmation lists each reference to a deleted entry and what it becomes, from the trial delete of the core.
  References that only get another number are counted. Every other value that differs is listed: in the lists, in the settings
  and in the rest of the document. A list of the document that only gets shorter or longer is not walked (it follows the
  entries that exist). "No other value changes" shows only when there is none. A refused delete lists its referrers, with a
  button for each field that the UI can edit. A reference that the delete clears can fire the dependency effects of its referrer
  (row F41). The confirmation then lists each companion field that changes, with its place, its old and its new value and the
  field whose clearing caused it, once (not again among the other values). When a lock forbids the change of a companion field,
  the core refuses the delete: the confirmation shows the finding and offers no Delete button.

Open points, with the owner's decisions of 2026-12-18:

| Point | Decision | Reason |
|---|---|---|
| Groups of fixed slots (N4) | blocked | the core row F48 is not built |
| Companion resets (the rest of N6) | built | the trial delete of the core reports the dependency effects of a cleared reference (row F41) |
| Declared substitute names (N13) | built | the table `name` with `substitute` (ADR 0048): the core gives `name_key` and `substitute_key`, the UI shows the marked substitute for an empty name |
| The meaning of a member order | blocked | needs a schema change |
| Target names in the grid cells | built | from the existing `name_key` data, a change of the UI only |
| Collections in a bulk set | later work | not built here |
| A change of the target list of a tagged setting | open | `settingsSet` takes one setting, so a tagged single reference and a setting collection with one tag offer the list of the stored tag only, and nothing for a tag that no reference names |

## 7. The simplified shell (ADR 0043)

`mount({ target, api, platform, shell: 'simplified', tasks, host, taskIntro, labels })` starts the task-oriented shell. It runs
over the same session and the same shared UI state as the advanced shell. It edits offline. It has no write, restore, live get
or live set control, it asks the Platform for no transport, and a read stays in the App and the advanced shell. It shows the
read status of the shared state.

### Landing page

The landing page has: the open action, the recent files of the host, the tasks of the product, the kit entries "Check a file",
"Edit channels" and "Edit settings" (they open the kit's editors), the state of the open file (name, pack, edited mark, counts
of errors and warnings, a control that shows the findings) and the radio status. Without a document the tasks are disabled and
say why.

### Task definitions

A product hands `tasks: readonly TaskDefinition[]` to `mount`. A `TaskDefinition` has an `id`, a `title`, an optional `intro`
and `steps`, each a `TaskStep`:

| Type | `kind` | Properties besides `title` |
|---|---|---|
| `ChooseListStep` | `choose-list` | `lists`: the lists to offer (all by default) |
| `EditEntriesStep` | `edit-entries` | `list`: the list to edit (the chosen one by default) |
| `EditSettingsStep` | `edit-settings` | `keys` or `group` (all settings by default) |
| `CheckFindingsStep` | `check-findings` | none |

The kit adds the review step: the changes since the task started (from `diff`, a secret value shows as its placeholder) and
every finding. No property hides a finding. A definition with an unknown step kind, list, setting key or group is shown as not
available, with the name. The steps use the kit's editors, so every change goes through the session's edit functions. The
`taskIntro` snippet of `mount` is shown above the first step and receives the definition. `ShellLabels` (`labels`) holds the
product's terms: `simplifiedView`, `advancedView`, `checkFile`, `editChannels`, `editSettings`. The kit does not use a label
that contains the word for a novice mode. A running task is an `ActiveTask` in the shared UI state. `DocumentFacts` is what
`taskProblem` checks a definition against, and `HistoryReach` says how far the history leads.

### Recovery

- Back keeps the edits and the chosen list. A step with a refused input keeps Next disabled until the input is good.
- Cancel without an edit leaves the task. Else it asks: keep the edits, or undo them through the session's undo to the document
  at the start of the task. When the history does not lead there, the frame says how far it goes and keeps the edits.
- Before a file is opened or closed while the document has unsaved edits, the shell asks. A new or closed file ends the task.

### Host interface for recent files and preferences

`host?: HostStorage` is separate from the Platform, and every member is optional: `listRecent`, `openRecent`, `recordRecent`
(once after each successful open and save), `clearRecent`, `getPreference` and `setPreference`. A `RecentEntry` is a `name`
and an opaque `ref`: the kit stores no path. The only `PreferenceKey` is `shell`, with a `PreferenceValue` that names a
`ShellChoice`. `RecentList` is the kit's state of the list.

### Shell switch

The advanced and the simplified shell each have a control that switches in place ("Simplified view", "Advanced view"). The
focus goes to the main heading. The document, the edited mark, the history, the selection and the task with its step stay. The
choice is stored as the `shell` preference. A `mount` without `shell` starts the stored shell, else the App. An explicit
`shell` ignores the preference. The switch is disabled while the advanced shell reads or writes.
