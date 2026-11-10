"""Unit tier for tools/check_adr_index.py (data-free)."""
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import check_adr_index as adr  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]


def adr_text(status='proposed', date='2026-11-10'):
    return '# 1. T\n\n**Status:** %s\n**Date:** %s\n' % (status, date)


def make(tmp_path, files, index):
    for name, text in files.items():
        (tmp_path / name).write_text(text, encoding='utf-8')
    (tmp_path / 'README.md').write_text(index, encoding='utf-8')
    return adr.check(tmp_path)


def test_a_consistent_directory_passes_for_any_number_of_adrs(tmp_path):
    files = {'0000-template.md': 'x', **{'%04d-a.md' % n: adr_text() for n in range(1, 13)}}
    index = '\n'.join('| [%04d](%04d-a.md) |' % (n, n) for n in range(1, 13))
    assert make(tmp_path, files, index) == (12, [])


def test_unlisted_status_date_and_dangling_supersede_are_reported(tmp_path):
    files = {'0001-a.md': adr_text(), '0002-b.md': adr_text('superseded by 0009'), '0003-c.md': '# 3. C\n'}
    count, problems = make(tmp_path, files, '[x](0001-a.md) [y](0002-b.md)')
    assert count == 3
    assert '0003-c.md: not listed in docs/adr/README.md' in problems
    assert any('0003-c.md: missing "**Status:**' in p for p in problems)
    assert any('0003-c.md: missing "**Date:**' in p for p in problems)
    assert '0002-b.md: superseded by 0009, which does not exist' in problems


def test_an_index_link_to_a_missing_file_is_reported(tmp_path):
    _, problems = make(tmp_path, {'0001-a.md': adr_text()}, '[a](0001-a.md) [b](0002-b.md)')
    assert problems == ['README.md: lists 0002-b.md, which does not exist']


def test_main_prints_the_summary(capsys):
    rc = adr.main()
    assert rc == 0, capsys.readouterr().out
    assert 'ADR index:' in capsys.readouterr().out


def test_the_repository_index_is_consistent():
    count, problems = adr.check(ROOT / 'docs' / 'adr')
    assert problems == [] and count >= 1
