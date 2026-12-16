# 0045. SVAR as the component base of the UI

**Status:** accepted (owner, 2026-12-16)
**Date:** 2026-12-16

## Context

ADR 0043 left one choice open: whether the UI package takes a component base, and which one. `docs/UI-PROTOTYPE.md` compares
the own widgets with two candidates (`bits-ui` and `melt`) and states that a new runtime dependency needs the owner's
approval. The channel editor needs a grid with search, sort, filter, selection and keyboard handling, input controls and a
dialog. The owner decided on 2026-12-16 to use the SVAR component library for them.

## Decision drivers

- Offline use: no font, icon, style or script loads from a network (ADR 0030).
- The kit's design tokens stay the only theming contract of a product (ADR 0043).
- The accessibility requirements of R15 stay in force and are tested, not assumed from the claims of a library.
- One session and one edit API: a component never holds a second copy of the document.
- Licences fit the project's policy; the version is pinned exactly.

## Considered options

- **Own widgets only.** No dependency. The grid with sort, filter and keyboard handling is the largest part to write and test.
- **`bits-ui` or `melt`** (the prototype comparison). Headless primitives for a combobox or a menu; no grid.
- **SVAR** (`@svar-ui/svelte-grid` and `@svar-ui/svelte-core`). A grid, input controls, buttons and a dialog, MIT licence, Svelte 5.

## Decision

The owner chose SVAR on 2026-12-16. The UI package has two runtime dependencies, pinned exactly: `@svar-ui/svelte-grid` 2.7.7
and `@svar-ui/svelte-core` 2.6.3. Both are MIT and name `svelte ^5.0.0` as peer range; the package's Svelte version is unchanged.

- **Licences.** A test walks every transitive runtime dependency as installed and fails when one has no licence statement or
  a licence outside the allow list of `deny.toml`. `docs/UI-EDITOR.md` lists each one with version and licence.
- **Offline.** The kit sets `fonts={false}` where it uses the SVAR theme component, and no page holds a link or a style
  import to another origin. A browser test blocks every other origin.
- **Tokens.** One stylesheet maps the SVAR CSS variables to the `--rp-` design tokens. It holds no literal colour and no
  literal font family. A product still themes the kit through the tokens only.
- **Gaps.** Where SVAR has no component or fails a criterion, the kit fills the gap through the public interface of the
  component or with a native control on the tokens. The grid is not replaced; if it cannot meet a criterion, the work stops.
  `docs/UI-EDITOR.md` lists each gap and its test.
- **State.** The kit's own state decides which entries are visible and in which order. The grid never owns the document.
- **Candidates.** `bits-ui`, `melt` and `@internationalized/date` stay development dependencies of the comparison page; no
  source file of the package imports them.
- **ADR 0043** is not edited. This ADR makes the choice that it left open. No schema, binding or safety path changes.

## Consequences

- A product that installs `rigpack-ui` gets the two SVAR packages and their dependencies with it.
- Each SVAR update is a reviewed change: the version stays exact, the licence test runs again, the accessibility tests run on the new version.
- The project has no dependency audit for npm packages (ADR 0030 section 9); the licence test is the rule for these two.
- The own widgets stay for what SVAR does not provide; they are not removed.
