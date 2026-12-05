# 0029. Releases of the kit

**Status:** accepted; the follow-up on how pnpm consumes the package from a subdirectory is answered by [ADR 0036](0036-js-packages-as-git-dependencies.md): a sub-path at a commit
**Date:** 2026-11-26

## Context

SPEC R17 reads: "semver tags signed by the owner; GitHub Releases; npm packages to GitHub Packages; Cargo consumers
pin a tag. Every GitHub Action is pinned to a full commit SHA." Its verification reads: "A tag builds every artefact.
A CI job fails on an action that is not pinned to a SHA. `docs/RELEASING.md` describes the flow." The K3 end
criterion says that the test product builds a wheel, an npm package and a CLI from the synthetic packs. Releases are
part of K3.

What exists today:

- `tools/check_action_pins.py` and the CI job that runs it in `ci.yml` cover the pin half of R17.
- There are no tags, no `CHANGELOG.md` and no `docs/RELEASING.md`.
- The workspace version is 0.1.0. It sits in the root `Cargo.toml` (workspace version), the root `package.json`,
  `packages/rigpack-js/package.json` and `products/testkit/py/pyproject.toml`. The root `pyproject.toml` (repository
  tooling, version 0.0.0) is a different thing.
- The Rust crates are consumed by products as pinned git tags. Nothing goes to crates.io.
- `packages/rigpack-js` is `private: true`. Per ADR 0025 it embeds the wasm of exactly one product, so the kit alone
  has no complete npm package.
- The test product (`products/testkit/*`) is never released (ARCHITECTURE.md, AGENTS.md). It exists to prove that a
  product builds.
- `.github/**` is a protected path: a factory run cannot change it.
- jayt has a release flow (jayt ADR 0008: a signed tag, a draft release, a release tool with subcommands). It is the
  model here, minus what a kit does not need.

## Decision drivers

- R17 and its verification: a tag must build every artefact, and the owner alone signs tags.
- "Never released" for the test product.
- Private-repository CI minutes: Linux counts 1x, Windows 2x, macOS 10x of the included minutes.
- No new third-party dependency, no signing secret, no public registry.
- The protected `.github/**` and the rule that the owner merges.

## Considered options

Release content (what a tag releases):

1. (a) Source-only releases: a source archive and a checksum file. Builds on Linux only (1x), and only the archive.
   Pro: cheapest, simplest. Con: nothing proves on the tag that a product builds, so "a tag builds every artefact"
   would be empty.
2. (b) Source-only releases plus the test product's wheel, npm tarball and CLI built on every tag and uploaded as
   workflow artifacts, not attached to the release. Builds on Linux only (1x). Pro: the tag is proven to build
   everything and the release stays a kit release. Con: one extra Linux build per tag.
3. (c) Attach the test product's artefacts to the release. Builds on Linux, Windows and macOS (1x + 2x + 10x = 13x)
   to offer every platform. Pro: downloadable binaries. Con: contradicts "never released", brings a notices
   obligation and costs 13x per tag.

npm (what goes to GitHub Packages):

1. (a) A product-neutral rigpack-js package without wasm, completed by a product with its own wasm crate. Pro: a
   kit package exists for products. Con: new design (the package has no embedded wasm, contrary to ADR 0025), and
   no product needs it yet.
2. (b) No kit npm package. Each product publishes its own package built with rigpack-js, and rigpack publishes
   nothing to npm until a product needs it. Pro: no new surface, no `packages: write`. Con: R17's npm wording is met
   by products only.
3. (c) Publish the test product's package. Con: contradicts "never released" and puts a toy package in a registry.

## Decision

**Release content: option (b).** A signed tag gives a draft GitHub Release with notes, a deterministic source archive
and `SHA256SUMS`. On the same tag the test product's wheel, npm tarball and CLI are built and kept as workflow
artifacts. They are workflow artifacts only and are never attached to a GitHub Release. Option (c) is rejected
because it contradicts "never released".

For a kit, "every artefact" means: the release's source archive and checksum file, plus the test product's wheel (abi3,
imported on Python 3.9 and 3.12), its npm tarball (`pnpm pack` of `packages/rigpack-js`, built with
`products/testkit/wasm`) and its CLI/MCP binary, all built from the tagged commit.

**Runners.** A tag builds on Linux only. Every PR already runs the unit tier on Ubuntu and Windows, so a tag adds no
platform coverage that is missing, and Linux costs 1x. A three-OS build (13x) is a later option the owner starts by a
manual run, not a per-tag cost. The npm tarball is built on a pinned Node 26 through `actions/setup-node`, because
`packages/rigpack-js` declares `engines` node `>=26.0.0`.

**npm: option (b).** rigpack publishes no npm package, and `packages/rigpack-js` stays `private: true`. This leaves
the R17 words "npm packages to GitHub Packages" to the products for now. Option (c) is rejected because it contradicts
"never released". Option (a) is the path a later ADR takes when a product needs a kit package.

**For S3 (the jayt switchover of the shells).** jayt consumes rigpack-js source at a signed rigpack tag (a git
dependency on the tag, or the tag's source archive), runs its build script with jayt's own wasm crate, and publishes
its own package to GitHub Packages with its own release tooling.

**Versioning and changelog.** One workspace version is kept in four files: `Cargo.toml` (workspace version),
`package.json` (root), `packages/rigpack-js/package.json` and `products/testkit/py/pyproject.toml`. The root
`pyproject.toml` is repository tooling, not a release artefact, and stays out. Tags have the form `vX.Y.Z` (semver).
`CHANGELOG.md` is written from Conventional Commits, one section per release. `spec_version` and the schema versions
are independent of the release version.

**Release tool.** A planned `tools/release.py`, modelled on jayt's, uses only the Python standard library and git:

- `bump X.Y.Z`: sets every version file and adds a CHANGELOG section from the Conventional Commits since the last
  tag. It commits nothing.
- `check <tag>`: every version file and the CHANGELOG agree with the tag.
- `notes <tag>`: prints the CHANGELOG section as release notes.
- `source-archive <tag>`: a deterministic source archive of the tagged tree.
- `checksums`: writes `SHA256SUMS` for the attached files.

jayt's `archive` (CLI archives) and `npm-retarget` commands are left out: no binary is attached and rigpack publishes
no npm package.

**Third-party notices.** No `THIRD-PARTY-NOTICES` file and no third_party tool for now, for two reasons: rigpack
attaches no binary, and the source archive holds no third-party code (nothing is vendored). The test product's
workflow artifacts are not released and need none. A product that ships binaries owns its notices. A later decision
to attach binaries brings the notices step back, with `deny.toml` as the licence source.

**Signatures and permissions.**

- Only the owner creates and signs tags.
- The workflow creates only a draft GitHub Release, after verifying that the tag exists. The owner publishes it by
  hand.
- The workflow's default permission is `contents: read`. Exactly one job, the release job, has `contents: write`.
- Zero jobs have `packages: write` under the chosen npm option. If a package is added later, it is a single job that
  runs only from a manual run with a `publish` input that defaults to off.
- No signing key or signing secret is in the workflow.
- Nothing goes to crates.io, PyPI or npmjs.

**Delivery, given the protected `.github/**`.**

1. A factory run builds `tools/release.py` and its tests, `docs/RELEASING.md` (the owner bumps, reviews, commits
   signed, tags signed and pushes; the workflow runs; the owner publishes the draft), `CHANGELOG.md`, and the workflow
   text as a tested file outside `.github`: `tools/release/release.yml`. A test checks that the workflow calls only
   existing `release.py` commands.
2. The same run extends `tools/check_action_pins.py` so that the staged workflow text is checked as well.
3. The coordinator copies the file into `.github/workflows/` in an interactive PR that the owner approves.

Rejected: the owner lifts the protection for one factory run, or the whole change is interactive. The first makes the
protection depend on a temporary exception that a run could keep; the second drops the tests and the review a factory
run gives the tool. Staging keeps the protection intact and the workflow tested.

**Actions.** `actions/checkout` and `astral-sh/setup-uv` are already in use. New: `actions/upload-artifact` and
`actions/setup-node` (required, for the pinned Node 26). The owner adds both to the allowlist, and each is pinned to a
full commit SHA. `actions/download-artifact` is not needed, because the release job builds the source archive itself.

**Dependencies of the chosen option.** The Python standard library only (no new package), git and the `gh` CLI that
GitHub runners provide, pnpm and cargo as already pinned in `tools/build_deps.json`, and the actions above. No new
Rust crate and no new npm package is added.

## Consequences

- Good: a tag proves that a product builds from it, at Linux cost only; the release stays a kit release; no secret,
  no registry and no binary to account for.
- Good: the test product stays unreleased.
- Bad: R17's "npm packages to GitHub Packages" is met by products, not by rigpack, until a later ADR.
- Bad: the workflow exists in two places (staged and in `.github/workflows/`) until the copy, and the owner has to
  keep them in step through the pin check.
- Follow-ups:
  - The owner adds `actions/upload-artifact` and `actions/setup-node` to the allowlist.
  - Extend `tools/check_action_pins.py` to the staged workflow text.
  - S3 confirms that pnpm can consume the package from a subdirectory at a tag. If it cannot, option (a) for npm is
    decided in a new ADR.
  - A three-OS build by manual run, if the owner wants it.
  - Build `tools/release.py`, its tests, `docs/RELEASING.md`, `CHANGELOG.md` and `tools/release/release.yml`.
