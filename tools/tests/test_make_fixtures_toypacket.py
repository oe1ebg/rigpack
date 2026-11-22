"""Unit tier for tools/make_fixtures_toypacket.py (data-free: the fixtures are made up and generated in memory)."""
import json
import pathlib
import struct
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import make_fixtures_toypacket as tp  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]


@pytest.fixture(scope='module')
def files():
    return tp.build_fixtures()


def test_generation_is_deterministic(files):
    assert files == tp.build_fixtures()


def test_every_file_is_under_conformance_toypacket(files):
    assert files and all(p.startswith(('toypacket/files/', 'toypacket/check/')) for p in files)


def test_the_committed_files_are_what_the_generator_makes(files):
    for rel, data in files.items():
        assert (ROOT / 'conformance' / rel).read_bytes() == data, rel


def test_compression_has_one_canonical_form_and_round_trips():
    data = bytes([7] * 3 + [1, 2, 3, 3, 4] + [9] * 200 + list(range(256)) * 2)
    stream = tp.compress(data)
    assert tp.decompress(stream) == data
    assert tp.compress(bytes([5, 5])) == bytes([1, 5, 5])
    assert tp.compress(bytes([5] * 3)) == bytes([0x80, 5])
    assert tp.compress(bytes([5] * 129)) == bytes([0xFE, 5])
    assert tp.compress(bytes([5] * 130)) == bytes([0xFE, 5, 0, 5])
    assert tp.compress(b'') == b''
    assert tp.compress(bytes(range(200))) == bytes([127]) + bytes(range(128)) + bytes([71]) + bytes(range(128, 200))
    loose = tp.literal_only(data)
    assert loose != stream and tp.decompress(loose) == data
    with pytest.raises(AssertionError):
        tp.decompress(bytes([0xFF, 1]))


def test_the_xor_key_applied_twice_is_the_identity():
    data = bytes(range(40))
    assert tp.xor(data) != data
    assert tp.xor(tp.xor(data)) == data
    assert len(tp.KEY) == 5


def test_the_container_is_header_plus_obfuscated_stream():
    image = tp.image_bytes(tp.fixture_images()['image_a_basic'])
    c = tp.container_bytes(image, 3)
    version, body_len, image_len, checksum = struct.unpack('<HIIH', c[4:16])
    assert c[:4] == b'TPKC' and version == 3 and image_len == len(image)
    body = c[16:]
    assert body_len == len(body) and checksum == sum(body) & 0xFFFF
    assert body != tp.compress(image) and tp.decompress(tp.xor(body)) == image
    assert tp.container_bytes(image, 3, checksum_delta=1)[14:16] != c[14:16]


def test_the_directory_is_consistent_with_the_table_bytes():
    for name, im in tp.fixture_images().items():
        data = tp.image_bytes(im)
        count, total = struct.unpack('<HI', data[16:22])
        assert data[:4] == b'TPKT' and count == len(im['tables']) and total == len(data), name
        cursor = tp.HEAD + tp.ENTRY * count
        for i, (table, size, items) in enumerate(im['tables']):
            tid, flags, offset, rsize, n = struct.unpack('<BBHHH', data[tp.HEAD + 8 * i:tp.HEAD + 8 * i + 8])
            assert (tid, offset, rsize, n) == (tp.TABLE_IDS[table], cursor, size, len(items)), (name, table)
            cursor += size * n
        assert cursor == total


def test_the_images_have_at_least_two_record_sizes_for_one_table():
    sizes = {dict((t, s) for t, s, _ in im['tables'])['channels'] for im in tp.fixture_images().values()}
    assert len(sizes) >= 3


def test_a_cut_record_keeps_its_byte_and_a_wide_record_its_tail():
    narrow = tp.record_bytes('channels', tp.chan(1, 'Nar', 1, 1, 7, tail=bytes([0x2A])), 15)
    assert len(narrow) == 15 and narrow[14] == 0x2A
    assert tp.residual('channels', tp.chan(tail=bytes([0x2A])), 15) == '00' * 14 + '2a'
    wide = tp.record_bytes('zones', tp.zone('Z', tail=bytes([1, 2, 3, 4])), 24)
    assert wide[20:] == bytes([1, 2, 3, 4])
    assert tp.residual('zones', tp.zone('Z'), 20) is None
    assert tp.record_bytes('zones', tp.zone('Z', 1, 0, False, 5), 19)[18:] == b'\x00'


def test_the_non_canonical_container_and_the_secret_fixture(files):
    doc = json.loads(files['toypacket/files/container_noncanonical.lossless.json'])
    assert doc['container']['stream_hex']
    assert 'stream_hex' not in json.loads(files['toypacket/files/container_a.lossless.json'])['container']
    secrets = json.loads(files['toypacket/files/image_a_basic.secrets.json'])
    assert secrets['secrets'] == {'settings.pin': 7316}
    plain = json.loads(files['toypacket/files/image_a_basic.plain.json'])
    assert plain['settings']['pin'] == {'redacted': True}


def test_every_mutant_differs_from_its_base_and_lists_its_findings(files):
    checked = 0
    for rel, data in files.items():
        if not rel.startswith('toypacket/check/') or not rel.endswith('.findings.json'):
            continue
        spec = json.loads(data)
        stem = rel[:-len('.findings.json')]
        mutant = next(files[p] for p in files if p.startswith(stem + '.') and not p.endswith('.json'))
        base_name = spec['base']
        base = next(files[p] for p in files if p.startswith('toypacket/files/' + base_name + '.')
                    and not p.endswith('.json'))
        assert mutant != base, rel
        assert spec['findings'] and all(f['code'] in tp.SEVERITY for f in spec['findings'])
        checked += 1
    assert checked >= 10
    codes = {f['code'] for rel, d in files.items() if rel.startswith('toypacket/check/') and rel.endswith('.findings.json')
             for f in json.loads(d)['findings']}
    assert {'tp-directory', 'tp-checksum', 'structure', 'value'} <= codes
