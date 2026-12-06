"""Unit tier for tools/check_tracked_paths.py, against temporary git repositories and explicit paths."""
import pathlib
import shutil
import subprocess
import sys

import pytest

TOOLS = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
import check_tracked_paths as tp  # noqa: E402

GIT = shutil.which('git')
needs_git = pytest.mark.skipif(GIT is None, reason='needs git')


def _git(cwd, *args):
    subprocess.run([GIT, *args], cwd=cwd, check=True, capture_output=True)


def _make(tmp_path, monkeypatch):
    _git(tmp_path, 'init', '-q')
    monkeypatch.setattr(tp, 'ROOT', tmp_path)
    return tmp_path


def _add(repo, name, stage=True):
    f = repo / name
    f.parent.mkdir(parents=True, exist_ok=True)
    f.write_text('x\n', encoding='utf-8')
    if stage:
        _git(repo, 'add', name)


def _stage_in_index_only(repo, name):
    """Stage `name` without a file at that path: a path this long may exceed the path limit of a runner."""
    blob = subprocess.run(
        [GIT, 'hash-object', '-w', '--stdin'], cwd=repo, check=True, capture_output=True, input=b'x\n'
    ).stdout.decode('ascii').strip()
    _git(repo, 'update-index', '--add', '--cacheinfo', f'100644,{blob},{name}')


def _run(argv, capsys):
    rc = tp.main(argv)
    return rc, capsys.readouterr().out


@pytest.mark.parametrize('path', [
    'pkg/.vitest/attachments/a.png', 'a/test-results/x.txt', 'a/b/playwright-report/index.html',
    'a/coverage/lcov.info', 'a/.pytest_cache/v/cache/lastfailed', '.vitest/x.json',
])
def test_test_output_is_refused(path):
    assert any('test output' in r for r in tp.classify(path))


@pytest.mark.parametrize('path', ['tools/coverage_floors.json', 'docs/coverage.md', 'a/test-results', 'src/main.rs'])
def test_similar_names_pass(path):
    assert tp.classify(path) == []


def test_the_length_limit_is_exact_and_names_length_and_limit():
    ok = 'a/' + 'b' * (tp.MAX_PATH_LENGTH - 2)
    assert len(ok) == 150 and tp.classify(ok) == []
    bad = ok + 'c'
    reasons = tp.classify(bad)
    assert len(reasons) == 1 and '151' in reasons[0] and '150' in reasons[0]


def test_backslashes_count_as_forward_slashes_and_both_reasons_are_reported():
    assert tp.classify('a\\coverage\\x') != []
    both = 'coverage/' + 'x' * 150
    assert len(tp.classify(both)) == 2
    assert len(tp.check_paths([both])) == 2


def test_explicit_paths_do_not_consult_git(capsys):
    rc, out = _run(['src/ok.rs'], capsys)
    assert rc == 0 and 'tracked paths: 0 refused of 1 checked' in out
    rc, out = _run(['src/ok.rs', 'x/.vitest/a.png'], capsys)
    assert rc == 1 and 'x/.vitest/a.png' in out and '1 refused of 2' in out


def test_no_arguments_print_the_usage(capsys):
    assert tp.main([]) == 2
    assert tp.main(['--bogus']) == 2
    assert 'check_tracked_paths.py' in capsys.readouterr().err


@needs_git
def test_tracked_mode(tmp_path, monkeypatch, capsys):
    repo = _make(tmp_path, monkeypatch)
    _add(repo, 'src/a.txt')
    _add(repo, 'tools/coverage_floors.json')
    rc, out = _run(['--tracked'], capsys)
    assert rc == 0 and 'tracked paths: 0 refused' in out
    _add(repo, 'pkg/.vitest/attachments/a.png')
    rc, out = _run(['--tracked'], capsys)
    assert rc == 1 and 'pkg/.vitest/attachments/a.png: test output' in out


@needs_git
def test_tracked_mode_refuses_a_long_path(tmp_path, monkeypatch, capsys):
    repo = _make(tmp_path, monkeypatch)
    _stage_in_index_only(repo, 'd/' + 'n' * 148)
    assert not (repo / 'd').exists()
    assert _run(['--tracked'], capsys)[0] == 0
    _stage_in_index_only(repo, 'd/' + 'n' * 149)
    assert not (repo / 'd').exists()
    rc, out = _run(['--tracked'], capsys)
    assert rc == 1 and '151 characters' in out and 'limit of 150' in out


@needs_git
def test_staged_mode_sees_the_index_only(tmp_path, monkeypatch, capsys):
    repo = _make(tmp_path, monkeypatch)
    _add(repo, 'ok.txt')
    _add(repo, 'a/coverage/x.txt', stage=False)
    rc, out = _run(['--staged'], capsys)
    assert rc == 0 and '0 refused of 1' in out
    _git(repo, 'add', 'a/coverage/x.txt')
    rc, out = _run(['--staged'], capsys)
    assert rc == 1 and 'a/coverage/x.txt' in out
