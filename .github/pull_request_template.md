## What

<!-- one paragraph: what changes and which SPEC requirement (R-id) or ADR it serves -->

## Checklist (SPEC R16, AGENTS.md)

- [ ] Every new or changed **file read or write path** and **radio-handling path** has tests in **both** tiers (unit and integration).
- [ ] Spec first, code second: no table or constant is duplicated outside the spec.
- [ ] rigpack holds no fact about a real radio: no model name, command, layout or signature.
- [ ] No reference to any oracle or research material (deny-list check passed locally).
- [ ] No real data, vendor material or derived files added. `conformance/` regenerates byte for byte.
- [ ] Structural decision? ADR written and listed in `docs/adr/README.md`.
- [ ] New third-party GitHub Action? SHA-pinned with version comment, and the allowlist entry the owner has to add is named.
- [ ] `tools/ci.sh` green locally (`--integration` if radio or file paths changed).
- [ ] Touches a gate, an allowlist mechanism or a safety invariant (R9, R10)? The owner's explicit approval is linked here.
