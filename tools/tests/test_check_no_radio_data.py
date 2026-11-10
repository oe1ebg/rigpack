"""Unit tier for tools/check_no_radio_data.py. Data-free: every positive is generated here."""
import json
import pathlib
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import check_no_radio_data as nr  # noqa: E402

NONE = nr.Extra()


def refused(name, data=b'plain text\n', extra=NONE):
    return nr.check_files([(name, data)], extra)


@pytest.mark.parametrize('name', ['a.img', 'a.BIN', 'x/y.dat', 'c.csv', 'c.pcap', 'c.pcapng', 'v.exe', 'm.pdf', 'd.7z'])
def test_extensions_of_images_captures_and_vendor_files_are_refused(name):
    assert refused(name)


@pytest.mark.parametrize('name', ['captures/x.txt', 'sub/backups/x.txt', 'extracted/a/b.txt', 'decompiled/x.c'])
def test_directories_for_captures_and_vendor_material_are_refused(name):
    assert refused(name)


def test_ordinary_files_and_similar_names_pass():
    assert not refused('docs/PACKS.md')
    assert not refused('my_backups/x.txt')


def test_conformance_is_skipped_whatever_it_holds():
    assert not refused('conformance/files/a.bin', bytes(5000))


def test_an_unknown_binary_blob_is_refused_but_small_and_media_files_pass():
    blob = b'\x01\x02\x00\x03' * 400
    assert 'possible radio image' in refused('notes.txt', blob)[0]
    assert not refused('tiny.txt', b'\x00' * 100)
    assert not refused('logo.png', b'\x89PNG\r\n\x1a\n' + bytes(2000))
    assert not refused('f.woff2', b'wOF2' + bytes(2000))


def test_the_name_does_not_matter_for_binary_content():
    assert refused('anything.txt', bytes(2048))


def test_json_and_yaml_radio_documents():
    doc = {'radio': 'some-radio', 'source': {'format': 'x'}, 'channels': []}
    assert 'radio json document' in refused('a.txt', json.dumps(doc).encode())[0]
    assert 'radio yaml document' in refused('a.txt', b'radio: some-radio\nsource:\n  format: x\n')[0]
    assert not refused('a.txt', json.dumps({'radio': 'r'}).encode())
    assert not refused('a.txt', json.dumps({'radio': 3, 'source': 1}).encode())
    assert not refused('a.txt', b'radio mentioned in prose\n')
    assert not refused('a.txt', b'\xff\xfe radio')
    assert not refused('a.txt', b'{"radio": broken')


def test_extra_signatures_extend_the_checks_without_shipping_any():
    extra = nr.Extra(['.xyz'], [{'name': 'sig', 'offset': 2, 'bytes': b'\xde\xad', 'sizes': {8}}])
    assert refused('a.XYZ', b'x', extra)
    assert 'sig' in refused('a.txt', b'\x00\x00\xde\xad' + bytes(4), extra)[0]
    assert not refused('a.txt', b'\x00\x00\xde\xad' + bytes(5), extra)   # size not listed
    assert not refused('a.txt', b'\x00\x00\xde\xad' + bytes(4), NONE)
    anysize = nr.Extra([], [{'name': 's', 'offset': 0, 'bytes': b'AB', 'sizes': set()}])
    assert refused('a.txt', b'AB', anysize)


def test_extra_signatures_load_from_the_environment_or_the_local_file(tmp_path):
    spec = {'extensions': ['.q'], 'signatures': [{'name': 'n', 'hex': 'cafe', 'offset': 1}]}
    f = tmp_path / 'sig.json'
    f.write_text(json.dumps(spec), encoding='utf-8')
    e = nr.Extra.load(tmp_path, {'RIGPACK_EXTRA_SIGNATURES': str(f)})
    assert e.extensions == {'.q'} and e.signatures[0]['bytes'] == b'\xca\xfe'
    (tmp_path / '.local').mkdir()
    (tmp_path / '.local' / 'signatures.json').write_text(json.dumps(spec), encoding='utf-8')
    assert nr.Extra.load(tmp_path, {}).extensions == {'.q'}
    assert nr.Extra.load(tmp_path / 'none', {}).signatures == ()
    with pytest.raises(SystemExit):
        nr.Extra.load(tmp_path, {'RIGPACK_EXTRA_SIGNATURES': str(tmp_path / 'missing.json')})


def test_main_on_named_files_and_usage(tmp_path, monkeypatch, capsys):
    monkeypatch.setenv('RIGPACK_EXTRA_SIGNATURES', '')
    monkeypatch.setattr(nr.Extra, 'load', classmethod(lambda cls, *a, **k: NONE))
    ok, bad = tmp_path / 'ok.txt', tmp_path / 'bad.img'
    ok.write_text('hi', encoding='utf-8')
    bad.write_bytes(b'x')
    assert nr.main([str(ok)]) == 0
    assert nr.main([str(ok), str(bad)]) == 1
    assert 'bad.img' in capsys.readouterr().out
    assert nr.main([]) == 2
    assert nr.main(['--nonsense']) == 2


def test_main_staged_and_tracked_read_git(monkeypatch, capsys):
    monkeypatch.setattr(nr.Extra, 'load', classmethod(lambda cls, *a, **k: NONE))
    monkeypatch.setattr(nr, 'staged_items', lambda: [('s.img', b'x')])
    assert nr.main(['--staged']) == 1
    monkeypatch.setattr(nr, 'tracked_items', lambda: [('t.txt', b'x')])
    assert nr.main(['--tracked']) == 0
    assert '0 file(s) refused of 1' in capsys.readouterr().out


def test_git_helpers_return_lists():
    assert isinstance(nr.tracked_items(), list)
    assert isinstance(nr.staged_items(), list)
