# releases Specification

## Purpose

A kit release is a signed semver tag with a draft GitHub Release. This capability states what the repository holds and checks for releases.

## Requirements

### Requirement: R17.1 Signed semver tags
A release SHALL be a semver tag signed by the owner, in the form `vX.Y.Z`.

Tests: tools/tests/test_release.py, tools/tests/test_release_workflow.py

#### Scenario: Tag and versions disagree
- **WHEN** `tools/release.py check vX.Y.Z` runs and a version place or the CHANGELOG does not match the tag
- **THEN** the check fails

### Requirement: R17.2 GitHub Releases
A tag SHALL produce a draft GitHub Release with notes from `CHANGELOG.md`, a source archive and `SHA256SUMS` ([ADR 0029](../../../docs/adr/0029-releases.md)).

Tests: tools/tests/test_release_workflow.py, tools/tests/test_release.py

#### Scenario: A tag is pushed
- **WHEN** the release workflow runs on a tag
- **THEN** it creates a draft release with the source archive and `SHA256SUMS`

### Requirement: R17.3 A tag builds every artefact
A tag SHALL build every artefact of the test product: the wheel, the npm tarball and the binary `rigpack-testkit`, as workflow artifacts only. These files SHALL NOT be attached to the release: the draft release gets only the source archive and `SHA256SUMS`.

Tests: tools/tests/test_release_workflow.py

#### Scenario: The proof build runs
- **WHEN** the release workflow runs on a tag
- **THEN** it builds the wheel, the npm tarball of `packages/rigpack-js` and `rigpack-testkit` as workflow artifacts

### Requirement: R17.4 npm packages and Cargo consumers
Products SHALL publish their packages, and the kit SHALL publish no package ([ADR 0029](../../../docs/adr/0029-releases.md)). Cargo consumers SHALL pin a tag.

Tests: no test

#### Scenario: A product consumes the kit
- **WHEN** a product depends on the kit
- **THEN** it pins a git tag or the source archive of a release

### Requirement: R17.5 Actions pinned to a SHA
Every GitHub Action SHALL be pinned to a full commit SHA, and a CI job SHALL fail on an action that is not.

Tests: tools/tests/test_check_action_pins.py

#### Scenario: An unpinned action
- **WHEN** a workflow uses `owner/repo@v1`
- **THEN** `tools/check_action_pins.py` fails

### Requirement: R17.6 Release flow document
`docs/RELEASING.md` SHALL describe the release flow ([docs/RELEASING.md](../../../docs/RELEASING.md)).

Tests: tools/tests/test_release.py, tools/tests/test_docs_agree.py

#### Scenario: A person releases
- **WHEN** a person reads `docs/RELEASING.md`
- **THEN** it lists the bump, the review, the full tier, the signed commit and tag, the workflow and the draft release
