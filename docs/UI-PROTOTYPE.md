# UI prototype: the advanced shell, the tokens and the component-base comparison

UI workstream, step 4 (SPEC R15, ADR 0043). It adds the design tokens, the advanced shell as a prototype beside the existing
`App`, and a comparison of three component bases for the owner to choose from. Examples use only the synthetic packs `toyclone`
and `toypacket`. The owner chooses the component base after review; this document only recommends.

## 1. What was built

- **Tokens**: `packages/rigpack-ui/src/design/tokens.css`, exported as `rigpack-ui/tokens.css`. Every property starts with
  `--rp-`. Groups: colour, type, font family, spacing and density, radius, focus. Light is the default; `data-rp-scheme="dark"`
  (or a dark system setting when no scheme attribute is set) gives dark. `data-rp-density="compact"` gives smaller spacing.
- **Shared UI state**: `src/state/` (no Svelte): `ui.ts` (view or list, selected entry, current setting, find text, radio status)
  and `find.ts` (the function that matches entries against the find text). The state keeps no document: every edit goes
  through the session.
- **Advanced shell**: `src/shells/AdvancedShell.svelte`. Toolbar (`Actions`), navigation (`Sections`), workspace, inspector
  (`Inspector`), a findings area (`Findings`) that takes no space while the check has no findings, and a status line
  (`Status`) with four separate items: file, changes, check and radio. A host starts it with `mount({ shell: 'advanced' })`;
  the default stays the existing `App`. The shell takes optional `scheme`, `density` and a `header` snippet (the named layout slot).
- **Second theme**: `tests/e2e/harness/second-theme.css`. It holds only `--rp-` declarations (other colours, system font stacks,
  compact density) and changes no kit component.
- **Comparison page**: `tests/e2e/harness/compare.html`. It renders the synthetic channel grid of a `toyclone` fixture three times:
  on the kit's own widgets, on `bits-ui` and on `melt`. The candidates are devDependencies of rigpack-ui for the harness only; no
  source file of the package imports them (the shape test checks this).

## 2. Review scenarios and review screens

Scenarios: (1) open a file with a finding and see the findings area, (2) open the basic image, (3) find an entry, (4) edit it in
the inspector, (5) undo and redo, (6) save the edited file. `tests/e2e/shell.spec.ts` runs them in Chromium in the light scheme,
the dark scheme and the second theme, and writes one screenshot per step to
`packages/rigpack-ui/test-results/review/<variant>-<step>.png`. That folder is inside the Playwright output folder, which git
ignores; nothing there is committed.

```bash
pnpm -r build
pnpm --filter rigpack-ui run test:e2e -- shell.spec.ts
# open packages/rigpack-ui/test-results/review/
```

To look at the shell by hand, serve the harness (`pnpm exec vite --config tests/e2e/harness/vite.config.ts`) and open
`/?shell=advanced`, with `&scheme=dark`, `&density=compact` or `&theme=second`. The comparison page is `/compare.html`.

## 3. Comparison of the component bases

| Candidate | Svelte 5 | Accessibility (`tests/e2e/compare.spec.ts`) | Licence | Maintenance | Bundle size (gzip, bytes) | Effort of the second theme |
|---|---|---|---|---|---|---|
| Own widgets on the tokens | Svelte 5.59.2, the package's own | native `select` and `button`: keyboard, focus and names come from the browser; tested | MIT, the repository's own | none beyond the kit | not measured in this round (see below) | none: the tokens are the contract |
| `bits-ui` 2.22.0 | peer `svelte ^5.33.0` | tested for keyboard use, visible focus and names; the run records the result | MIT | latest 2.24.1 of 2026-12-11, regular releases | not measured in this round (see below) | the test records whether anything beyond `--rp-` tokens was needed |
| `melt` 0.44.0 | peer `svelte ^5.30.1` | tested for keyboard use, visible focus and names; the run records the result | MIT | latest 0.44.0 of 2026-01-04 | not measured in this round (see below) | the test records whether anything beyond `--rp-` tokens was needed |

Licence and maintenance come from the owner-supplied registry facts of 2026-12-14 and the package metadata. `bits-ui` needs
`@internationalized/date` 3.12.4 as a peer; all three packages are MIT.

**Bundle size.** The sandbox of this round could not install the candidates, so the sizes were not measured and the cells say so.
To measure them: build the harness and read the gzip size that Vite prints for each candidate's chunk (`Own`, `Bits`, `Melt`):

```bash
pnpm --filter rigpack-ui exec vite build --config tests/e2e/harness/vite.config.ts --outDir ../../../test-results/bundle --emptyOutDir
```

The output goes to `packages/rigpack-ui/test-results/bundle`, which git ignores. Record the three numbers here when they exist.

## 4. Recommendation to the owner

If a component base is wanted at all, choose **`bits-ui`**: it is the more actively maintained of the two (a release five days
before the facts were taken, against a last release of 2026-01-04 for `melt`), it ships styled-by-you primitives that take the
`--rp-` tokens, and its Svelte range matches the package's Svelte 5. The kit's own widgets already work with the tokens and need
no dependency; adopt a base only for widgets the own set cannot provide well, such as a combobox or a menu. **A new runtime
dependency needs the owner's approval**, and the owner makes the choice after reviewing the screens and the comparison test
report.
