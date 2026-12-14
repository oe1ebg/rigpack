# 0043. Two UI shells, kit and product ownership, presentation data and the R15 delta

**Status:** accepted (owner, 2026-12-14)
**Date:** 2026-12-13

## Context

ADR 0030 accepted the UI shell: one package `rigpack-ui`, Svelte 5 components over plain logic modules, a host
`Platform` interface, no write call. The UI audit (`docs/UI-AUDIT.md`) measured that shell and listed gaps in the
edit API, the session, the host contract and the presentation data. Its section 9.4 hands nine questions to this ADR.
The UI workstream now plans two shells over one session: an advanced shell (navigation, grid, inspector) and a
simplified, task-oriented shell. It also plans a split between what the kit owns and what a product owns, a theming
contract and an accessibility contract.

This ADR extends ADR 0030. It extends its section 3 (the package), section 4 (the host Platform interface) and
section 5 (write is out of K4). On acceptance it would supersede in part the folder split of section 3 (the two folders
`src/components` and `src/logic` become the six areas of decision 4) and the `saveFile` result of section 4 (decision 9
lets it return a result). The file of ADR 0030 and its index row are not edited. A status note "superseded in part by
0043" is added to ADR 0030 only when the owner accepts this ADR.

The kit schemas are frozen at 1.0.0 (ADR 0041). Any new property in a dictionary or in the binding API is an additive
minor change that needs the owner's approval line in the frozen record, in the same commit that builds it. This ADR
changes no schema.

SPEC R15 is rewritten for the UI workstream in the same change. The ADR stays proposed. Merging the change means the
owner accepts the R15 delta; the ADR status changes only on the owner's explicit acceptance.

## Decision drivers

- One session, one edit API and one rule set. No second copy of the document or of an edit rule (spec first).
- rigpack holds no radio facts. Presentation data is defined once, and nothing is loaded at run time.
- A product can look and read differently without forking the kit.
- Writing to a radio keeps its own safety review (ADR 0030 section 5, `docs/SAFETY.md`).
- Both shells are usable by keyboard and with scaled text.
- Existing hosts and exports keep working while the structure moves in small steps.

## Considered options

- **Presentation data in the pack dictionary.** Per-field data as optional additive properties. For: defined once,
  carried to every binding and shell, works with no product code. Against: a schema minor change under the freeze, and
  the dictionary then holds display wishes.
- **Presentation data as typed product props.** The product hands labels, groups and help to the UI at mount time. For:
  no schema change. Against: each product repeats data that belongs to a field, and the CLI, MCP and Python bindings do
  not see it.
- **An import is always a new document** (as today). For: simple, nothing to undo. Against: it loses the history and
  makes "apply this file to my open document" a manual copy of channels.
- **A disabled write control with its reason** in the shells. For: users see that writing exists elsewhere. Against: a
  control that looks like a feature invites a write path before its safety ADR exists.
- **A patch history instead of snapshots.** For: small memory. Against: more code and more edge cases now. Deferred.
- **A full component library, or a React library such as Blueprint.** For: ready widgets. Against: size and theming
  cost; a React library is a framework change away from Svelte.
- **One shell with a mode switch inside the components.** Against: two layouts in one component tree mix the shells'
  concerns and tests.

## Decision

### 1. Two shells on one session

The advanced shell (navigation, grid, inspector) is the default. The simplified shell is task-oriented: it walks a
user through a task such as "edit my channels" or "check a file". Both are views over the one session of a document and
the one edit API.

One session holds one document. A host with several windows or tabs creates one session per document.

A shared UI state beside the session holds the current list, the selected entries, the current setting and the active
task. It is not inside a shell's components. Switching shells therefore keeps the edits, the selection and the undo
history.

No shell keeps a second copy of the document or of an edit rule. Every change goes through the edit API.

### 2. Ownership

| Owner | Parts |
|---|---|
| Kit | design tokens, widgets, generic editors, feature screens, both shells, the session |
| Product | navigation content, terms, specialist editors, task definitions, branding, the platform |

Product-specific components stay in the product's repository. An editor moves into the kit only with two real uses or
a clear shared need.

A product hands its parts to the kit as typed values or components at mount time. Nothing is loaded at run time from a
file, a variable or a configuration.

### 3. Presentation data

Recommended: per-field data as optional additive dictionary properties carried by the get results, and navigation and
terms as typed product props.

| Data | Where it lives under the recommendation |
|---|---|
| display label | dictionary, optional field property |
| display unit and format | dictionary, optional field property |
| group of a setting | dictionary, optional field property (flat groups) |
| help text | dictionary: the existing doc text of the field |
| default, step, display order | dictionary, optional field properties |
| navigation entries | typed product props; derived from the dictionary when the product supplies none |
| terms | typed product props |

Nothing is loaded at run time in either option. The kit schemas are frozen at 1.0 (ADR 0041). An optional property is
an additive minor change, and each such change needs the owner's approval line in the frozen record in the same
commit, made in the step that builds it and not in this ADR's run. The get results of the binding API would carry the
new data, as a binding-API schema minor change.

Assumptions for #351, to be checked against the survey (#347):

- one display language; translation is out of scope;
- groups are flat, not nested;
- the survey may change the field list.

The owner accepts this recommendation or picks product props for everything.

### 4. Package form

There is one package, `rigpack-ui`, source-exported as today with no build step. Its internal areas are design,
widgets, editors, features, shells and state. No further npm package is created. Modules in the state area do not
import Svelte, and neither do logic modules.

The existing exports `.` and `./logic` keep working. One new export path is proposed: the token stylesheet (`./tokens.css`).
The move to the new structure happens step by step in later runs.

### 5. Edit API additions

The UI needs four edit kinds. Each becomes a binding-API function in the codec, goes through the one edit engine and is
exposed in every binding by the completeness rule of ADR 0031:

- add at the next free place or at a given position: `channels_add`;
- duplicate: `channels_duplicate`;
- move or reorder: `channels_move`;
- bulk set over several entries: `channels_set_many`.

The names are proposals. Each is a binding-API change whose schema version is a minor version assigned in the brief of
the step that builds it, with the owner's approval line under the freeze.

The functions go through the existing edit engine (references renumbered, derived values recomputed, dangling
references refused), not through session logic over the set function. A bulk change is atomic: the whole change is
applied or the whole change is refused. Each function call is one undo step.

A delete's effect on references is shown before it is committed: the UI runs a trial edit on the plain document, shows
the result, and commits only on confirmation.

The history is a snapshot history with a bounded depth. The default depth is 100 steps, and the product may set it. A
patch history is a deferred option.

### 6. Writing to a radio stays out

The API object of the UI has no write, restore, live get or live set key, and neither shell adds one. A write control
needs its own safety ADR (workstream step 7), which keeps the four conditions of ADR 0030 section 5:

1. Dry run is the default.
2. An explicit live control and a typed confirmation are required.
3. The backup folder is required.
4. The driver's refusals are shown.

Proposed behaviour: no write control in either shell. The considered alternative is a disabled control with its
reason.

A secret shows as a placeholder and is never editable in the UI. It never appears in a history, effect, error or diff
text. The diff view showed secret values until #370; that gap is fixed by #370 (merged), and the diff view now shows
the placeholder.

### 7. Accessibility and UX contract

- Important actions carry text labels.
- Everything works by keyboard.
- Focus is always visible.
- Text scales without loss of function.
- The target is WCAG 2.2 AA. The target is tested, and no document or UI text claims conformance.

Both shells share four states: error, loading, empty and disconnected. They use the same components for them.

An automated accessibility checker would be a new dev dependency and needs the owner's approval. This ADR adds none.

### 8. Test approach

- Unit tier: logic, state and component tests per shell in jsdom.
- Integration tier: the flows of each shell over rigpack-js built from the test product.
- Chromium harness: it mounts either shell. End-to-end cases: the edit flow in each shell; a shell switch that keeps
  edits, selection and undo history; a second theme applied through the tokens only; a keyboard-only run of the main
  flow.

Tests use only the synthetic packs toyclone and toypacket and the generated conformance fixtures. The existing coverage
floor of rigpack-ui applies to the new areas.

### 9. Import as an edit

When a document of the same pack is open, an import is one undoable edit of the open document. It keeps the history and
sets the edited mark. For a different pack, or when no document is open, the import opens a new document, after the
close guard.

The session keeps a saved mark. The session sets it after a successful save, and a new edit clears it. The close guard:
the session exposes the edited state and the shell asks the user.

`saveFile` may return a result that tells a save from a cancel. A host that returns nothing counts as saved, so existing
hosts keep working.

### 10. Theming contract

A product changes colours and type through the design tokens: CSS custom properties with the one kit prefix `--rp-`.
Token groups: colour, type, font family, spacing or density, radius, focus. A product also sets its fonts and the
density.

Smaller layout changes go through named layout slots or layout props, for example a `header` slot in the advanced shell
and a `taskIntro` slot in the simplified shell.

The tokens are the only styling interface a product needs. Internal class names are not part of the contract, and a
product must not override them. A second theme in the harness, applied through tokens only, tests the contract.

### 11. Component base

Criteria: Svelte 5 support, accessibility, licence, maintenance, bundle size, and how a second theme is applied.

The prototype (#349) compares three candidates: the kit's own widgets on the tokens, and two headless Svelte
libraries, Bits UI and Melt UI. The licence and maintenance of each library are confirmed in #349, not asserted here.
A full component library and a React library (for example Blueprint) are considered. The React one is a framework
change away from Svelte and is not chosen.

This ADR adds no dependency. The choice is the owner's after #349.

### 12. Answers to the audit questions

1. One session per document: decision 1. Both shells and any later shell use it.
2. Saved mark set by the session after a successful save; `saveFile` may return a result: decision 9.
3. Add, duplicate, move and bulk set become new functions of the edit API in every binding: decision 5.
4. References and their effect are shown before a delete by a trial edit: decision 5.
5. Presentation data: per-field data in the dictionary, navigation and terms as product props: decision 3.
6. Host additions: the save result is an optional `Platform` member. Recent files and stored preferences go in a
   separate optional host interface. Window and title state reaches the host through a subscription to the session.
   File association works through the host calling open. Existing hosts keep working without change.
7. Bounded snapshot history, default 100: decision 5.
8. A secret is a placeholder and never editable: decision 6.
9. The survey's generic needs flow into #351 against the assumptions of decision 3 (#347).

## Consequences

- The kit grows two shells and a state area. The one session stays the only place for edit logic.
- Presentation fields and four edit functions each need a schema minor change under the freeze, with the owner's
  approval line, in the steps that build them.
- Products supply navigation, terms and branding as typed values and no longer copy field data.
- Both shells cost twice the component and end-to-end tests, under the existing coverage floor.
- Existing hosts and the exports `.` and `./logic` keep working.
- Open owner choices: the presentation data location, the import rule, the write control, and the component base after
  #349.
