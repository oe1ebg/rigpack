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


def test_the_mapping_lists_exactly_the_schema_paths_and_the_cli_paths_of_parts_2_to_4():
    jayt = [p for row in shell_rows() for p in row[0]]
    assert sorted(jayt) == sorted(JAYT + JAYT_CLI + JAYT_RADIO + JAYT_MCP)
    assert len(JAYT_RADIO) == 8
    assert len(JAYT_MCP) == 5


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


def test_the_left_out_list_names_the_deferred_cli_parts():
    body = section(shell_section_with_subsections(), 'Left out', 3)
    for word in (
        'rt_notes_surfaces.rs', 'radio_identify', '`identify`', 'Driver::identify', '--allow-operate',
        'radio_set_setting', 'live-write radio', 'channels_get', 'settings_set', '--baud', '--plan', '--ex', '--cat',
        '--opt-in', '--confirm', 'port classes', 'operator hints', 'container words',
        'live-write radio allowlist', 'script backends',
    ):
        assert word in body or word.capitalize() in body, word
    # the lines of the radio stubs and the missing test hook are gone
    assert 'no test hook exists' not in body
    assert 'bodies of the radio subcommands' not in body


def test_the_shell_section_lists_what_was_left_out():
    body = section(shell_section_with_subsections(), 'Left out', 3)
    assert body.count('\n- ') >= 3


def test_the_codec_mapping_and_the_drift_row_are_updated_only_where_needed():
    text = seed_text()
    assert 'Planned: `binding_api`' not in text
    assert 'ported in the shell-layer seed' in text
    codec = section(text, 'Mapping', 2)
    assert 'binding_api' not in codec


def test_switchover_names_the_sha_and_lists_no_frozen_path():
    body = ' '.join(switchover_section().split())
    assert '`a781aa1`' in body
    assert 'catch-up' in body and "owner's go" in body and 'jayt' in body
    listed = [line for line in switchover_section().splitlines() if line.startswith('- `')]
    assert listed == []
    assert 'Frozen jayt paths' not in body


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
