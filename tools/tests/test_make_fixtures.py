"""Unit tier for tools/make_fixtures.py (data-free: the fixtures are made up and generated in memory)."""
import json
import pathlib
import struct
import sys
import zlib

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import make_fixtures as mf  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]


@pytest.fixture(scope='module')
def files():
    return mf.generate()


def test_generation_is_deterministic(files):
    again = mf.generate()
    assert files == again
    assert mf.os.environ['SOURCE_DATE_EPOCH'] == '1700000000'


def test_the_committed_conformance_tree_is_what_the_generator_makes(files):
    assert mf.compare(files, mf.read_tree(ROOT / 'conformance')) == []


def test_check_mode_reports_missing_extra_and_changed_files(files, tmp_path, capsys):
    mf.write_tree(files, tmp_path)
    assert mf.main(['--check', '--out', str(tmp_path)]) == 0
    assert 'all as generated' in capsys.readouterr().out
    victim = tmp_path / 'toyclone' / 'files' / 'image_a_basic.tcimg'
    victim.write_bytes(victim.read_bytes()[:-1] + b'\x01')
    (tmp_path / 'toyclone' / 'files' / 'image_a_empty.plain.json').unlink()
    (tmp_path / 'toyclone' / 'stray.txt').write_text('x', encoding='utf-8')
    assert mf.main(['--check', '--out', str(tmp_path)]) == 1
    out = capsys.readouterr().out
    assert 'differs: toyclone/files/image_a_basic.tcimg' in out
    assert 'missing: toyclone/files/image_a_empty.plain.json' in out
    assert 'not generated: toyclone/stray.txt' in out
    assert mf.main(['--check', '--out', str(tmp_path / 'nowhere')]) == 1


def test_writing_removes_stale_generated_files(files, tmp_path, capsys):
    mf.write_tree(files, tmp_path)
    stale = tmp_path / 'toyclone' / 'files' / 'old.json'
    stale.write_text('{}', encoding='utf-8')
    assert mf.main(['--out', str(tmp_path)]) == 0
    assert not stale.exists()
    assert 'wrote' in capsys.readouterr().out


def test_the_manifest_has_a_hash_for_every_other_file(files):
    manifest = json.loads(files['MANIFEST.json'])
    assert set(manifest['files']) == set(files) - {'MANIFEST.json'}
    for rel, row in manifest['files'].items():
        assert row['size'] == len(files[rel])
        assert row['sha256'] == mf.sha(files[rel])


def test_every_fixture_has_its_expectations(files):
    names = [p for p in files if p.startswith('toyclone/files/') and p.endswith(('.tcimg', '.tcx'))]
    assert len(names) == 7
    for p in names:
        stem = p.rsplit('.', 1)[0]
        for ext in ('plain', 'lossless', 'secrets', 'detect', 'findings'):
            assert '%s.%s.json' % (stem, ext) in files, (p, ext)
    mutants = [p for p in files if p.startswith('toyclone/check/') and not p.endswith('.json')]
    assert len(mutants) >= 14
    for p in mutants:
        assert p.rsplit('.', 1)[0] + '.findings.json' in files


def test_image_sizes_and_magic(files):
    a = files['toyclone/files/image_a_basic.tcimg']
    b = files['toyclone/files/image_b_basic.tcimg']
    assert (len(a), len(b)) == (1734, 3334) == (mf.layout_geometry('a')['size'], mf.layout_geometry('b')['size'])
    assert a[:8] == b'TCIMTC1A' and b[:8] == b'TCIMTC1B'
    c = files['toyclone/files/container_a.tcx']
    assert c[:4] == b'TOYC' and len(c) == 20 + 192 + 1734 + 2
    assert struct.unpack('<H', c[-2:])[0] == sum(c[:-2]) & 0xFFFF


def test_the_settings_are_stored_twice(files):
    a = files['toyclone/files/image_a_basic.tcimg']
    assert a[mf.OFF_SET:mf.OFF_SET + mf.SET] == a[mf.OFF_COPY:mf.OFF_COPY + mf.SET]
    assert a[mf.OFF_SET:mf.OFF_SET + 2] == bytes([0x12, 0x34])  # the lock code 1234 as BCD


def test_the_secret_is_only_in_the_secrets_document(files):
    plain = files['toyclone/files/image_a_basic.plain.json'].decode('utf-8')
    lossless = files['toyclone/files/image_a_basic.lossless.json'].decode('utf-8')
    secrets = json.loads(files['toyclone/files/image_a_basic.secrets.json'])
    assert secrets['secrets'] == {'settings.lock_code': 1234}
    for text in (plain, lossless):
        assert '"redacted": true' in text and '1234' not in text


def test_stale_empty_and_non_ascii_slots_are_in_the_fixtures(files):
    doc = json.loads(files['toyclone/files/image_a_basic.plain.json'])
    assert 20 not in doc['slots']['used'] and doc['channels'][20]['name'] == 'Old one'
    assert doc['channels'][7]['name'] is None
    assert doc['channels'][2]['name'] == 'Peak 1°C'
    raw = files['toyclone/files/image_a_basic.tcimg']
    at = mf.OFF_CH + 2 * 16 + 8
    assert raw[at:at + 8] == b'Peak 1\xdfC' and raw[mf.OFF_CH + 7 * 16 + 8:mf.OFF_CH + 7 * 16 + 16] == mf.PLACEHOLDER


def test_the_fixtures_cover_both_bitmap_orders_and_layout_b_fields(files):
    a = files['toyclone/files/image_a_basic.tcimg']
    used, skip = a[mf.OFF_BMP:mf.OFF_BMP + 13], a[mf.OFF_BMP + 13:mf.OFF_BMP + 26]
    assert (used[0], used[1], used[5]) == (0x3F, 0x02, 0x01)  # slots 0-5, 9 and 40, least significant bit first
    assert (skip[0], skip[1]) == (0x10, 0x40)  # slots 3 and 9, most significant bit first
    doc = json.loads(files['toyclone/files/image_b_basic.plain.json'])
    c0 = doc['channels'][0]
    assert (c0['dtmf'], c0['label'], c0['group'], c0['talkback'], c0['priority']) == ('*123#', 'T\u00fcr1', 3, True, 5)
    lossless = json.loads(files['toyclone/files/image_b_basic.lossless.json'])
    assert lossless['channels'][0]['unknown_hex'][34:36] == 'a0'
    assert lossless['header']['unknown_hex'][32:36] == '7c80'


def test_the_blob_is_b64z_in_the_lossless_container_document(files):
    doc = json.loads(files['toyclone/files/container_a.lossless.json'])
    blob = next(e for e in doc['unknown_hex'] if e['name'] == 'blob')
    assert zlib.decompress(mf.binascii.a2b_base64(blob['b64z'])) == mf.blob_pattern(192)
    assert 'unknown_hex' not in blob and doc['container']['version'] == 1
    assert [e['offset'] for e in doc['unknown_hex']] == sorted(e['offset'] for e in doc['unknown_hex'])


def test_every_mutant_differs_from_its_base_and_names_its_findings(files):
    for p, data in files.items():
        if not p.startswith('toyclone/check/') or p.endswith('.json'):
            continue
        meta = json.loads(files[p.rsplit('.', 1)[0] + '.findings.json'])
        assert meta['findings'], p
        base = meta['base']
        ext = '.tcx' if meta['format'] == 'tc_container' else '.tcimg'
        assert data != files['toyclone/files/' + base + ext], p
        offs = [f['offset'] for f in meta['findings']]
        assert offs == sorted(offs), p
        for f in meta['findings']:
            assert f['severity'] == mf.SEVERITY[f['code']]


def test_the_normalisation_cases_use_the_nearest_allowed_step(files):
    case = json.loads(files['toyclone/normalisation/step_tie.json'])
    assert case['expected'] == {'settings': {'step_hz': 6250}}
    assert case['notes'] == ['settings.step_hz: 8125 -> 6250']
    same = json.loads(files['toyclone/normalisation/step_allowed.json'])
    assert same['notes'] == [] and same['document'] == same['expected']
    assert json.loads(files['toyclone/normalisation/step_above.json'])['expected']['settings']['step_hz'] == 25000


def test_packers():
    assert mf.bcd_be(1234, 2) == b'\x12\x34' and mf.bcd_be(42, 2) == b'\x00\x42'
    with pytest.raises(ValueError):
        mf.bcd_be(100000, 2)
    assert mf.ascii_field('A°', 4, 0xFF) == b'A\xdf\xff\xff'
    with pytest.raises(ValueError):
        mf.ascii_field('toolong', 3, 0)
    assert mf.digits_field('*07#', 3) == b'\xa0\x7b\xff' and mf.digits_field('', 2) == b'\xff\xff'
    assert mf.digits_field('123456', 3) == b'\x12\x34\x56'
    with pytest.raises(ValueError):
        mf.digits_field('1234567', 3)
    assert mf.utf16_field('Tü', 8) == b'T\x00\xfc\x00\x00\x00\x00\x00'
    with pytest.raises(ValueError):
        mf.utf16_field('abcde', 8)
    assert mf.bitmap_bytes([0, 9], False, 2) == b'\x01\x02' and mf.bitmap_bytes([0, 9], True, 2) == b'\x80\x40'
    assert mf.with_checksum(b'\x01\x02\x00\x00') == b'\x01\x02\x03\x00'


def test_zlib_stored_is_a_valid_stream_on_every_size():
    for n in (0, 1, 192, 65535, 65536, 70000):
        data = bytes(i % 7 for i in range(n))
        assert zlib.decompress(mf.zlib_stored(data)) == data
    assert mf.zlib_stored(b'abc') == mf.zlib_stored(b'abc')


def test_segment_splits_zero_runs_like_the_rust_helper():
    assert mf.segment(bytes(8), 0, 8) == [(0, 8, True)]
    assert mf.segment(b'\x01\x02\x03', 0, 3) == [(0, 3, False)]
    assert mf.segment(b'\x01\x00\x00\x00\x00\x02', 0, 6) == [(0, 1, False), (1, 4, True), (5, 1, False)]
    assert mf.segment(b'\x01\x00\x00\x02', 0, 4) == [(0, 4, False)]  # a run shorter than 4 stays in the piece
    assert mf.segment(b'abc', 2, 2) == []


def test_apply_extras_reaches_list_elements():
    doc = {'channels': [{'a': 1}, {'a': 2}], 'header': {}}
    out = mf.apply_extras(doc, {'channels.1.unknown_hex': 'ff', 'header.unknown_hex': '00'}, [{'name': 'x'}])
    assert out['channels'][1]['unknown_hex'] == 'ff' and out['header']['unknown_hex'] == '00'
    assert out['unknown_hex'] == [{'name': 'x'}] and 'unknown_hex' not in doc['header']


def test_the_unverified_model_has_its_warning(files):
    f = json.loads(files['toyclone/files/image_b_unverified.findings.json'])
    assert [(x['code'], x['offset']) for x in f['findings']] == [('unverified-model', 4)]
    d = json.loads(files['toyclone/files/image_b_unverified.detect.json'])
    assert d['model_status'] == 'unverified'
