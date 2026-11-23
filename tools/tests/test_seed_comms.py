"""The comms-layer section of docs/SEED.md and docs/SWITCHOVER.md (R2, ADR 0010)."""
import os
import pathlib
import re
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from test_switchover_paths import DOCS, TICKS, section  # noqa: E402

ROOT = DOCS.parent
SEEDED = [
    'crates/jayt-core/src/protocol/frames.rs',
    'crates/jayt-core/src/protocol/mod.rs',
    'crates/jayt-core/src/protocol/session/mod.rs',
    'crates/jayt-core/src/protocol/session/io.rs',
    'crates/jayt-core/src/protocol/session/params.rs',
]
SERIAL = [
    'crates/jayt-serial/src/transport.rs',
    'crates/jayt-serial/src/serial.rs',
    'crates/jayt-serial/src/fake.rs',
    'crates/jayt-serial/src/transcript.rs',
    'crates/jayt-serial/src/capture.rs',
    'crates/jayt-serial/src/hex.rs',
]
DRIVER = [
    'crates/jayt-serial/src/driver.rs',
    'crates/jayt-serial/src/backup.rs',
    'crates/jayt-serial/src/identity.rs',
    'crates/jayt-serial/src/plans.rs',
]
PLANNED = ['crates/jayt-serial/src/live.rs']


def seed_text():
    return (DOCS / 'SEED.md').read_text(encoding='utf-8')


def comms_section():
    return section(seed_text(), 'Comms layer', 2)


def comms_rows():
    """(jayt cell paths, rigpack cell paths) of each row of the comms mapping table."""
    rows = []
    for line in comms_section().splitlines():
        if line.startswith('|') and '`' in line:
            cells = line.strip().strip('|').split('|')
            rows.append((TICKS.findall(cells[0]), TICKS.findall(cells[1])))
    return rows


def test_the_comms_section_names_the_seed_commit_date_and_method():
    body = comms_section()
    assert '`ab883f2`' in body and '2026-11-22' in body
    assert 'git show' in body and 'No history was copied' in body
    assert 'Not seeded' in body and 'catch-up' in body and 'freeze' in body


def test_the_mapping_has_the_proto_the_serial_and_the_driver_paths():
    jayt = [p for row in comms_rows() for p in row[0]]
    assert sorted(jayt) == sorted(SEEDED + SERIAL + DRIVER + PLANNED)


def test_every_rigpack_path_in_the_mapping_exists():
    paths = [p for row in comms_rows() for p in row[1]]
    assert paths
    for p in paths:
        assert (ROOT / p).exists(), p


def test_the_codec_mapping_is_not_disturbed():
    codec = [p for p in re.findall(r'`(crates/jayt-core/[^`]+)`', section(seed_text(), 'Mapping', 2))]
    assert codec and not set(codec) & set(SEEDED)


def test_the_driver_files_map_to_the_driver_and_live_is_planned():
    rows = {p: row[1] for row in comms_rows() for p in row[0]}
    for p in DRIVER:
        assert rows[p] and all(r.startswith(('crates/rigpack-io/src/driver', 'crates/rigpack-proto/src/driver_pack'))
                               for r in rows[p]), p
    line = next(line for line in comms_section().splitlines() if '`%s`' % PLANNED[0] in line)
    assert '| planned |' in line and rows[PLANNED[0]] == []


def test_the_unseeded_list_names_the_gate_module():
    assert 'protocol/gate.rs' in comms_section()


@pytest.mark.skipif(not os.environ.get('RIGPACK_DENY_LIST'), reason='RIGPACK_DENY_LIST is not set')
def test_the_comms_section_spec_and_this_test_hold_no_deny_listed_word():
    sys.path.insert(0, str(ROOT / 'tools'))
    from check_deny_list import patterns, scan
    sources = [
        ('docs/SEED.md (comms)', comms_section()),
        ('SPEC.md', (ROOT / 'SPEC.md').read_text(encoding='utf-8')),
        ('test_seed_comms.py', pathlib.Path(__file__).read_text(encoding='utf-8')),
    ]
    assert scan(sources, patterns()) == []


def test_switchover_lists_the_seeded_paths_and_needs_no_trailer():
    text = (DOCS / 'SWITCHOVER.md').read_text(encoding='utf-8')
    body = section(text, 'Comms layer', 2)
    assert 'seeded' in body and 'part 1' in body and 'ab883f2' in body
    for p in SEEDED + DRIVER + PLANNED:
        assert '`%s`' % p in body
    assert 'Kit-Port:' in body and 'no' in body.lower()
