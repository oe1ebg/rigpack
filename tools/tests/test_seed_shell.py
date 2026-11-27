"""The shell-layer section of docs/SEED.md and docs/SWITCHOVER.md (R2, R3, R12, ADR 0010)."""
import os
import pathlib
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from test_switchover_paths import DOCS, TICKS, section  # noqa: E402

ROOT = DOCS.parent
JAYT = [
    'spec/dictionary/binding_api.json',
    'spec/schema/binding_api.schema.json',
    'spec/schema/build_result.schema.json',
    'spec/schema/convert.schema.json',
    'spec/schema/diff.schema.json',
    'spec/schema/dump.schema.json',
    'spec/schema/info.schema.json',
    'spec/schema/machine_results.schema.json',
    'spec/schema/mcp_results.schema.json',
]


JAYT_CLI = [
    'crates/jayt-cli/Cargo.toml',
    'crates/jayt-cli/src/main.rs',
    'crates/jayt-cli/src/yaml_tests.rs',
    'crates/jayt-cli/tests/cli.rs',
    'crates/jayt-cli/tests/file_commands.rs',
]


JAYT_RADIO = [
    'crates/jayt-cli/src/progress.rs',
    'crates/jayt-cli/src/radio_cmds.rs',
    'crates/jayt-cli/src/radio_cmds/write.rs',
    'crates/jayt-cli/src/radio_tests.rs',
    'crates/jayt-cli/src/write_tests.rs',
    'crates/jayt-cli/tests/no_test_hook.rs',
    'crates/jayt-cli/tests/radio.rs',
    'crates/jayt-cli/tests/write.rs',
]


JAYT_MCP = [
    'crates/jayt-cli/src/mcp.rs',
    'crates/jayt-cli/src/mcp_write.rs',
    'crates/jayt-cli/src/mcp_tests.rs',
    'crates/jayt-cli/src/mcp_write_tests.rs',
    'crates/jayt-cli/tests/mcp.rs',
]


JAYT_RELEASE = [
    'tools/release.py',
    'tools/tests/test_release.py',
    'docs/RELEASING.md',
    '.github/workflows/release.yml',
]


JAYT_PY = [
    'crates/jayt-py/Cargo.toml',
    'crates/jayt-py/pyproject.toml',
    'crates/jayt-py/README.md',
    'crates/jayt-py/python/jayt/__init__.py',
    'crates/jayt-py/python/jayt/_jayt.pyi',
    'crates/jayt-py/python/jayt/errors.py',
    'crates/jayt-py/python/jayt/serial.py',
    'crates/jayt-py/python/jayt/py.typed',
    'crates/jayt-py/src/api.rs',
    'crates/jayt-py/src/convert.rs',
    'crates/jayt-py/src/error.rs',
    'crates/jayt-py/src/lib.rs',
    'crates/jayt-py/src/machines.rs',
    'crates/jayt-py/tests/conftest.py',
    'crates/jayt-py/tests/contract.py',
    'crates/jayt-py/tests/support.py',
    'crates/jayt-py/tests/integration/conftest.py',
    'crates/jayt-py/tests/integration/corpus.py',
    'crates/jayt-py/tests/integration/test_conformance_check.py',
    'crates/jayt-py/tests/integration/test_conformance_files.py',
    'crates/jayt-py/tests/integration/test_conformance_protocol.py',
    'crates/jayt-py/tests/integration/test_sdist_standalone.py',
    'crates/jayt-py/tests/integration/test_settings_enum.py',
    'crates/jayt-py/tests/unit/test_contract.py',
    'crates/jayt-py/tests/unit/test_documents.py',
    'crates/jayt-py/tests/unit/test_files.py',
    'crates/jayt-py/tests/unit/test_machines.py',
    'crates/jayt-py/tests/unit/test_package.py',
    'crates/jayt-py/tests/unit/test_serial.py',
]


JAYT_WASM = [
    'crates/jayt-wasm/Cargo.toml',
    'crates/jayt-wasm/src/lib.rs',
    'package.json',
    'pnpm-workspace.yaml',
    'packages/jayt-js/package.json',
    'packages/jayt-js/README.md',
    'packages/jayt-js/eslint.config.js',
    'packages/jayt-js/tsconfig.json',
    'packages/jayt-js/tsconfig.build.json',
    'packages/jayt-js/vitest.config.ts',
    'packages/jayt-js/scripts/build-wasm.mjs',
    'packages/jayt-js/scripts/gen-types.mjs',
    'packages/jayt-js/scripts/contract-ts.mjs',
    'packages/jayt-js/scripts/types.config.json',
    'packages/jayt-js/src/api.ts',
    'packages/jayt-js/src/errors.ts',
    'packages/jayt-js/src/index.ts',
    'packages/jayt-js/src/types.ts',
    'packages/jayt-js/src/wasm.ts',
    'packages/jayt-js/tests/integration/files.test.ts',
    'packages/jayt-js/tests/integration/convert.test.ts',
    'packages/jayt-js/tests/support/conformance.ts',
    'packages/jayt-js/tests/support/contract.ts',
    'packages/jayt-js/tests/support/shared-files.ts',
    'packages/jayt-js/tests/support/names.ts',
    'packages/jayt-js/tests/unit/api.test.ts',
    'packages/jayt-js/tests/unit/contract.test.ts',
    'packages/jayt-js/tests/unit/errors.test.ts',
    'packages/jayt-js/tests/unit/wasmPackages.test.ts',
]


def seed_text():
    return (DOCS / 'SEED.md').read_text(encoding='utf-8')


def shell_section():
    return section(seed_text(), 'Shell layer', 2)


def switchover_section():
    return section((DOCS / 'SWITCHOVER.md').read_text(encoding='utf-8'), 'Shell layer', 2)


def shell_rows():
    rows = []
    for line in section(shell_section_with_subsections(), 'Mapping (shell)', 3).splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def shell_section_with_subsections():
    """The shell section with its level-3 parts (`section` stops at the next heading of the same level)."""
    text = seed_text()
    start = text.index('## Shell layer (K3)')
    return text[start:]


def test_the_shell_section_names_the_seed_commit_and_the_method():
    body = ' '.join(shell_section().split())
    assert '`a781aa1`' in body
    assert 'seed-source input' in body and 'read-only' in body and 'No history was copied' in body


def test_the_mapping_lists_exactly_the_schema_paths_and_the_cli_python_and_wasm_paths_of_parts_2_to_6a():
    jayt = [p for row in shell_rows() for p in row[0]]
    assert sorted(jayt) == sorted(JAYT + JAYT_CLI + JAYT_RADIO + JAYT_MCP + JAYT_PY + JAYT_WASM + JAYT_RELEASE)
    assert len(JAYT_RADIO) == 8
    assert len(JAYT_MCP) == 5
    assert len(JAYT_PY) == 29
    assert len(JAYT_WASM) == 29


def test_every_rigpack_path_in_the_mapping_exists():
    paths = [p for row in shell_rows() for p in row[1]]
    for p in JAYT:
        assert p in paths, p
    for p in paths:
        assert (ROOT / p).is_file(), p


def test_the_cli_rows_map_to_the_rigpack_cli_crate():
    for jayt, rigpack in shell_rows():
        if jayt[0] in JAYT_CLI + JAYT_RADIO + JAYT_MCP:
            assert rigpack and all(p.startswith('crates/rigpack-cli/') for p in rigpack), jayt


def test_every_python_seed_path_has_exactly_one_row_and_the_rows_point_at_the_python_crates():
    rows = [row for row in shell_rows() if row[0] and row[0][0] in JAYT_PY]
    assert sorted(r[0][0] for r in rows) == sorted(JAYT_PY)
    for jayt, rigpack in rows:
        assert all(p.startswith(('crates/rigpack-py/', 'products/testkit/py/')) for p in rigpack), jayt
    # the seed files that are left out have no rigpack path
    left = [r[0][0] for r in rows if not r[1]]
    assert sorted(left) == sorted([
        'crates/jayt-py/README.md',
        'crates/jayt-py/python/jayt/serial.py',
        'crates/jayt-py/src/machines.rs',
        'crates/jayt-py/tests/integration/test_sdist_standalone.py',
        'crates/jayt-py/tests/integration/test_settings_enum.py',
        'crates/jayt-py/tests/unit/test_machines.py',
        'crates/jayt-py/tests/unit/test_serial.py',
    ])


def test_every_wasm_seed_path_has_exactly_one_row_and_the_rows_point_at_the_wasm_packages():
    rows = [row for row in shell_rows() if row[0] and row[0][0] in JAYT_WASM]
    assert sorted(r[0][0] for r in rows) == sorted(JAYT_WASM)
    for jayt, rigpack in rows:
        assert all(p.startswith(('crates/rigpack-wasm/', 'products/testkit/wasm/', 'packages/rigpack-js/')) or p in (
            'package.json', 'pnpm-workspace.yaml') for p in rigpack), jayt
    # the one seed file that is left out has no rigpack path
    assert [r[0][0] for r in rows if not r[1]] == ['packages/jayt-js/tests/support/names.ts']
    by = {r[0][0]: r[1] for r in rows}
    assert by['package.json'] == ['package.json']
    assert by['pnpm-workspace.yaml'] == ['pnpm-workspace.yaml']
    assert by['packages/jayt-js/tests/unit/wasmPackages.test.ts'] == ['packages/rigpack-js/tests/unit/wasmPackage.test.ts']
    assert 'crates/rigpack-wasm/src/api.rs' in by['crates/jayt-wasm/src/lib.rs']
    assert 'products/testkit/wasm/Cargo.toml' in by['crates/jayt-wasm/Cargo.toml']


def test_the_left_out_list_names_the_wasm_parts():
    body = ' '.join(section(shell_section_with_subsections(), 'Left out', 3).split())
    for word in ('webserial', 'node-serial', '`serialport` peer', 'playwright', 'browser test tier', '5e2', 'machines',
                 'action records', 'no-write web build', 'wasm-opt', 'binaryen', 'country helpers', 'planned',
                 'THIRD-PARTY-NOTICES', '`apps/*`', 'model names', 'descriptions', 'keywords'):
        assert word in body, word


def test_the_shell_section_names_part_6a():
    body = ' '.join(shell_section().split())
    assert 'part 6a' in body and '29 files of `jayt-wasm`, `jayt-js` and the workspace root' in body
    assert '29 files of `crates/jayt-wasm`, `packages/jayt-js` and the workspace root in part 6a' in body


def test_the_left_out_list_names_the_python_parts():
    body = section(shell_section_with_subsections(), 'Left out', 3)
    for word in ('machines', 'serial loop', 'pyserial', 'radio-specific functions', 'sdist standalone', 'planned'):
        assert word in body, word


def test_the_left_out_list_names_the_deferred_cli_parts():
    body = section(shell_section_with_subsections(), 'Left out', 3)
    for word in (
        'rt_notes_surfaces.rs', '--allow-operate',
        'radio_set_setting', 'live-write radio', 'channels_get', 'settings_set', '--baud', '--plan', '--ex', '--cat',
        '--opt-in', '--confirm', 'port classes', 'operator hints', 'container words',
        'live-write radio allowlist', 'script backends',
    ):
        assert word in body or word.capitalize() in body, word
    # the lines of the radio stubs and the missing test hook are gone
    assert 'no test hook exists' not in body
    assert 'bodies of the radio subcommands' not in body


def test_the_release_rows_map_to_the_staged_files_and_the_left_out_list_names_the_rest():
    rows = {r[0][0]: r[1] for r in shell_rows() if r[0] and r[0][0] in JAYT_RELEASE}
    assert sorted(rows) == sorted(JAYT_RELEASE)
    assert rows['tools/release.py'] == ['tools/release.py']
    assert rows['tools/tests/test_release.py'] == ['tools/tests/test_release.py', 'tools/tests/test_release_workflow.py']
    assert rows['docs/RELEASING.md'] == ['docs/RELEASING.md']
    assert rows['.github/workflows/release.yml'] == ['tools/release/release.yml']
    body = ' '.join(section(shell_section_with_subsections(), 'Left out', 3).split())
    for word in ('`archive`', '`desktop-assets`', '`npm-retarget`', 'notices job', '`THIRD-PARTY-NOTICES`', 'desktop bundles',
                 'web viewer', 'three-OS build matrix', 'manual npm publish job', '`workflow_dispatch`', '`download-artifact`',
                 'sdist note', '`jayt-py` version paths'):
        assert word in body, word


def test_the_shell_section_lists_what_was_left_out():
    body = section(shell_section_with_subsections(), 'Left out', 3)
    assert body.count('\n- ') >= 3


def test_the_codec_mapping_and_the_drift_row_are_updated_only_where_needed():
    text = seed_text()
    assert 'Planned: `binding_api`' not in text
    assert 'ported in the shell-layer seed' in text
    codec = section(text, 'Mapping', 2)
    assert 'binding_api' not in codec


CATCH_UP_HEADING = '### Catch-up and freeze (shell)'
FREEZE_TOTAL = 150
NOT_FROZEN = [
    'package.json',
    'pnpm-workspace.yaml',
    'tools/release.py',
    'tools/tests/test_release.py',
    'docs/RELEASING.md',
    '.github/workflows/release.yml',
]


def catch_up_section():
    """The shell catch-up section, selected by its full heading (the comms section shares its prefix)."""
    text = seed_text()
    start = text.index(CATCH_UP_HEADING)
    end = text.find('\n### ', start + 1)
    return text[start:end]


def expected_frozen():
    """Jayt paths of the shell mapping rows with a rigpack target, minus the owner's not-frozen list."""
    rows = list(shell_rows()) + list(radio_layer_rows()) + list(edit_api_rows()) + list(ui_rows()) + list(ui_e2e_rows())
    out = []
    for jayt, rigpack in rows:
        if rigpack and jayt and jayt[0] not in NOT_FROZEN and jayt[0] not in out:
            out.append(jayt[0])
    return out


def radio_layer_rows():
    rows = []
    for line in radio_layer_section().splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def frozen_list():
    return [line[3:].split('`')[0] for line in switchover_section().splitlines() if line.startswith('- `')]


def test_switchover_names_the_sha_and_records_the_catch_up():
    body = ' '.join(switchover_section().split())
    assert '`a781aa1`' in body
    assert 'The catch-up is recorded' in body and "owner's go" in body and 'jayt' in body
    assert 'not installed' in body and '`Kit-Port:`' in body and '`tools/kit_frozen_paths.json`' in body
    assert 'No path is listed as frozen yet' not in body
    assert 'Frozen jayt paths' not in body
    assert '### Switch steps' in switchover_section() and 'S3' in body


def test_the_shell_catch_up_section_records_no_drift():
    body = ' '.join(catch_up_section().split())
    assert '`a781aa1`' in body and '2026-11-27' in body
    assert 'lists 0 commits' in body
    assert 'no change to port, plan or mark not radio-neutral' in body
    assert "owner's go in jayt" in body


def test_no_shell_text_says_the_freeze_waits_for_the_catch_up():
    for text in (seed_text(), switchover_section(), shell_section_with_subsections()):
        assert 'waits for the catch-up' not in ' '.join(text.split())
        assert 'waits for\ncatch-up' not in text


def test_the_freeze_list_is_the_set_of_shell_rows_with_a_rigpack_target():
    listed = frozen_list()
    assert len(listed) == len(set(listed)) == FREEZE_TOTAL
    assert set(listed) == set(expected_frozen())
    sources = {p for rows in (shell_rows(), radio_layer_rows(), edit_api_rows(), ui_rows(), ui_e2e_rows())
               for jayt, rigpack in rows if rigpack for p in jayt}
    assert set(listed) <= sources
    assert str(FREEZE_TOTAL) in switchover_section()


def test_left_out_rows_and_the_not_frozen_files_are_not_in_the_freeze_list():
    listed = set(frozen_list())
    for p in NOT_SEEDED + PLANNED + NOT_FROZEN + UI_E2E_NONE:
        assert p not in listed, p
    for jayt, rigpack in shell_rows() + ui_rows():
        if not rigpack:
            assert jayt[0] not in listed, jayt
    body = switchover_section()
    for p in NOT_FROZEN:
        assert '`%s`' % p in body, p


@pytest.mark.skipif(not os.environ.get('RIGPACK_DENY_LIST'), reason='RIGPACK_DENY_LIST is not set')
def radio_layer_section():
    text = seed_text()
    start = text.index('### Radio layer of the JavaScript package')
    return text[start:text.index('### Edit API (ADR 0030')]


RADIO_LAYER_ROWS = {
    'packages/jayt-js/src/transport/node-serial.ts': ['packages/rigpack-js/src/radio/node-serial.ts'],
    'packages/jayt-js/src/transport/webserial.ts': ['packages/rigpack-js/src/radio/webserial.ts'],
    'packages/jayt-js/tests/unit/node-serial.test.ts': ['packages/rigpack-js/tests/unit/node-serial.test.ts'],
    'packages/jayt-js/tests/unit/webserial.test.ts': ['packages/rigpack-js/tests/unit/webserial.test.ts'],
    'packages/jayt-js/tests/support/fakes.ts': ['packages/rigpack-js/tests/support/ports.ts',
                                                 'packages/rigpack-js/tests/support/radio.ts'],
    'packages/jayt-js/tests/integration/protocol.test.ts': ['packages/rigpack-js/tests/integration/radio.test.ts'],
    'packages/jayt-js/tests/browser/protocol.test.ts': ['packages/rigpack-js/tests/browser/radio.test.ts'],
}
NOT_SEEDED = ['packages/jayt-js/src/driver.ts', 'packages/jayt-js/tests/unit/driver.test.ts']
PLANNED = ['packages/jayt-js/src/capture.ts', 'packages/jayt-js/tests/unit/capture.test.ts']


def test_the_radio_layer_maps_the_seeded_transports_and_their_tests_to_existing_files():
    rows = {}
    for line in radio_layer_section().splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows[TICKS.findall(cells[0])[0]] = (TICKS.findall(cells[1]), cells[1])
    for jayt, rigpack in RADIO_LAYER_ROWS.items():
        assert rows[jayt][0] == rigpack, jayt
        for p in rigpack:
            assert (ROOT / p).is_file(), p
    for jayt in NOT_SEEDED:
        assert 'not seeded' in rows[jayt][1], jayt
    for jayt in PLANNED:
        assert 'planned' in rows[jayt][1], jayt
    assert set(rows) == set(RADIO_LAYER_ROWS) | set(NOT_SEEDED) | set(PLANNED)


def test_the_radio_layer_names_the_commit_and_why_the_driver_loop_is_not_seeded():
    body = ' '.join(radio_layer_section().split())
    assert '`a781aa1`' in body
    assert 'ADR 0028 rejects a second session loop in JavaScript' in body
    assert 'planned for a later order' in body


def test_every_seeded_path_of_the_run_is_in_the_seed_record():
    import json
    record = pathlib.Path(os.environ.get('RIGPACK_SEED_RECORD', ''))
    if not record.is_file():
        pytest.skip('no seed record in this checkout')
    listed = {f['path'] for f in json.loads(record.read_text(encoding='utf-8'))['files']}
    for jayt in list(RADIO_LAYER_ROWS) + NOT_SEEDED + PLANNED:
        assert jayt in listed, jayt


@pytest.mark.skipif(not os.environ.get('RIGPACK_DENY_LIST'), reason='RIGPACK_DENY_LIST is not set')
def test_the_shell_section_and_this_test_hold_no_deny_listed_word():
    sys.path.insert(0, str(ROOT / 'tools'))
    from check_deny_list import patterns, scan
    sources = [
        ('docs/SEED.md (shell)', shell_section_with_subsections()),
        ('docs/SWITCHOVER.md (shell)', switchover_section()),
        ('test_seed_shell.py', pathlib.Path(__file__).read_text(encoding='utf-8')),
    ]
    assert scan(sources, patterns()) == []


EDIT_API_JAYT = [
    'crates/jayt-core/src/edit.rs',
    'crates/jayt-core/src/api/mod.rs',
    'crates/jayt-core/tests/edit_lists.rs',
    'crates/jayt-core/tests/delete_channels.rs',
    'crates/jayt-core/tests/settings_enum.rs',
]


UI_HEADING = '### UI shell (ADR 0030, delivery step 2)'


def edit_api_section():
    """The edit API section: from its heading to the heading of the UI shell section that follows it."""
    text = seed_text()
    start = text.index('### Edit API (ADR 0030, delivery step 1)')
    return text[start:].split(UI_HEADING)[0]


def edit_api_rows():
    rows = []
    for line in edit_api_section().split('#### Left out of the edit API')[0].splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def test_the_edit_api_section_maps_the_five_seed_files_at_the_seed_commit():
    body = ' '.join(edit_api_section().split())
    assert '`a781aa1`' in body and 'read-only' in body
    assert sorted(p for jayt, _ in edit_api_rows() for p in jayt) == sorted(EDIT_API_JAYT)
    assert len(edit_api_rows()) == 5


def test_the_edit_api_rows_point_at_the_codec_module_the_wasm_glue_and_the_conformance_cases():
    rows = dict((jayt[0], rigpack) for jayt, rigpack in edit_api_rows())
    assert rows['crates/jayt-core/src/edit.rs'] == [
        'crates/rigpack-codec/src/edit_api.rs',
        'crates/rigpack-codec/src/edit_api_tests.rs',
    ]
    assert rows['crates/jayt-core/src/api/mod.rs'] == [
        'crates/rigpack-wasm/src/api.rs',
        'crates/rigpack-wasm/src/lib.rs',
    ]
    for key in EDIT_API_JAYT[2:]:
        assert 'crates/rigpack-codec/src/edit_api_tests.rs' in rows[key], key
        assert 'conformance/toyclone/api_edits/' in rows[key], key
        assert 'conformance/toypacket/api_edits/' in rows[key], key
    for rigpack in rows.values():
        for p in rigpack:
            assert (ROOT / p).exists(), p


def test_the_edit_api_left_out_list_names_what_did_not_come_over():
    left = ' '.join(edit_api_section().split('#### Left out of the edit API')[1].split())
    for words in (
        'schema-annotation-based list discovery',
        'per-radio document schema lookup',
        'conversion-rule entry defaults',
        'Every radio list, setting, enum, layout and model name',
        'Python, CLI and MCP functions',
    ):
        assert words in left, words


UI_JAYT = [
    'packages/ui/README.md',
    'packages/ui/eslint.config.js',
    'packages/ui/package.json',
    'packages/ui/src/App.svelte',
    'packages/ui/src/app.css',
    'packages/ui/src/browserPlatform.ts',
    'packages/ui/src/bytemap.ts',
    'packages/ui/src/channels.ts',
    'packages/ui/src/components/BytesView.svelte',
    'packages/ui/src/components/ChannelGrid.svelte',
    'packages/ui/src/components/ConvertPanel.svelte',
    'packages/ui/src/components/DiffView.svelte',
    'packages/ui/src/components/ExportImport.svelte',
    'packages/ui/src/components/FileBar.svelte',
    'packages/ui/src/components/FindingsTable.svelte',
    'packages/ui/src/components/Overview.svelte',
    'packages/ui/src/components/RadioPanel.svelte',
    'packages/ui/src/components/SettingsForm.svelte',
    'packages/ui/src/diffView.ts',
    'packages/ui/src/doc.ts',
    'packages/ui/src/env.d.ts',
    'packages/ui/src/errors.ts',
    'packages/ui/src/fileNames.ts',
    'packages/ui/src/findings.ts',
    'packages/ui/src/format.ts',
    'packages/ui/src/index.ts',
    'packages/ui/src/logic.ts',
    'packages/ui/src/platform.ts',
    'packages/ui/src/radio.ts',
    'packages/ui/src/session.ts',
    'packages/ui/src/settingsForm.ts',
    'packages/ui/src/store.ts',
    'packages/ui/tests/integration/app.compare.component.test.ts',
    'packages/ui/tests/integration/app.files.component.test.ts',
    'packages/ui/tests/integration/app.radio.component.test.ts',
    'packages/ui/tests/integration/componentHarness.ts',
    'packages/ui/tests/integration/flow.test.ts',
    'packages/ui/tests/integration/radioplan.test.ts',
    'packages/ui/tests/integration/radioread.test.ts',
    'packages/ui/tests/integration/writeflow.test.ts',
    'packages/ui/tests/support/conformance.ts',
    'packages/ui/tests/support/samples.ts',
    'packages/ui/tests/support/writeHost.ts',
    'packages/ui/tests/unit/App.component.test.ts',
    'packages/ui/tests/unit/BytesView.component.test.ts',
    'packages/ui/tests/unit/ChannelGrid.component.test.ts',
    'packages/ui/tests/unit/ConvertPanel.component.test.ts',
    'packages/ui/tests/unit/DiffView.component.test.ts',
    'packages/ui/tests/unit/ExportImport.component.test.ts',
    'packages/ui/tests/unit/FileBar.component.test.ts',
    'packages/ui/tests/unit/FindingsTable.component.test.ts',
    'packages/ui/tests/unit/Overview.component.test.ts',
    'packages/ui/tests/unit/RadioPanel.component.test.ts',
    'packages/ui/tests/unit/SettingsForm.component.test.ts',
    'packages/ui/tests/unit/component-support.ts',
    'packages/ui/tests/unit/genMenu.test.ts',
    'packages/ui/tests/unit/models.test.ts',
    'packages/ui/tests/unit/radio.test.ts',
    'packages/ui/tests/unit/radiostate.test.ts',
    'packages/ui/tests/unit/session.test.ts',
    'packages/ui/tests/unit/small.test.ts',
    'packages/ui/tests/unit/writeflow.test.ts',
    'packages/ui/tsconfig.json',
    'packages/ui/vitest.config.ts',
]


def ui_section():
    text = seed_text()
    start = text.index(UI_HEADING)
    end = text.find('\n### ', start + 1)
    return text[start:] if end < 0 else text[start:end]


def ui_rows():
    rows = []
    for line in ui_section().split('#### Left out of the UI shell')[0].splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def test_the_ui_section_names_the_seed_commit_and_the_read_only_input():
    body = ' '.join(ui_section().split())
    assert '`a781aa1`' in body and 'read-only' in body and 'No history was copied' in body
    text = seed_text()
    assert text.index(UI_HEADING) > text.index('#### Left out of the edit API')
    assert UI_HEADING not in edit_api_section()


def test_the_ui_rows_are_exactly_the_seed_files_of_the_ui_package():
    assert sorted(p for jayt, _ in ui_rows() for p in jayt) == sorted(UI_JAYT)
    assert len(ui_rows()) == len(UI_JAYT) == 64
    assert all(len(jayt) == 1 for jayt, _ in ui_rows())


def test_every_rigpack_path_of_the_ui_rows_exists_and_a_left_out_row_has_none():
    left_out = [jayt[0] for jayt, rigpack in ui_rows() if not rigpack]
    assert left_out
    for jayt, rigpack in ui_rows():
        for p in rigpack:
            assert p.startswith('packages/rigpack-ui/'), p
            assert (ROOT / p).exists(), p
    for name in ('ConvertPanel', 'genMenu', 'writeflow', 'radioplan', 'writeHost', 'browserPlatform'):
        assert any(name in path for path in left_out), name


def test_the_ui_left_out_list_names_what_did_not_come_over():
    left = ' '.join(ui_section().split('#### Left out of the UI shell')[1].split())
    for words in (
        'ConvertPanel',
        'menu generator',
        'writeflow, radioplan and the write test host',
        'browser Platform',
        'e2e folder',
        'web app',
        'model names, read plans, extra keys, command-set options and baud rates',
    ):
        assert words in left, words


def test_every_ui_row_of_the_run_is_in_the_seed_record():
    import json
    record = pathlib.Path(os.environ.get('RIGPACK_SEED_RECORD', ''))
    if not record.is_file():
        pytest.skip('no seed record in this checkout')
    listed = {f['path'] for f in json.loads(record.read_text(encoding='utf-8'))['files']}
    assert set(UI_JAYT) <= listed


@pytest.mark.skipif(not os.environ.get('RIGPACK_DENY_LIST'), reason='RIGPACK_DENY_LIST is not set')
def test_the_ui_section_holds_no_deny_listed_word():
    sys.path.insert(0, str(ROOT / 'tools'))
    from check_deny_list import patterns, scan
    assert scan([('docs/SEED.md (ui shell)', ui_section())], patterns()) == []


UI_E2E_HEADING = '### UI end-to-end test (ADR 0030, delivery step 3)'
UI_E2E_JAYT = [
    'packages/ui/playwright.config.ts',
    'packages/ui/tests/e2e/README.md',
    'packages/ui/tests/e2e/flow.spec.ts',
    'packages/ui/tests/e2e/global-setup.ts',
    'packages/ui/tests/e2e/radio.spec.ts',
    'packages/ui/tests/e2e/radioplan.spec.ts',
    'packages/ui/tests/e2e/refused.spec.ts',
    'packages/ui/tests/e2e/start.spec.ts',
    'packages/ui/tests/e2e/support/fixtures.ts',
    'packages/ui/tests/e2e/support/flow.ts',
    'packages/ui/tests/e2e/support/page.ts',
    'packages/ui/tests/e2e/support/serialMock.ts',
    'packages/ui/tests/e2e/support/test.ts',
]
UI_E2E_NONE = [
    'packages/ui/tests/e2e/global-setup.ts',
    'packages/ui/tests/e2e/radio.spec.ts',
    'packages/ui/tests/e2e/radioplan.spec.ts',
    'packages/ui/tests/e2e/refused.spec.ts',
    'packages/ui/tests/e2e/support/serialMock.ts',
]
LEFT_OUT_E2E = '#### Left out of the UI end-to-end test'


def ui_e2e_section():
    text = seed_text()
    start = text.index(UI_E2E_HEADING)
    end = text.find('\n### ', start + 1)
    return text[start:] if end < 0 else text[start:end]


def ui_e2e_rows():
    rows = []
    for line in ui_e2e_section().split(LEFT_OUT_E2E)[0].splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def test_the_ui_section_stops_at_the_next_heading():
    assert UI_E2E_HEADING not in ui_section()
    assert UI_E2E_HEADING in seed_text()
    assert seed_text().index(UI_E2E_HEADING) > seed_text().index(UI_HEADING)


def test_the_ui_e2e_section_names_the_seed_commit_and_the_read_only_input():
    body = ' '.join(ui_e2e_section().split())
    assert '`a781aa1`' in body and 'read-only' in body and 'No history was copied' in body


def test_the_ui_e2e_rows_are_exactly_the_thirteen_seed_files():
    assert sorted(p for jayt, _ in ui_e2e_rows() for p in jayt) == sorted(UI_E2E_JAYT)
    assert len(ui_e2e_rows()) == len(UI_E2E_JAYT) == 13
    assert all(len(jayt) == 1 for jayt, _ in ui_e2e_rows())


def test_every_rigpack_path_of_the_ui_e2e_rows_exists_and_only_the_left_out_rows_have_none():
    none = [jayt[0] for jayt, rigpack in ui_e2e_rows() if not rigpack]
    assert sorted(none) == sorted(UI_E2E_NONE)
    for _jayt, rigpack in ui_e2e_rows():
        for p in rigpack:
            assert p.startswith('packages/rigpack-ui/'), p
            assert (ROOT / p).exists(), p


def test_the_ui_e2e_left_out_list_names_what_did_not_come_over():
    left = ' '.join(ui_e2e_section().split(LEFT_OUT_E2E)[1].split())
    for words in ('serial mock', 'radio plan', 'refused write and every write', 'product web app and its build',
                  'Firefox project', 'Every radio name and every radio fact'):
        assert words in left, words


def test_every_ui_e2e_row_of_the_run_is_in_the_seed_record():
    import json
    record = pathlib.Path(os.environ.get('RIGPACK_SEED_RECORD', ''))
    if not record.is_file():
        pytest.skip('no seed record in this checkout')
    listed = {f['path'] for f in json.loads(record.read_text(encoding='utf-8'))['files']}
    assert set(UI_E2E_JAYT) <= listed


@pytest.mark.skipif(not os.environ.get('RIGPACK_DENY_LIST'), reason='RIGPACK_DENY_LIST is not set')
def test_the_ui_e2e_section_holds_no_deny_listed_word():
    sys.path.insert(0, str(ROOT / 'tools'))
    from check_deny_list import patterns, scan
    assert scan([('docs/SEED.md (ui end-to-end)', ui_e2e_section())], patterns()) == []


BINDING_HEADING = '### Binding API completion (ADR 0031, delivery step 1)'
LEFT_OUT_BINDING = '#### Left out of the binding API completion'
BINDING_JAYT = [
    'crates/jayt-core/src/api/mod.rs',
    'crates/jayt-core/src/api/tests.rs',
    'crates/jayt-core/src/lookup.rs',
    'crates/jayt-core/src/spec.rs',
    'crates/jayt-py/python/jayt/__init__.py',
    'crates/jayt-py/python/jayt/_jayt.pyi',
    'crates/jayt-py/src/api.rs',
    'crates/jayt-py/src/lib.rs',
]


def binding_section():
    text = seed_text()
    start = text.index(BINDING_HEADING)
    end = text.find('\n### ', start + 1)
    return text[start:] if end < 0 else text[start:end]


def binding_rows():
    rows = []
    for line in binding_section().split(LEFT_OUT_BINDING)[0].splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def test_the_binding_section_follows_the_ui_e2e_section_and_names_the_seed_commit():
    assert seed_text().index(BINDING_HEADING) > seed_text().index(UI_E2E_HEADING)
    assert BINDING_HEADING not in ui_e2e_section()
    body = ' '.join(binding_section().split())
    assert '`a781aa1`' in body and 'read-only' in body and 'No history was copied' in body


def test_the_binding_rows_are_exactly_the_eight_seed_files():
    assert sorted(p for jayt, _ in binding_rows() for p in jayt) == sorted(BINDING_JAYT)
    assert len(binding_rows()) == len(BINDING_JAYT) == 8
    assert all(len(jayt) == 1 for jayt, _ in binding_rows())


def test_every_rigpack_path_of_the_binding_rows_exists():
    for _jayt, rigpack in binding_rows():
        assert rigpack, _jayt
        for p in rigpack:
            assert (ROOT / p).is_file(), p


def test_the_binding_left_out_list_names_what_did_not_come_over():
    left = ' '.join(binding_section().split(LEFT_OUT_BINDING)[1].split())
    for words in ('Every dictionary entry, command code, model name and value of a real radio',
                  'The per-radio dictionary file names', 'The radio-specific lookup helpers',
                  'The jayt-side tests that assert radio facts'):
        assert words in left, words


def test_every_binding_row_of_the_run_is_in_the_seed_record():
    import json
    record = pathlib.Path(os.environ.get('RIGPACK_SEED_RECORD', ''))
    if not record.is_file():
        pytest.skip('no seed record in this checkout')
    listed = {f['path'] for f in json.loads(record.read_text(encoding='utf-8'))['files']}
    assert set(BINDING_JAYT) <= listed


@pytest.mark.skipif(not os.environ.get('RIGPACK_DENY_LIST'), reason='RIGPACK_DENY_LIST is not set')
def test_the_binding_section_holds_no_deny_listed_word():
    sys.path.insert(0, str(ROOT / 'tools'))
    from check_deny_list import patterns, scan
    assert scan([('docs/SEED.md (binding api completion)', binding_section())], patterns()) == []


PORTS_HEADING = '### Port classification and link settings (ADR 0031, delivery step 2)'
LEFT_OUT_PORTS = '#### Left out of the port classification and link settings'
PORTS_JAYT = [
    'crates/jayt-core/src/api/mod.rs',
    'crates/jayt-py/python/jayt/_jayt.pyi',
    'crates/jayt-py/python/jayt/serial.py',
    'crates/jayt-py/src/api.rs',
]


def ports_section():
    text = seed_text()
    start = text.index(PORTS_HEADING)
    end = text.find('\n### ', start + 1)
    return text[start:] if end < 0 else text[start:end]


def ports_rows():
    rows = []
    for line in ports_section().split(LEFT_OUT_PORTS)[0].splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def test_the_ports_section_follows_the_binding_section_and_names_the_seed_commit():
    assert seed_text().index(PORTS_HEADING) > seed_text().index(BINDING_HEADING)
    assert PORTS_HEADING not in binding_section()
    body = ' '.join(ports_section().split())
    assert '`a781aa1`' in body and 'read-only' in body and 'No history was copied' in body


def test_the_ports_rows_are_exactly_the_four_seed_files():
    assert sorted(p for jayt, _ in ports_rows() for p in jayt) == sorted(PORTS_JAYT)
    assert len(ports_rows()) == len(PORTS_JAYT) == 4
    assert all(len(jayt) == 1 for jayt, _ in ports_rows())


def test_every_rigpack_path_of_the_ports_rows_exists():
    for _jayt, rigpack in ports_rows():
        assert rigpack, _jayt
        for p in rigpack:
            assert (ROOT / p).is_file(), p


def test_the_ports_left_out_list_names_what_did_not_come_over():
    left = ' '.join(ports_section().split(LEFT_OUT_PORTS)[1].split())
    for words in ('USB vendor and product ids', 'Port names, baud rates, model and radio names',
                  'The per-radio role texts', 'The line-signal flag and the `usb_ids` of the link result',
                  'The serial run loop and the port opener', 'The jayt write refusal'):
        assert words in left, words


def test_every_ports_row_of_the_run_is_in_the_seed_record():
    import json
    record = pathlib.Path(os.environ.get('RIGPACK_SEED_RECORD', ''))
    if not record.is_file():
        pytest.skip('no seed record in this checkout')
    listed = {f['path'] for f in json.loads(record.read_text(encoding='utf-8'))['files']}
    assert set(PORTS_JAYT) <= listed


@pytest.mark.skipif(not os.environ.get('RIGPACK_DENY_LIST'), reason='RIGPACK_DENY_LIST is not set')
def test_the_ports_section_holds_no_deny_listed_word():
    sys.path.insert(0, str(ROOT / 'tools'))
    from check_deny_list import patterns, scan
    assert scan([('docs/SEED.md (port classification)', ports_section())], patterns()) == []


SHELL_COMPLETION_HEADING = '### Shell completion (ADR 0031, delivery step 3)'
LEFT_OUT_COMPLETION = '#### Left out of the shell completion'
COMPLETION_JAYT = [
    'crates/jayt-cli/src/mcp.rs',
    'crates/jayt-cli/src/mcp_tests.rs',
    'crates/jayt-cli/tests/mcp.rs',
    'crates/jayt-py/python/jayt/__init__.py',
    'crates/jayt-py/python/jayt/_jayt.pyi',
    'crates/jayt-py/src/api.rs',
]


def completion_section():
    text = seed_text()
    start = text.index(SHELL_COMPLETION_HEADING)
    end = text.find('\n### ', start + 1)
    return text[start:] if end < 0 else text[start:end]


def completion_rows():
    rows = []
    for line in completion_section().split(LEFT_OUT_COMPLETION)[0].splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def test_the_completion_section_follows_the_ports_section_and_names_the_seed_commit():
    assert seed_text().index(SHELL_COMPLETION_HEADING) > seed_text().index(PORTS_HEADING)
    assert SHELL_COMPLETION_HEADING not in ports_section()
    body = ' '.join(completion_section().split())
    assert '`a781aa1`' in body and 'read-only' in body and 'No history was copied' in body


def test_the_completion_rows_are_exactly_the_six_seed_files():
    assert sorted(p for jayt, _ in completion_rows() for p in jayt) == sorted(COMPLETION_JAYT)
    assert len(completion_rows()) == len(COMPLETION_JAYT) == 6
    assert all(len(jayt) == 1 for jayt, _ in completion_rows())


def test_every_rigpack_path_of_the_completion_rows_exists():
    for _jayt, rigpack in completion_rows():
        assert rigpack, _jayt
        for p in rigpack:
            assert (ROOT / p).is_file(), p


def test_the_completion_left_out_list_names_what_did_not_come_over():
    left = ' '.join(completion_section().split(LEFT_OUT_COMPLETION)[1].split())
    for words in ('Radio and model names in tool texts and argument enums', 'Command codes and example frames',
                  'Menu, list and setting names and example setting paths', 'The tone lookup tool and its tables',
                  'The country and region arguments', 'The per-format target lists of the import tool',
                  'The file-writing edit tools of jayt'):
        assert words in left, words


def test_every_completion_row_of_the_run_is_in_the_seed_record():
    import json
    record = pathlib.Path(os.environ.get('RIGPACK_SEED_RECORD', ''))
    if not record.is_file():
        pytest.skip('no seed record in this checkout')
    listed = {f['path'] for f in json.loads(record.read_text(encoding='utf-8'))['files']}
    assert set(COMPLETION_JAYT) <= listed


@pytest.mark.skipif(not os.environ.get('RIGPACK_DENY_LIST'), reason='RIGPACK_DENY_LIST is not set')
def test_the_completion_section_holds_no_deny_listed_word():
    sys.path.insert(0, str(ROOT / 'tools'))
    from check_deny_list import patterns, scan
    assert scan([('docs/SEED.md (shell completion)', completion_section())], patterns()) == []
