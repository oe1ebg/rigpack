import hashlib
import importlib.util
import io
import pathlib

import pytest

SPEC = importlib.util.spec_from_file_location(
    'fetch_build_deps', pathlib.Path(__file__).resolve().parents[1] / 'fetch_build_deps.py')
fbd = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(fbd)

BODY = b'pinned content'


@pytest.fixture
def env(tmp_path, monkeypatch):
    monkeypatch.setattr(fbd, 'CACHE', tmp_path / 'cache')
    monkeypatch.setattr(fbd, 'ROOT', tmp_path)
    monkeypatch.setattr(fbd, 'DEPS', {
        '_doc': 'x',
        'good': {'version': '1', 'file': 'good.js', 'url': 'https://example.invalid/good', 'sha256': hashlib.sha256(BODY).hexdigest()},
        'bad': {'version': '1', 'file': 'bad.js', 'url': 'https://example.invalid/bad', 'sha256': '0' * 64},
        'ci': {'version': '1', 'file': 'ci.deb', 'url': 'https://example.invalid/ci', 'sha256': '0' * 64, 'ci_only': True},
    })
    calls = []

    def urlopen(url, timeout):
        calls.append(url)
        return io.BytesIO(BODY)
    monkeypatch.setattr(fbd.urllib.request, 'urlopen', urlopen)
    return calls


def test_a_download_with_the_pinned_hash_is_cached_and_reused(env):
    p = fbd.fetch('good')
    assert p.read_bytes() == BODY
    assert fbd.fetch('good') == p
    assert env == ['https://example.invalid/good']


def test_a_download_with_another_hash_is_deleted_and_refused(env):
    with pytest.raises(SystemExit):
        fbd.fetch('bad')
    assert not (fbd.CACHE / 'bad.js').exists() and not (fbd.CACHE / 'bad.js.part').exists()


def test_a_cached_file_with_a_wrong_hash_is_fetched_again(env):
    fbd.CACHE.mkdir(parents=True)
    (fbd.CACHE / 'good.js').write_bytes(b'tampered')
    assert fbd.fetch('good').read_bytes() == BODY


def test_main_path_prints_the_path_and_default_skips_ci_only_entries(env, capsys, monkeypatch):
    assert fbd.main(['--path', 'good']) == 0
    assert capsys.readouterr().out.strip().endswith('good.js')
    monkeypatch.setitem(fbd.DEPS, 'bad', dict(fbd.DEPS['bad'], sha256=hashlib.sha256(BODY).hexdigest()))
    assert fbd.main([]) == 0
    out = capsys.readouterr().out
    assert 'good 1' in out and 'ci' not in out.replace('cache', '')
