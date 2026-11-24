"""The table-edit section of docs/SEED.md records the jayt check (R21, R2)."""
import pathlib
import re

SEED = pathlib.Path(__file__).resolve().parents[2] / 'docs' / 'SEED.md'


def _section() -> str:
    text = SEED.read_text(encoding='utf-8')
    m = re.search(r'^## Table edits \(R21\)\n(.*?)(?=^## |\Z)', text, re.S | re.M)
    assert m, 'section "Table edits (R21)" is missing'
    return ' '.join(m.group(1).split())


def test_check_is_recorded():
    s = _section()
    for needle in ('46dd161', '2026-11-24', 'crates/jayt-core/src/edit.rs', 'x-entry-address',
                   'channels_get', 'channels_set', 'channels_delete', 'settings_get', 'settings_set',
                   'keep its JSON kind'):
        assert needle in s, needle
    assert 'no add, no reorder, no reference renumbering' in s
    assert 'radio-specific' in s


def test_conclusion():
    s = _section()
    assert 'nothing was seeded for R21' in s
    assert 'built new' in s
    assert 'candidate for the K3 shell-layer seed' in s
    assert 'R12' in s


def test_placeholder_is_gone():
    assert 'not been checked yet' not in SEED.read_text(encoding='utf-8')
    assert 'to be completed' not in _section()
