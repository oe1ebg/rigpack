# 0051. The requirements live in OpenSpec

**Status:** accepted (owner, 2026-12-22)
**Date:** 2026-12-22

## Context

The requirements R1-R21 sit in one table in `SPEC.md`, next to the charter (goals, non-goals, glossary, risks, milestones
and the build handoff). `SPEC.notes.md` is the decision log. This has three weak points:

- A change of behaviour has no place of its own. Its proposal, its design and its tasks live in an issue, a PR body or a run
  log, and they are gone from the tree after the merge.
- One file mixes rules that a test checks with text about the project. A reader cannot tell which part is a requirement.
- Nothing checks the form of a requirement, or that it names the tests that prove it.

OpenSpec (https://github.com/Fission-AI/OpenSpec) keeps requirements as capabilities in `openspec/specs/<capability>/spec.md`
and each change as a folder with a proposal, a design, tasks and the delta of the requirements. An archived change stays in
the tree. A CLI validates the files.

In this repository the word "spec" already means the pack spec: `spec/`, `packs/*/spec`, the crate `rigpack-spec`,
`tools/spec_check.py`, `just spec` and the CI step "spec". That name must not be used for anything else.

## Decision drivers

- A rule of behaviour is stated once, in one place, with the tests that prove it.
- A change of behaviour leaves a record: why, how and what was built.
- Hard-to-reverse decisions stay in ADRs (ADR 0001). No second record for them.
- The tool is pinned and sends nothing out. CI never needs the network beyond `pnpm install`.
- No existing name changes. The two meanings of "spec" never meet.

## Considered options

1. **Keep the `SPEC.md` table.** Nothing changes. The weak points above stay.
2. **OpenSpec only for the requirements of behaviour, `SPEC.md` kept for the rest.** Two homes for requirements, and the
   name `SPEC.md` stays beside the pack spec and OpenSpec.
3. **OpenSpec for everything.** One capability per requirement R1-R21. The charter goes to one free-form file. `SPEC.md` is removed.

## Decision

Option 3.

- The requirements live in OpenSpec capabilities `openspec/specs/<capability>/spec.md`, one capability per requirement R1-R21.
- A rule has the ID `R<n>.<m>`. `R<n>` is the old requirement number, and it is never renumbered, also not when a capability
  ends. `<m>` counts the rules of the capability.
- `SPEC.md` is removed. Its charter (status line, goals G1-G6, non-goals, glossary, risks, milestone plan and handoff) moves to
  the free-form file `openspec/project.md`. OpenSpec does not read that file.
- The decision log `SPEC.notes.md` moves to `openspec/notes.md`. It stays append-only.
- ADRs stay the record of hard-to-reverse decisions. The `design.md` of a change links the ADR and never restates it.
- Naming: OpenSpec is always called "the requirements". The recipes are `just reqs` and `just reqs-validate`. The CI check is
  named "requirements". The section of the guide is "Requirements (OpenSpec)". The test file is `tools/tests/test_requirements.py`.
  Nothing that exists is renamed.
- The CLI `@fission-ai/openspec` is a dev dependency of the private workspace package `tools/reqs`, because the workspace root holds no dependency of its own. It is pinned to an exact version. It runs through
  `just reqs`, with `OPENSPEC_TELEMETRY=0` and `DO_NOT_TRACK=1`. `tools/ci.sh` validates inside its javascript step, which is
  the only step with `node_modules`.
- The house rules sit in `openspec/config.yaml` (rules for each artifact) and are checked without Node by
  `tools/tests/test_requirements.py`: each rule has `SHALL` and a scenario with WHEN and THEN, and exactly one `Tests:` line
  that names existing paths. A capability of the tiered requirements (R8, R9, R10, R12, R13, R14) names tests of both tiers.
- Every change of behaviour is an OpenSpec change `openspec/changes/<issue>-<slug>/`, archived in the same pull request.
  A refactor, a tooling, CI or docs change needs none.
- A change of R9 or R10 (the gate, the driver) needs the owner, as before. The proposal says so in its first line.

## Consequences

- Good: each requirement has an ID, a scenario and named tests, and a check enforces this.
- Good: the proposal, the design and the tasks of a change stay in the tree after the merge.
- Good: the name `SPEC.md` is gone, so "spec" means the pack spec only.
- Bad: a new dev dependency, and a node install is needed to validate the requirements. The tests of the house rules run without it.
- The move is built in the same pull request as this ADR: the 21 capabilities with 185 requirements, the charter in
  `openspec/project.md`, the log in `openspec/notes.md`, the references in `AGENTS.md`, `.gitattributes`, the docs and the
  tests, and the removal of `SPEC.md`. The archived change `openspec/changes/archive/2026-12-22-baseline/` maps every
  sentence of the old rows to its new ID and lists where the old text and the code differ. `.github/**` needed no change.
- Open: `.archon/factory.json` is a protected path. Before the next factory run the owner sets `spec_files` to
  `openspec/project.md` and `openspec/specs/*/spec.md`, and a `requirement_pattern` that admits an ID such as `R9.2`.
- Accepted ADRs that name `SPEC.md` or `SPEC.notes.md` keep their wording as history.
