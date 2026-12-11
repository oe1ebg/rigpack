# Releasing the kit

How a kit release is made (SPEC R17, [ADR 0029](adr/0029-releases.md)). The owner alone creates and signs tags. Nothing is
published to crates.io, PyPI or npmjs, and no secret or signing key is used by the workflow.

## What a release is

A release is a **draft GitHub Release** with notes from `CHANGELOG.md`, a deterministic source archive
(`rigpack-vX.Y.Z.tar.gz`) and `SHA256SUMS`. Products consume the kit as a pinned git tag or that archive.

On the same tag the workflow builds the test product once on Linux as proof that the tag builds every artefact: its
wheel (abi3, imported on Python 3.9 and 3.12), the npm tarball of `packages/rigpack-js` (`pnpm pack`, Node 26) and the
binary `rigpack-testkit`. They are **workflow artifacts only**, never attached to the release: the test product is never
released.

## Versions

One workspace version lives in four files: the workspace version of `Cargo.toml`, `package.json` (root),
`packages/rigpack-js/package.json` and `products/testkit/py/pyproject.toml`. The lock entries that follow it are the
workspace crates in `Cargo.lock` and `rigpack-testkit` in `products/testkit/py/uv.lock`. The root `pyproject.toml` and
`uv.lock` are repository tooling and stay out. `spec_version` and the schema versions are independent of the release
version. Tags have the form `vX.Y.Z`.

## The flow

1. `uv run tools/release.py bump X.Y.Z` (or `just release-bump X.Y.Z`; add `--dry-run` to see the CHANGELOG section
   first). It sets every version place and writes the section from the Conventional Commits since the last tag. It
   commits, tags and pushes nothing. A subject repeated across rounds or runs (a trailing `(round N)` is ignored) is
   listed once, with the short hash of the newest commit.
2. Review the diff and edit the CHANGELOG section if needed.
3. Run the full tier: `tools/ci.sh --integration --coverage`.
4. Commit `chore(release): vX.Y.Z`, signed.
5. Tag it signed: `git tag -s vX.Y.Z -m vX.Y.Z`, and push the commit and the tag.
6. The workflow runs: `release.py check` (every version and the CHANGELOG agree with the tag), the proof build, then the
   draft release (`gh release create --draft --verify-tag`) with the source archive and `SHA256SUMS`.
7. The owner checks the draft and publishes it by hand.

Undo: delete the draft release, then delete the tag locally (`git tag -d vX.Y.Z`) and on the remote
(`git push origin :refs/tags/vX.Y.Z`). Fix, bump again and re-tag.

`release.py` also offers `check vX.Y.Z`, `notes vX.Y.Z`, `source-archive vX.Y.Z --out DIR` and `checksums DIR`, which the
workflow calls.

## State of the workflow

- The workflow text is **staged** in `tools/release/release.yml` because `.github/**` is protected. It is tested
  (`tools/tests/test_release_workflow.py`) and its action pins are checked by `tools/check_action_pins.py`. Until the
  coordinator's interactive PR copies it into `.github/workflows/release.yml`, a pushed tag runs nothing.
- The owner adds `actions/upload-artifact` and `actions/setup-node` to the actions allowlist (`actions/checkout` and
  `astral-sh/setup-uv` are already in it). Every action is pinned to a full commit SHA.
- A three-OS proof build (Linux, Windows, macOS) is a later option the owner starts by a manual run. A tag builds on
  Linux only.
- No npm package, no third-party notices file and no registry upload exists. A product that ships binaries or packages
  owns its notices and its publishing.
