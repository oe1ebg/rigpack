## MODIFIED Requirements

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
