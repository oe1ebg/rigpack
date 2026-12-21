## 1. Capabilities

- [x] 1.1 Write the capability `repository-tooling` (R1) with its requirements, scenarios and `Tests:` lines
- [x] 1.2 Write the capability `seed` (R2) with its requirements, scenarios and `Tests:` lines
- [x] 1.3 Write the capability `kit-schemas` (R3) with its requirements, scenarios and `Tests:` lines
- [x] 1.4 Write the capability `field-codec` (R4) with its requirements, scenarios and `Tests:` lines
- [x] 1.5 Write the capability `lossless-documents` (R5) with its requirements, scenarios and `Tests:` lines
- [x] 1.6 Write the capability `check-framework` (R6) with its requirements, scenarios and `Tests:` lines
- [x] 1.7 Write the capability `pack-interface` (R7) with its requirements, scenarios and `Tests:` lines
- [x] 1.8 Write the capability `protocol-framework` (R8) with its requirements, scenarios and `Tests:` lines
- [x] 1.9 Write the capability `gate` (R9) with its requirements, scenarios and `Tests:` lines
- [x] 1.10 Write the capability `transports-driver` (R10) with its requirements, scenarios and `Tests:` lines
- [x] 1.11 Write the capability `synthetic-packs` (R11) with its requirements, scenarios and `Tests:` lines
- [x] 1.12 Write the capability `bindings` (R12) with its requirements, scenarios and `Tests:` lines
- [x] 1.13 Write the capability `cli-shell` (R13) with its requirements, scenarios and `Tests:` lines
- [x] 1.14 Write the capability `mcp-shell` (R14) with its requirements, scenarios and `Tests:` lines
- [x] 1.15 Write the capability `ui-shell` (R15) with its requirements, scenarios and `Tests:` lines
- [x] 1.16 Write the capability `tests-coverage` (R16) with its requirements, scenarios and `Tests:` lines
- [x] 1.17 Write the capability `releases` (R17) with its requirements, scenarios and `Tests:` lines
- [x] 1.18 Write the capability `switchover` (R18) with its requirements, scenarios and `Tests:` lines
- [x] 1.19 Write the capability `capability-matrix` (R19) with its requirements, scenarios and `Tests:` lines
- [x] 1.20 Write the capability `secret-fields` (R20) with its requirements, scenarios and `Tests:` lines
- [x] 1.21 Write the capability `table-edits` (R21) with its requirements, scenarios and `Tests:` lines

## 2. Charter and proposal

- [x] 2.1 Write `openspec/project.md` from `SPEC.md` (all sections, an index of the 21 capabilities in place of the requirements table)
- [x] 2.2 Write the proposal with the mapping of the old requirements and the conflicts between old text and code

## 3. Archive

- [x] 3.1 Validate the change in strict mode
- [x] 3.2 Archive the change so that `openspec/specs/` holds the 21 capabilities
- [x] 3.3 Validate all capabilities and the archive

## 4. Decision log

- [x] 4.1 Move `SPEC.notes.md` to `openspec/notes.md` and append the line for this change
- [x] 4.2 Move the `merge=union` rule in `.gitattributes` to `openspec/notes.md`

## 5. Remove SPEC.md

- [x] 5.1 Check the links of `openspec/project.md`
- [x] 5.2 Remove `SPEC.md`

## 6. References

- [x] 6.1 Update `AGENTS.md` (what this is, the layout, the section "Requirements (OpenSpec)", the other mentions)
- [x] 6.2 Update `README.md`, `docs/SAFETY.md` and `docs/SWITCHOVER.md`
- [x] 6.3 Re-point the tests in `tools/tests/` and keep each test's intent
- [x] 6.4 Check `tools/`, `Justfile`, `docs/`, `pyproject.toml` and `spec/` for code that reads the two files
