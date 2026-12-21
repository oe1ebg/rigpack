# Switchover

How jayt hands each layer over to rigpack (SPEC R18, [ADR 0004](adr/0004-seed-from-jayt-freeze-and-switchover.md),
[ADR 0010](adr/0010-seed-and-freeze-per-layer.md)). See the capability [`switchover`](../openspec/specs/switchover/spec.md) (R18) for the requirement.

The kit is seeded from jayt one layer at a time. A layer is frozen in jayt when the kit has been seeded with it.
Jayt keeps working on its own copy until the switchover, so a change to a frozen path must reach the kit, too.
The switchover itself is a separate step per layer, after the kit has proved it can replace jayt's copy.

## How jayt enforces the freeze

- Jayt has one list file, `tools/kit_frozen_paths.json`. It has one entry per layer, with the seed SHA,
  `frozen_since` and the paths. A layer is added when the kit seeds it and removed at its switchover.
- A jayt commit that touches a frozen path needs a `Kit-Port:` trailer. It has four forms:
  `rigpack@<sha>`, `rigpack#<pr>`, `pending` and `not-needed: <reason>`.
- Jayt's `tools/check_kit_port.py` enforces the trailer, both in jayt's commit-msg hook and in jayt's `tools/ci.sh`.
  It checks every non-merge commit since the merge base with `origin/main`. On a shallow clone it skips with a note,
  so GitHub CI skips it, while the hook and local runs enforce it.

### What rigpack does with each trailer value

| Trailer | rigpack action |
| --- | --- |
| `rigpack@<sha>` | Already ported. Nothing to do. |
| `rigpack#<pr>` | Already ported. Nothing to do. |
| `pending` | rigpack ports the change and records it in [SEED.md](SEED.md) (section "Drift since the seed"). |
| `not-needed: <reason>` | Nothing. |

## Codec layer

- **Seed:** jayt `645c729`.
- **frozen_since:** 2026-11-22 (jayt PR 91, jayt ADR 0019).
- **Switchover milestone:** S1.

### Frozen jayt paths

Each path links to the [SEED.md mapping](SEED.md#mapping), which gives the rigpack path and what changed.

- [`crates/jayt-core/src/error.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/spec.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/lib.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/detect.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/document.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/diff.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/yaml.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/dump.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/normalise.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/format/mod.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/format/walker.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/check/mod.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/check/view.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/check/mount.rs`](SEED.md#mapping)
- [`crates/jayt-core/src/check/testkit.rs`](SEED.md#mapping)
- [`spec/schema/common.schema.json`](SEED.md#mapping)
- [`spec/schema/fields.schema.json`](SEED.md#mapping)
- [`spec/schema/enums.schema.json`](SEED.md#mapping)
- [`spec/schema/undecoded.schema.json`](SEED.md#mapping)
- [`spec/schema/findings.schema.json`](SEED.md#mapping)
- [`spec/schema/check.schema.json`](SEED.md#mapping)
- [`spec/schema/normalisation.schema.json`](SEED.md#mapping)
- [`spec/schema/normalisation_case.schema.json`](SEED.md#mapping)
- [`spec/schema/version.schema.json`](SEED.md#mapping)
- [`spec/schema/radio.schema.json`](SEED.md#mapping)

### Seeded, not frozen

- `Cargo.toml`: jayt does not freeze its workspace manifest, because it lists jayt's own crates and dependencies, and the kit has its own manifest.

### Switch steps

1. Jayt's full conformance suite and jayt's `tools/ci.sh --integration` pass with the codec layer taken from rigpack.
2. The owner picks the time of the switchover (milestone S1) and gives the go in the jayt repository.
3. After the switch, the codec entry leaves jayt's `tools/kit_frozen_paths.json`.

Jayt's safety behaviour and gate tests must not change in a switchover (ADR 0004).

## Comms layer (K2)

Seeded in part 1 at jayt `ab883f2` (see [SEED.md](SEED.md#comms-layer-k2)). The five jayt paths that were seeded:

- `crates/jayt-core/src/protocol/frames.rs`
- `crates/jayt-core/src/protocol/mod.rs`
- `crates/jayt-core/src/protocol/session/mod.rs`
- `crates/jayt-core/src/protocol/session/io.rs`
- `crates/jayt-core/src/protocol/session/params.rs`

The driver paths of jayt-serial mapped in part 4 and ADR 0017 (the radio-neutral driver,
`crates/rigpack-io/src/driver`):

- `crates/jayt-serial/src/driver.rs`
- `crates/jayt-serial/src/backup.rs`
- `crates/jayt-serial/src/identity.rs`
- `crates/jayt-serial/src/plans.rs`
- `crates/jayt-serial/src/live.rs`

The six transport paths of jayt-serial:

- `crates/jayt-serial/src/transport.rs`
- `crates/jayt-serial/src/serial.rs`
- `crates/jayt-serial/src/fake.rs`
- `crates/jayt-serial/src/transcript.rs`
- `crates/jayt-serial/src/capture.rs`
- `crates/jayt-serial/src/hex.rs`

### Freeze list

Seed `ab883f2`, caught up to jayt `46dd161` on 2026-11-24 (no seeded path changed, see
[SEED.md](SEED.md#catch-up-and-freeze)). The 16 paths to freeze are the 5 protocol paths, the 6 transport paths and
the 5 driver paths listed above. `live.rs` joined the list with the live get and set through the driver (ADR 0017).
This change did not check whether jayt's `live.rs` changed after the catch-up commit.

The freeze is installed in jayt by a comms entry in jayt's `tools/kit_frozen_paths.json`, with the owner's go in jayt.
It is not installed yet. Until that entry exists, no `Kit-Port:` trailer is needed.

### Switch steps

1. Jayt's full conformance suite and jayt's `tools/ci.sh --integration` pass with the layer taken from rigpack.
2. The owner picks the time of the switchover (milestone S2) and gives the go in the jayt repository.
3. After the switch, the layer's entry leaves jayt's `tools/kit_frozen_paths.json`.

Jayt's safety behaviour and gate tests must not change in a switchover (ADR 0004).

## Shell layer (K3)

The layer was seeded from jayt at commit `a781aa1`, in all its parts (1 to 7), the radio layer of the JavaScript
package and the three UI steps of ADR 0030, not only part 1 (see [SEED.md](SEED.md#shell-layer-k3)).

The catch-up is recorded: no drift up to jayt `a781aa1` (see [SEED.md](SEED.md#catch-up-and-freeze-shell)). The freeze
waits only for the owner's go in jayt. It is installed by a shell entry in jayt's `tools/kit_frozen_paths.json`. That
entry is not installed yet. Until it exists, no `Kit-Port:` trailer is needed.

### Freeze list

Seed `a781aa1`, caught up to jayt `a781aa1` on 2026-11-27 (no seeded path changed). The 150 paths to freeze are the jayt
paths of every shell mapping row in [SEED.md](SEED.md#shell-layer-k3) that has a rigpack target, grouped by part below,
except the files listed under "Seeded, not frozen". Seed files that were left out, not seeded or planned are not frozen.

**Part 1, schemas and dictionary** (9)

- `spec/schema/binding_api.schema.json`
- `spec/dictionary/binding_api.json`
- `spec/schema/build_result.schema.json`
- `spec/schema/convert.schema.json`
- `spec/schema/diff.schema.json`
- `spec/schema/dump.schema.json`
- `spec/schema/info.schema.json`
- `spec/schema/machine_results.schema.json`
- `spec/schema/mcp_results.schema.json`

**Part 2, CLI file subcommands** (5)

- `crates/jayt-cli/Cargo.toml`
- `crates/jayt-cli/src/main.rs`
- `crates/jayt-cli/src/yaml_tests.rs`
- `crates/jayt-cli/tests/cli.rs`
- `crates/jayt-cli/tests/file_commands.rs`

**Part 3, CLI radio subcommands** (8)

- `crates/jayt-cli/src/radio_cmds.rs`
- `crates/jayt-cli/src/radio_cmds/write.rs`
- `crates/jayt-cli/src/progress.rs`
- `crates/jayt-cli/src/radio_tests.rs`
- `crates/jayt-cli/src/write_tests.rs`
- `crates/jayt-cli/tests/radio.rs`
- `crates/jayt-cli/tests/write.rs`
- `crates/jayt-cli/tests/no_test_hook.rs`

**Part 4, MCP server** (5)

- `crates/jayt-cli/src/mcp.rs`
- `crates/jayt-cli/src/mcp_write.rs`
- `crates/jayt-cli/src/mcp_tests.rs`
- `crates/jayt-cli/src/mcp_write_tests.rs`
- `crates/jayt-cli/tests/mcp.rs`

**Part 5, Python binding** (22)

- `crates/jayt-py/Cargo.toml`
- `crates/jayt-py/pyproject.toml`
- `crates/jayt-py/python/jayt/__init__.py`
- `crates/jayt-py/python/jayt/_jayt.pyi`
- `crates/jayt-py/python/jayt/errors.py`
- `crates/jayt-py/python/jayt/py.typed`
- `crates/jayt-py/src/api.rs`
- `crates/jayt-py/src/convert.rs`
- `crates/jayt-py/src/error.rs`
- `crates/jayt-py/src/lib.rs`
- `crates/jayt-py/tests/conftest.py`
- `crates/jayt-py/tests/contract.py`
- `crates/jayt-py/tests/support.py`
- `crates/jayt-py/tests/integration/conftest.py`
- `crates/jayt-py/tests/integration/corpus.py`
- `crates/jayt-py/tests/integration/test_conformance_check.py`
- `crates/jayt-py/tests/integration/test_conformance_files.py`
- `crates/jayt-py/tests/integration/test_conformance_protocol.py`
- `crates/jayt-py/tests/unit/test_contract.py`
- `crates/jayt-py/tests/unit/test_documents.py`
- `crates/jayt-py/tests/unit/test_files.py`
- `crates/jayt-py/tests/unit/test_package.py`

**Part 6a, WebAssembly binding and JavaScript file API** (26)

- `crates/jayt-wasm/Cargo.toml`
- `crates/jayt-wasm/src/lib.rs`
- `packages/jayt-js/package.json`
- `packages/jayt-js/README.md`
- `packages/jayt-js/eslint.config.js`
- `packages/jayt-js/tsconfig.json`
- `packages/jayt-js/tsconfig.build.json`
- `packages/jayt-js/vitest.config.ts`
- `packages/jayt-js/scripts/build-wasm.mjs`
- `packages/jayt-js/scripts/gen-types.mjs`
- `packages/jayt-js/scripts/contract-ts.mjs`
- `packages/jayt-js/scripts/types.config.json`
- `packages/jayt-js/src/api.ts`
- `packages/jayt-js/src/errors.ts`
- `packages/jayt-js/src/index.ts`
- `packages/jayt-js/src/types.ts`
- `packages/jayt-js/src/wasm.ts`
- `packages/jayt-js/tests/integration/files.test.ts`
- `packages/jayt-js/tests/integration/convert.test.ts`
- `packages/jayt-js/tests/support/conformance.ts`
- `packages/jayt-js/tests/support/contract.ts`
- `packages/jayt-js/tests/support/shared-files.ts`
- `packages/jayt-js/tests/unit/api.test.ts`
- `packages/jayt-js/tests/unit/contract.test.ts`
- `packages/jayt-js/tests/unit/errors.test.ts`
- `packages/jayt-js/tests/unit/wasmPackages.test.ts`

**Radio layer of the JavaScript package** (7)

- `packages/jayt-js/src/transport/node-serial.ts`
- `packages/jayt-js/src/transport/webserial.ts`
- `packages/jayt-js/tests/unit/node-serial.test.ts`
- `packages/jayt-js/tests/unit/webserial.test.ts`
- `packages/jayt-js/tests/support/fakes.ts`
- `packages/jayt-js/tests/integration/protocol.test.ts`
- `packages/jayt-js/tests/browser/protocol.test.ts`

**Edit API** (5)

- `crates/jayt-core/src/edit.rs`
- `crates/jayt-core/src/api/mod.rs`
- `crates/jayt-core/tests/edit_lists.rs`
- `crates/jayt-core/tests/delete_channels.rs`
- `crates/jayt-core/tests/settings_enum.rs`

**UI shell** (55)

- `packages/ui/README.md`
- `packages/ui/eslint.config.js`
- `packages/ui/package.json`
- `packages/ui/src/App.svelte`
- `packages/ui/src/app.css`
- `packages/ui/src/bytemap.ts`
- `packages/ui/src/channels.ts`
- `packages/ui/src/components/BytesView.svelte`
- `packages/ui/src/components/ChannelGrid.svelte`
- `packages/ui/src/components/DiffView.svelte`
- `packages/ui/src/components/ExportImport.svelte`
- `packages/ui/src/components/FileBar.svelte`
- `packages/ui/src/components/FindingsTable.svelte`
- `packages/ui/src/components/Overview.svelte`
- `packages/ui/src/components/RadioPanel.svelte`
- `packages/ui/src/components/SettingsForm.svelte`
- `packages/ui/src/diffView.ts`
- `packages/ui/src/doc.ts`
- `packages/ui/src/env.d.ts`
- `packages/ui/src/errors.ts`
- `packages/ui/src/fileNames.ts`
- `packages/ui/src/findings.ts`
- `packages/ui/src/format.ts`
- `packages/ui/src/index.ts`
- `packages/ui/src/logic.ts`
- `packages/ui/src/platform.ts`
- `packages/ui/src/radio.ts`
- `packages/ui/src/session.ts`
- `packages/ui/src/settingsForm.ts`
- `packages/ui/src/store.ts`
- `packages/ui/tests/integration/app.compare.component.test.ts`
- `packages/ui/tests/integration/app.files.component.test.ts`
- `packages/ui/tests/integration/app.radio.component.test.ts`
- `packages/ui/tests/integration/componentHarness.ts`
- `packages/ui/tests/integration/flow.test.ts`
- `packages/ui/tests/integration/radioread.test.ts`
- `packages/ui/tests/support/conformance.ts`
- `packages/ui/tests/support/samples.ts`
- `packages/ui/tests/unit/App.component.test.ts`
- `packages/ui/tests/unit/BytesView.component.test.ts`
- `packages/ui/tests/unit/ChannelGrid.component.test.ts`
- `packages/ui/tests/unit/DiffView.component.test.ts`
- `packages/ui/tests/unit/ExportImport.component.test.ts`
- `packages/ui/tests/unit/FileBar.component.test.ts`
- `packages/ui/tests/unit/FindingsTable.component.test.ts`
- `packages/ui/tests/unit/Overview.component.test.ts`
- `packages/ui/tests/unit/RadioPanel.component.test.ts`
- `packages/ui/tests/unit/SettingsForm.component.test.ts`
- `packages/ui/tests/unit/component-support.ts`
- `packages/ui/tests/unit/radio.test.ts`
- `packages/ui/tests/unit/radiostate.test.ts`
- `packages/ui/tests/unit/session.test.ts`
- `packages/ui/tests/unit/small.test.ts`
- `packages/ui/tsconfig.json`
- `packages/ui/vitest.config.ts`

**UI end-to-end test** (8)

- `packages/ui/playwright.config.ts`
- `packages/ui/tests/e2e/README.md`
- `packages/ui/tests/e2e/flow.spec.ts`
- `packages/ui/tests/e2e/start.spec.ts`
- `packages/ui/tests/e2e/support/fixtures.ts`
- `packages/ui/tests/e2e/support/flow.ts`
- `packages/ui/tests/e2e/support/page.ts`
- `packages/ui/tests/e2e/support/test.ts`

**Seeded, not frozen**

- jayt's `package.json` and `pnpm-workspace.yaml` (workspace root): jayt does not freeze them, because they list jayt's own packages and dependencies.
- jayt's release part (`tools/release.py`, `tools/tests/test_release.py`, `docs/RELEASING.md`, `.github/workflows/release.yml`): jayt does not freeze them, because they serve jayt's own releases.

### Switch steps

1. Jayt's full conformance suite and jayt's `tools/ci.sh --integration` pass with the layer taken from rigpack.
2. The owner picks the time of the switchover (milestone S3) and gives the go in the jayt repository.
3. After the switch, the layer's entry leaves jayt's `tools/kit_frozen_paths.json`.

Jayt's safety behaviour and gate tests must not change in a switchover (ADR 0004).
