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
    assert files and all(p.startswith(('toypacket/files/', 'toypacket/check/', 'toypacket/proto/', 'toypacket/gate/',
                                                      'toypacket/driver/', 'toypacket/leave/', 'toypacket/unlock/', 'toypacket/identify/', 'toypacket/request_write/',
                                                      'toypacket/padded_write/', 'toypacket/operator_value/', 'toypacket/diagnostic/', 'toypacket/record/',
                                                      'toypacket/device_info/', 'toypacket/edits/',
                                                      'toypacket/api_edits/', 'toypacket/lookup/', 'toypacket/ports/',
                                                      'toypacket/ui_e2e/', 'toypacket/schema/', 'toypacket/ble/', 'toypacket/ble_driver/',
                                                      'toypacket/live/', 'toypacket/restore/'))
                         for p in files)


def test_the_file_session_scenarios_are_generated_with_their_driver_metadata_and_bytes(files):
    names = ['list', 'export_0', 'export_1', 'export_2', 'index_out_of_range', 'select_size_over_max',
             'chunk_ends_early', 'refused_delete', 'refused_write']
    for name in names:
        doc = json.loads(files['toypacket/files/%s/01-files.json' % name])
        assert doc['driver']['session'] == 'files' and doc['driver']['path'] == 'read', name
        assert doc['driver']['expect'] in ('ok', 'machine-failed', 'file-change-refused'), name
    for i, size in enumerate((100, 64, 0)):
        assert files['toypacket/files/entry_%d.bin' % i] == tp.file_content(i) and len(tp.file_content(i)) == size
        doc = json.loads(files['toypacket/files/export_%d/01-files.json' % i])
        assert doc['driver']['bytes'] == 'toypacket/files/entry_%d.bin' % i
    for name in ('refused_delete', 'refused_write'):
        assert json.loads(files['toypacket/files/%s/01-files.json' % name])['events'] == []
    # the exported frames are only the declared file-session requests: no programming mode, no image read or write
    for name in ('list', 'export_0', 'export_1', 'export_2'):
        for e in json.loads(files['toypacket/files/%s/01-files.json' % name])['events']:
            if 'send' in e:
                assert 0x5501 <= int(e['send'][6:10], 16) <= 0x5506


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
    suffix = tp.container_suffix()
    assert len(suffix) == 3 and suffix.hex() in (ROOT / 'packs/toypacket/spec/fields.json').read_text(encoding='utf-8')
    assert body_len == len(body) and checksum == (sum(body) + sum(suffix)) & 0xFFFF != sum(body) & 0xFFFF
    assert body != tp.compress(image) and tp.decompress(tp.xor(body)) == image
    assert tp.container_bytes(image, 3, checksum_delta=1)[14:16] != c[14:16]


def test_the_sealed_fixtures_hold_the_u8_sum_of_the_declared_header_range(files):
    decl = next(f for f in json.loads((ROOT / 'packs/toypacket/spec/fields.json').read_text(encoding='utf-8'))['formats']
                if f['key'] == 'tp_sealed')['checksums'][0]
    assert (decl['kind'], decl['start'], decl['length']) == ('sum8', 0, 7)
    sealed = [p for p in files if p.startswith('toypacket/files/') and p.endswith('.tps')]
    assert len(sealed) >= 2 and len({files[p][4:7] for p in sealed}) == len(sealed)
    for p in sealed:
        data = files[p]
        assert data[:4] == b'TPKS' and data[7] == sum(data[:7]) % 256
    spoiled = files['toypacket/check/bad_sealed_sum.tps']
    assert spoiled[7] != sum(spoiled[:7]) % 256
    found = json.loads(files['toypacket/check/bad_sealed_sum.findings.json'])['findings']
    assert [(f['code'], f['offset'], f['region']) for f in found] == [('structure', 7, 'tp_sealed.header')]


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


def test_the_off_grid_mutant_sets_one_odd_dwell_and_expects_one_value_finding(files):
    base = files['toypacket/files/image_a_basic.tpimg']
    mutant = files['toypacket/check/off_grid_dwell.tpimg']
    spec = json.loads(files['toypacket/check/off_grid_dwell.findings.json'])
    diff = [i for i in range(len(base)) if base[i] != mutant[i]]
    at = tp.HEAD + 3 * tp.ENTRY + 16 + 14
    assert len(base) == len(mutant) and diff == [at]
    assert struct.unpack('<H', mutant[at:at + 2])[0] % 2 == 1 and struct.unpack('<H', mutant[at:at + 2])[0] * 10 <= 5000
    assert [(f['code'], f['rule'], f['severity'], f['offset'], f['region']) for f in spec['findings']] == [
        ('value', 'field_range', 'error', at, 'tp_image.channels')]
    assert 'toypacket/check/off_grid_dwell.tpimg' in files


def test_every_fixture_dwell_is_on_the_20_ms_grid(files):
    for rel, data in files.items():
        if not rel.startswith('toypacket/files/') or not rel.endswith('.tpimg'):
            continue
        for e in range(data[16]):
            tid, size, count = data[32 + 8 * e], *struct.unpack('<HH', data[32 + 8 * e + 4:32 + 8 * e + 8])[:2]
            off = struct.unpack('<H', data[32 + 8 * e + 2:32 + 8 * e + 4])[0]
            if tid != 1 or size < 16:
                continue
            for i in range(count):
                raw = struct.unpack('<H', data[off + i * size + 14:off + i * size + 16])[0]
                assert raw * 10 % 20 == 0, rel


# ---------------------------------------------------------------------------------------------- the radio side

def sequences(files):
    return {rel.split('/')[-1][:-5]: json.loads(d) for rel, d in files.items()
            if rel.startswith('toypacket/proto/') and rel.endswith('.json')}


def frames_of(seq):
    return [bytes.fromhex(e['send']) for e in seq['events'] if 'send' in e]


def valid_packet(frame):
    return (len(frame) >= 4 and frame[0] == tp.SYNC and struct.unpack('>H', frame[1:3])[0] + 4 == len(frame)
            and sum(frame[:-1]) & 0xFF == frame[-1])


def test_the_recorded_sequences_have_the_documented_layout(files):
    seqs = sequences(files)
    assert set(seqs) == {'read_image', 'read_entries', 'write_image', 'maintenance_read', 'maintenance_write',
                         'error_password', 'error_password_request', 'error_timeout', 'error_short_answer', 'error_checksum', 'error_nak',
                         'error_disconnect', 'read_sized', 'read_sized_over', 'read_sized_under', 'read_fixed',
                         'error_fixed_checksum'}
    for name, seq in seqs.items():
        assert set(seq) == {'name', 'description', 'schema_version', 'machine', 'inputs', 'events', 'outcome'}, name
        assert seq['name'] == name and seq['machine'] in ('read_image', 'read_entries', 'write_image', 'read_sized',
                                                                   'read_fixed')
        assert set(seq['outcome']) <= {'done', 'failed', 'save_backup'}
        last = 0
        for e in seq['events']:
            assert len(e) <= 2 and set(e) <= {'send', 'recv', 'at', 'tick', 'disconnect'}, (name, e)
            if 'recv' in e:
                assert e['at'] > last
                last = e['at']
            if 'send' in e:
                assert valid_packet(bytes.fromhex(e['send'])), (name, e)
        for e in seq['events']:
            if 'recv' in e and e['recv'] and name not in ('error_short_answer', 'error_checksum', 'read_sized', 'read_fixed',
                                                                    'error_fixed_checksum'):
                assert valid_packet(bytes.fromhex(e['recv'])), (name, e)


def test_every_frame_has_a_correct_envelope_length_and_checksum(files):
    n = 0
    for name, seq in sequences(files).items():
        for frame in frames_of(seq):
            assert valid_packet(frame), name
            payload = frame[3:-1]
            assert payload[2] == tp.SEL
            n += 1
    assert n > 30
    # the helpers build what the documentation says
    p = tp.message(tp.READ, 0, 64, 64)
    assert p == bytes([0xA5, 0, 8]) + struct.pack('>HBBHH', tp.READ, tp.SEL, 0, 64, 64) + p[-1:]
    assert valid_packet(tp.entry_request(3, 1)) and valid_packet(tp.announce_request(90, 172))
    assert len(tp.entry_request(3, 1)) == 11 and len(tp.announce_request(90, 172)) == 16
    assert valid_packet(tp.answer(tp.IDENT, b'x'))


def test_the_write_image_compresses_back_and_every_block_lies_inside_the_announced_length(files):
    seq = sequences(files)['write_image']
    normal, edited, _, _ = tp.radio_images()
    stream = tp.compress(edited)
    assert tp.decompress(stream) == edited
    sent = frames_of(seq)
    announce = [f for f in sent if struct.unpack('>H', f[3:5])[0] == tp.ANNOUNCE]
    assert len(announce) == 1
    transfer, image = struct.unpack('>II', announce[0][7:15])
    assert (transfer, image) == (len(stream), len(edited))
    writes = [f for f in sent if struct.unpack('>H', f[3:5])[0] == tp.WRITE]
    assert sent.index(announce[0]) < sent.index(writes[0])
    got, nxt = b'', 0
    for f in writes:
        address, length = struct.unpack('>HH', f[7:11])
        data = f[11:-1]
        assert address == nxt and length == len(data) and address + length <= transfer
        got += data
        nxt = address + length
    assert nxt == transfer and tp.decompress(got) == edited
    reads = [f for f in sent if struct.unpack('>H', f[3:5])[0] == tp.READ]
    assert [struct.unpack('>HH', f[7:11]) for f in reads] == [(0, 64), (64, 64), (128, 44)]
    assert seq['outcome']['save_backup'] == 'proto/radio_normal.tpimg'
    assert normal != edited


def test_the_images_of_the_radio_side(files):
    normal, edited, maint, maint_edited = tp.radio_images()
    assert {len(x) for x in (normal, edited, maint, maint_edited)} == {tp.IMAGE_SIZE}
    assert maint[4:8] == b'TPMT' and normal[4:8] == b'TP1A' and maint[8:] == normal[8:]
    assert files['toypacket/proto/radio_normal.tpimg'] == normal
    assert files['toypacket/proto/radio_maint_edit.tpimg'] == maint_edited
    # the edit is inside the channel table (the writable area of the policy), nowhere else
    diff = [i for i in range(len(normal)) if normal[i] != edited[i]]
    assert diff and all(56 <= i < 120 for i in diff)


def test_the_maintenance_sequences_stop_at_the_ident(files):
    for name in ('maintenance_read', 'maintenance_write'):
        seq = sequences(files)[name]
        assert len(frames_of(seq)) == 2
        assert seq['outcome']['failed'] == {'reason': 'unexpected-answer', 'step': 'ident', 'address': None,
                                            'key': None}
        ident = bytes.fromhex([e for e in seq['events'] if 'recv' in e][1]['recv'])
        assert ident[3 + 4] == 0x7E
    err = sequences(files)['error_password']
    assert err['outcome']['failed']['reason'] == 'nak' and err['outcome']['failed']['step'] == 'enter'


def test_the_gate_corpus_is_deterministic_and_its_twin_decisions_are_recomputed_identically(files):
    corpus = json.loads(files['toypacket/gate/corpus.json'])
    assert files['toypacket/gate/corpus.json'] == tp.radio_files()['toypacket/gate/corpus.json']
    proto = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    gates = {c['name']: tp.protocol_gate.Gate(proto, c['path'], c['opt_ins'], c['target'], c['bounds'],
                                              c.get('secret_marker', False))
             for c in corpus['configs']}
    for case in corpus['cases']:
        assert gates[case['config']].check(bytes.fromhex(case['frame'])) == case['twin']
    assert {c['class'] for c in corpus['cases']} == set(tp.GATE_CLASSES)
    assert {c['config'] for c in corpus['cases']} == {c['name'] for c in tp.GATE_CONFIGS}
    kinds = {c['twin'].get('refusal') for c in corpus['cases'] if c['twin']['decision'] == 'refuse'}
    assert kinds == {'denied', 'not_admitted', 'opt_in_disabled', 'bound_exceeded'}
    entries = {c['twin']['entry'] for c in corpus['cases'] if c['twin']['decision'] == 'admit'}
    assert entries == {'rd_enter', 'rd_ident', 'rd_block', 'rd_entry', 'rd_leave', 'wr_announce', 'wr_block',
                       'wr_clock', 'wr_stamp', 'rd_live_get', 'wr_live_set', 'cr_unlock', 'cr_relock',
                       'rd_ones16_be', 'rd_ones16_le', 'rd_invsum'}
    assert all(c['twin']['refinement'] is False for c in corpus['cases'] if c['twin']['decision'] == 'admit')
    denied = {c['twin']['deny'] for c in corpus['cases'] if c['twin'].get('refusal') == 'denied'}
    assert denied == {'dn_enter_other', 'dn_leave_unsafe'}
    assert len(corpus['cases']) == len(tp.gate_frames()) * len(tp.GATE_CONFIGS)


def test_the_checksum_kind_frames_have_good_and_bad_cases_of_both_kinds_and_orders(files):
    """Schema 1.2.0 (issue 473): the corpus admits good frames of each new kind, odd and even spans, both byte orders,
    and refuses a frame with one wrong checksum byte. The frame builders know no twin: a known value is checked by hand."""
    assert tp.ones16_bytes(b'\x01\x02\x03\x04', 'big') == b'\xfb\xf9'
    assert tp.ones16_bytes(b'\x01\x02\x03', 'big') == b'\xfb\xfd'
    assert tp.ones16_bytes(b'\x01\x02\x03', 'little') == b'\xfb\xfd'
    assert tp.ones16_bytes(b'\xff\xff\xff\xff\x00\x01', 'big') == b'\xff\xfe'
    assert tp.inv_sum8_plus_frame(b'\x01')[-1] == (255 - 0xC4 + 90) & 0xFF
    corpus = json.loads(files['toypacket/gate/corpus.json'])
    admitted = {}
    for c in corpus['cases']:
        if c['twin']['decision'] == 'admit' and c['twin']['entry'] in ('rd_ones16_be', 'rd_ones16_le', 'rd_invsum'):
            admitted.setdefault(c['twin']['entry'], set()).add(len(bytes.fromhex(c['frame'])))
    assert set(admitted) == {'rd_ones16_be', 'rd_ones16_le', 'rd_invsum'}
    for entry in ('rd_ones16_be', 'rd_ones16_le'):
        assert any(n % 2 == 0 for n in admitted[entry]) and any(n % 2 == 1 for n in admitted[entry])
    frames = [f for _, f in tp.checksum_kind_frames()]
    for sync in (tp.CK_BE_SYNC, tp.CK_LE_SYNC, tp.CK_INV_SYNC):
        assert any(f[:1] == bytes([sync]) for f in frames)
    # a frame with one wrong checksum byte is refused in every configuration
    for c in corpus['cases']:
        f = bytes.fromhex(c['frame'])
        if c['class'] == 'broken_framing' and f[:1] in (b'\xc1', b'\xc2', b'\xc3') and len(f) >= 3:
            ck = len(f) - (1 if f[0] == 0xC3 else 2)
            good = (tp.inv_sum8_plus_frame(f[1:ck]) if f[0] == 0xC3
                    else tp.ones16_frame(f[0], 'be' if f[0] == 0xC1 else 'le', f[1:ck]))
            if f != good:
                assert c['twin']['decision'] == 'refuse', c


def test_the_lcg_and_the_frame_builders_are_stable():
    a, b = tp.Lcg(1), tp.Lcg(1)
    assert [a.next(1000) for _ in range(5)] == [b.next(1000) for _ in range(5)]
    assert tp.Lcg(2).pick('abc') in 'abc'
    assert tp.gate_frames() == tp.gate_frames()
    assert tp.stream_blocks(bytes(130)) == [(0, bytes(64)), (64, bytes(64)), (128, bytes(2))]
    assert tp.reseal(b'\x01\x02') == tp.seal(b'\x01\x02')
    assert tp.admitted_seeds()


# ---- the driver transcripts

DRIVER_SCENARIOS = ['disconnect_during_write', 'firmware_mismatch', 'generated_readback_before_overlay',
                    'generated_readback_outside', 'generated_readback_wrong', 'generated_write',
                    'grown_read', 'grown_read_over_max', 'identify',
                    'maintenance_identity', 'operator_value_missing', 'operator_value_out_of_range',
                    'operator_value_write', 'read_back_mismatch', 'readback_outside_range', 'readback_tolerated',
                    'reconnect_then_read_back', 'success']


def driver_scenario(files, name):
    """The transcripts of a scenario, in file order: [(file name, document)]."""
    prefix = 'toypacket/driver/%s/' % name
    return [(k[len(prefix):], json.loads(v)) for k, v in sorted(files.items()) if k.startswith(prefix)]


def sends(doc):
    return [e['send'] for e in doc['events'] if 'send' in e]


def test_every_driver_scenario_exists(files):
    names = sorted({k.split('/')[2] for k in files if k.startswith('toypacket/driver/')})
    assert names == DRIVER_SCENARIOS
    for name in names:
        docs = driver_scenario(files, name)
        for i, (file, doc) in enumerate(docs, 1):
            assert file.startswith('%02d-' % i)
            assert doc['driver']['scenario'] == name
            assert not any('control' in e for e in doc['events'])
            assert doc['driver']['expect'] == docs[0][1]['driver']['expect']


def test_the_identify_scenario_is_enter_ident_leave_with_its_identity(files):
    (file, doc), = driver_scenario(files, 'identify')
    assert file == '01-identify.json'
    assert doc['driver']['identity'] == {'model': 'TP1A', 'firmware': '1.01', 'size': tp.IMAGE_SIZE}
    assert doc['driver']['image'] is None and doc['driver']['path'] == 'read'
    assert len(sends(doc)) == 3


def test_the_driver_files_are_in_the_manifest_with_their_hash(files):
    manifest = json.loads((ROOT / 'conformance' / 'MANIFEST.json').read_text(encoding='utf-8'))['files']
    driver = [k for k in files if k.startswith('toypacket/driver/')]
    assert driver
    for k in driver:
        assert k in manifest, k
        assert tp.sha(files[k]) == manifest[k]['sha256']
        assert len(files[k]) == manifest[k]['size']


def test_disconnect_during_write_has_no_reopen_or_read_back(files):
    docs = driver_scenario(files, 'disconnect_during_write')
    assert [d['driver']['session'] for _, d in docs] == ['backup', 'write']
    assert docs[1][1]['events'][-1] == {'disconnect': True}


def test_maintenance_identity_backup_has_two_sends_and_the_leave(files):
    docs = driver_scenario(files, 'maintenance_identity')
    assert len(docs) == 1 and len(sends(docs[0][1])) == 3
    assert sends(docs[0][1])[-1] == tp.message(tp.LEAVE, tp.NORMAL).hex()
    assert docs[0][1]['driver']['leave'] == 'answered'


def test_the_write_session_announces_the_compressed_length(files):
    _, edited = tp.radio_images()[:2]
    stream = tp.compress(edited)
    for _, doc in driver_scenario(files, 'success'):
        if doc['driver']['session'] != 'write':
            continue
        frames = sends(doc)
        announce = bytes.fromhex(frames[5])
        assert announce == tp.announce_request(len(stream), tp.IMAGE_SIZE)
        blocks = [bytes.fromhex(f) for f in frames[6:-1]]
        assert blocks == [tp.message(tp.WRITE, tp.NORMAL, a, len(c), c) for a, c in tp.stream_blocks(stream)]
        assert bytes.fromhex(frames[-1]) == tp.message(tp.LEAVE, tp.NORMAL)


def test_the_corrupt_byte_is_in_a_channel_record(files):
    assert tp.HEAD + 3 * tp.ENTRY <= tp.DRIVER_CORRUPT_AT < tp.HEAD + 3 * tp.ENTRY + 4 * 16
    docs = driver_scenario(files, 'read_back_mismatch')
    assert docs[0][1]['driver']['corrupt_at'] == tp.DRIVER_CORRUPT_AT
    assert driver_scenario(files, 'success')[0][1]['driver']['corrupt_at'] is None


def test_the_driver_fixtures_are_deterministic():
    assert tp.driver_files() == tp.driver_files()


# ---------------------------------------------------------------------------------------------- table edit cases (R21)

def test_the_new_records_have_the_size_of_the_dictionary():
    im = tp.fixture_images()['image_d_lists']
    t = tp.tables_of(im)
    assert len(tp.new_record_bytes('lists', t['lists'][1][0])) == 21
    assert len(tp.new_record_bytes('index', t['index'][1][0])) == 27
    assert len(tp.image_bytes(im)) == 32 + 5 * 8 + 6 * 16 + 2 * 20 + 12 + 3 * 21 + 27


def test_derived_values_are_recomputed_from_their_definitions():
    im = tp.fixture_images()['image_d_lists']
    lists = {it['id']: it for it in tp.tables_of(im)['lists'][1]}
    assert (lists[7]['size'], lists[7]['first'], lists[7]['prio_first']) == (3, 1, False)
    assert lists[5]['prio_first'] is True and lists[2]['in_use'] is True
    index = tp.tables_of(im)['index'][1][0]
    assert index['total'] == 6 and index['low'] == [1, 3, 5] and index['mid'] == [2] and index['high'] == [0, 4]
    assert index['any'] == [0, 1, 2, 3, 4, 5]
    stale = tp.fixture_images()['image_d_stale']
    assert tp.tables_of(stale)['lists'][1][0]['size'] == 9, 'a deliberately stale value is kept by the fixture'
    assert tp.tables_of(tp.py_derive(tp.clone(stale)))['lists'][1][0]['size'] == 2


def test_references_are_renumbered_by_the_rules_of_the_dictionary():
    remap = tp.py_remap
    assert remap(3, 1, ('add', 2), none=(0,)) == 4 and remap(1, 1, ('add', 2), none=(0,)) == 1
    assert remap(0, 1, ('add', 0), none=(0,)) == 0 and remap(255, 1, ('add', 0), keep=(255,)) == 255
    assert remap(3, 1, ('delete', 2), none=(0,)) is tp.GONE and remap(4, 1, ('delete', 2), none=(0,)) == 3
    assert remap(2, 1, ('move', 1, 4)) == 5 and remap(3, 1, ('move', 1, 4)) == 2
    assert remap(5, 1, ("move", 4, 1)) == 2 and remap(2, 1, ('move', 4, 1)) == 3
    assert remap(2, 1, ('move', 1, 4), follow=False) == 2


def test_every_toypacket_edit_case_is_listed_with_its_outcome():
    files = tp.build_fixtures()
    cases = {p: json.loads(files[p]) for p in files if p.startswith('toypacket/edits/') and p.endswith('.json')}
    covers = set()
    for p, c in cases.items():
        covers.update(c['covers'])
        out = c['outcome']
        if out['kind'] == 'bytes':
            assert 'toypacket/edits/' + out['file'] in files
    assert {'add', 'delete', 'move', 'position', 'id', 'sort', 'refuse', 'clear', 'drop', 'gap', 'fallback', 'follow',
            'stay', 'min_live', 'derived-count', 'derived-copy', 'derived-member_at', 'derived-compare',
            'derived-class_bitmap', 'derived-referenced', 'derived-stale', 'ineligible-target'} <= covers
    refused = cases['toypacket/edits/pos_delete_refused.json']['outcome']['findings']
    assert refused == [{'code': 'dangling-reference', 'severity': 'error', 'offset': 72 + 6 * 16 + 20 + 17,
                        'region': 'tp_image.zones'}]


def test_every_toypacket_api_edit_case_follows_the_schema_and_is_reproducible():
    import spec_check as sc
    files = tp.build_fixtures()
    schemas = sc.load_schemas(ROOT / 'spec' / 'schema')
    registry = sc.make_registry(schemas)
    cases = {p: json.loads(files[p]) for p in files if p.startswith('toypacket/api_edits/') and p.endswith('.json')}
    assert len(cases) >= 26
    covers, calls = set(), set()
    for p, c in cases.items():
        assert list(sc.validation_errors(schemas, registry, 'api_edit_case.schema.json', c)) == [], p
        covers.update(c['covers'])
        calls.add(c['call']['fn'])
        if c['outcome']['kind'] == 'bytes':
            assert 'toypacket/api_edits/' + c['outcome']['file'] in files
    assert calls == {'channels_set', 'channels_delete', 'settings_set', 'channels_add', 'channels_duplicate',
                     'channels_move', 'channels_set_many'}
    assert {'set-in-place', 'set-create', 'delete', 'setting-enum', 'setting-range', 'dangling-reference',
            'derived-class_bitmap', 'position', 'id', 'add', 'duplicate', 'move', 'set-many', 'out-of-range',
            'atomic', 'capacity', 'table-full', 'members-over-count', 'fallback-member', 'min-members',
            'ineligible-target', 'referrer', 'stored-ineligible'} <= covers
    again = tp.api_edit_cases({**tp.fixture_images(), **tp.edit_images()})
    assert again == {p: files[p] for p in again}
    refused = cases['toypacket/api_edits/delete_refused.json']['outcome']['findings']
    assert refused == [{'code': 'dangling-reference', 'severity': 'error', 'offset': 72 + 6 * 16 + 20 + 17,
                        'region': 'tp_image.zones'}]
    # the enum and the range setting change one byte of the settings record, and nothing else of the file
    plain = files['toypacket/files/image_d_lists.tpimg']
    for name in ('setting_enum', 'setting_range'):
        out = files['toypacket/api_edits/%s.tpimg' % name]
        assert len(out) == len(plain) and sum(a != b for a, b in zip(out, plain)) == 1, name


def test_the_delete_that_clears_a_reference_has_effect_cases_and_a_lock_refusal():
    files = tp.build_fixtures()
    api = lambda name: json.loads(files['toypacket/api_edits/%s.json' % name])  # noqa: E731
    done = api('delete_clear_effects')
    assert done['outcome']['effects'] == [{'target': 'home', 'action': 'set', 'old': 3, 'new': 255, 'cause': 'home_list'}]
    assert api('delete_no_effects')['outcome']['effects'] == []
    locked = api('delete_clear_locked')
    assert locked['outcome']['kind'] == 'refused' and locked['base'] == 'files/image_d_lock.tpimg'
    assert [f['code'] for f in locked['outcome']['findings']] == ['field-not-editable']
    # the file after the delete differs from the base in the list table, the home list and the home channel only
    base = files['toypacket/files/image_d_lists.tpimg']
    out = files['toypacket/api_edits/delete_clear_effects.tpimg']
    assert len(out) == len(base) - 21 and out != base
    # the lock image holds one more channel than the base image
    assert len(files['toypacket/files/image_d_lock.tpimg']) == len(base) + 16


def test_the_lookup_cases_cover_every_function_and_follow_their_schema(files):
    cases = [json.loads(v) for p, v in files.items() if p.startswith('toypacket/lookup/')]
    assert {c['call']['fn'] for c in cases} == {'dict_lookup', 'dict_search', 'spec_version', 'command_describe'}
    covers = {t for c in cases for t in c['covers']}
    assert {'lookup-hit', 'lookup-miss', 'search-words', 'limit-clamp', 'pack-filter', 'unknown-pack', 'spec-version',
            'describe-key', 'describe-admitted', 'describe-denied', 'describe-opt-in', 'describe-not-admitted',
            'unknown-key'} <= covers
    assert all(c['pack'] == 'toypacket' and c['schema_version'] == '1.0.0' for c in cases)


def test_the_lookup_twin_follows_the_rules_of_the_lookup_module():
    hit = tp.twin_lookup(['toypacket'], 'RD_IDENT')
    assert hit['count'] == 1 and hit['entries'][0]['dictionary'] == 'toypacket/protocol'
    assert tp.twin_lookup(['toypacket'], 'structure', 0)['entries'].__len__() == 1
    assert tp.twin_lookup(['toypacket'], 'nothing-like-it') == {'count': 0, 'entries': []}
    both = tp.twin_lookup(list(tp.LOOKUP_PACKS), 'rd_ident')
    assert [e['dictionary'] for e in both['entries']] == ['toyclone/protocol', 'toypacket/protocol']
    s = tp.twin_search(['toypacket'], 'READ  ident', 1)
    assert s['shown'] == len(s['hits']) == 1 <= s['total']
    assert tp.lookup_limit(None) == 50 and tp.lookup_limit(0) == 1 and tp.lookup_limit(500) == 200


def test_the_verdict_of_the_gate_twin_has_the_shape_of_the_dictionary():
    v = tp.twin_verdict({'decision': 'refuse', 'refusal': 'bound_exceeded', 'entry': 'e', 'bound': 'b'})
    assert v == {'verdict': 'denied', 'reason': 'bound_exceeded', 'rule': 'e', 'opt_in': None, 'bound': 'b'}
    v = tp.twin_verdict({'decision': 'refuse', 'refusal': 'denied', 'deny': 'd'})
    assert (v['reason'], v['rule']) == ('deny', 'd')
    with pytest.raises(AssertionError):
        tp.twin_verdict({'decision': 'admit', 'entry': 'e', 'refinement': True})


def test_the_port_twin_follows_the_rules_of_the_link_module():
    rule = tp.port_protocol('toyclone')['ports'][0]['match']
    port = {'name': 'a', 'usb_vendor': rule['usb_vendor'].upper(), 'usb_product': rule['usb_product']}
    assert tp.twin_classify(['toyclone'], [port])[0]['class'] == 'programming'
    assert tp.twin_classify(['toyclone'], [dict(port, usb_product=None)])[0]['class'] == 'unclassified'
    assert tp.twin_classify(['toypacket'], [port])[0]['packs'] == []
    modem = {'name': 'toy-modem9', 'description': 'a TOY modem'}
    assert tp.twin_classify(['toyclone', 'toypacket'], [modem])[0] == {
        'name': 'toy-modem9', 'class': 'excluded', 'offered': False,
        'reason': tp.port_protocol('toypacket')['ports'][0]['reason'], 'packs': ['toypacket']}
    assert tp.twin_classify(['toypacket'], [{'name': 'toy-modem9'}])[0]['reason'] == tp.PORT_UNCLASSIFIED
    # the whole name must match the pattern
    assert tp.twin_classify(['toypacket'], [{'name': 'x-toy-modem9', 'description': 'toy modem'}])[0]['class'] == 'unclassified'


def test_the_link_settings_twin_reads_the_dictionary():
    s = tp.twin_link_settings('toyclone')
    assert s['default_baud'] == 19200 and s['allowed_bauds'] == [19200, 25000, 12500] and s['pack'] == 'toyclone'
    assert s['details'] == {'inter_frame_ms': 10}


def test_the_sized_read_recordings_carry_made_up_padding_and_the_header_cases_fail_at_the_first_block(files):
    seqs = sequences(files)
    sized = seqs['read_sized']
    assert sized['machine'] == 'read_sized' and sized['outcome'] == {'done': {'image': 'proto/radio_normal.tpimg'}}
    frames = frames_of(sized)
    assert [struct.unpack('>H', f[3:5])[0] for f in frames] == [tp.ENTER, tp.IDENT, tp.READ, tp.READ, tp.READ, tp.LEAVE]
    assert [struct.unpack('>HH', f[7:11]) for f in frames[2:5]] == [(0, 64), (64, 64), (128, 44)]
    recvs = [bytes.fromhex(e['recv']) for e in sized['events'] if 'recv' in e]
    plain = [r for r in recvs if valid_packet(r)]
    with_padding = [r for r in recvs if r[0] == tp.SYNC and not valid_packet(r) and len(r) > 4
                    and len(r) == struct.unpack('>H', r[1:3])[0] + 4 + len(r[struct.unpack('>H', r[1:3])[0] + 4:])]
    apart = [r for r in recvs if r[:1] != bytes([tp.SYNC])]
    assert plain and with_padding and apart
    for r in with_padding + apart:
        pad = r[struct.unpack('>H', r[1:3])[0] + 4:] if r[0] == tp.SYNC else r
        assert 0 < len(pad) <= tp.PAD_MAX
    # every event is answered after the line idled: the recorded clock moves on by the idle gap
    ats = [e['at'] for e in sized['events'] if 'recv' in e]
    assert ats == sorted(set(ats))
    assert max(len(r) for r in recvs) <= 128 + tp.PAD_MAX
    for name, size in (('read_sized_over', 4096), ('read_sized_under', 63)):
        seq = seqs[name]
        assert seq['outcome'] == {'failed': {'reason': 'image-size', 'step': 'read_block_sized', 'address': 0,
                                             'key': None}}
        assert len(frames_of(seq)) == 3 and not [e for e in seq['events'] if 'tick' in e or 'disconnect' in e]
        first = bytes.fromhex([e for e in seq['events'] if 'recv' in e][-1]['recv'])
        assert struct.unpack('<I', first[3 + 8 + 18:3 + 8 + 22])[0] == size
        assert not tp.SIZE_MIN <= size <= tp.SIZE_MAX
    normal = tp.radio_images()[0]
    assert struct.unpack('<I', normal[tp.SIZE_AT:tp.SIZE_AT + 4])[0] == tp.IMAGE_SIZE


def test_the_padded_framing_of_the_sized_read_matches_the_generator_constants():
    proto = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    framing = {f['key']: f for f in proto['framings']}['packet_answer_padded']
    assert framing['padding'] == {'idle_ms': tp.PAD_IDLE_MS, 'max_padding': tp.PAD_MAX}
    growth = proto['block_plan']['read_growth']
    assert (growth['size_offset'], growth['size_width'], growth['byte_order']) == (tp.SIZE_AT, 4, 'le')
    assert (growth['min_size'], growth['max_size'], growth['block_size']) == (tp.SIZE_MIN, tp.SIZE_MAX, tp.BLOCK)
    assert tp.PAD_IDLE_MS < tp.STEP_TIMEOUT['read_block_sized']


def test_the_grown_read_scenarios_hold_the_grown_plan_and_the_out_of_limit_stop(files):
    inside = json.loads(files['toypacket/driver/grown_read/01-read.json'])
    over = json.loads(files['toypacket/driver/grown_read_over_max/01-read.json'])
    assert inside['driver']['mode'] == over['driver']['mode'] == 'grown'
    assert inside['driver']['total'] == tp.GROWN_TOTAL < tp.IMAGE_SIZE
    sends = [bytes.fromhex(e['send']) for e in inside['events'] if 'send' in e]
    reads = [m for m in sends if m[3:5] == tp.READ.to_bytes(2, 'big')]
    assert len(reads) == -(-tp.GROWN_TOTAL // tp.BLOCK)
    # the out-of-limit recording holds exactly one block read and nothing after the answer to it
    events = over['events']
    sends = [e for e in events if 'send' in e]
    assert len(sends) == 4 and events[-1].get('recv') is not None
    assert sends[-1]['send'] == tp.message(tp.LEAVE, tp.NORMAL).hex()
    assert over['driver']['expect'] == 'machine-failed' and over['driver']['leave'] == 'answered'


# ---- the generated values (schema 0.3.14, P33)
GENERATED_EXPECT = {'generated_write': 'ok', 'generated_readback_wrong': 'readback-mismatch',
                    'generated_readback_before_overlay': 'readback-mismatch',
                    'generated_readback_outside': 'readback-mismatch'}


def test_the_generated_scenarios_end_as_recorded(files):
    for name, expect in GENERATED_EXPECT.items():
        docs = driver_scenario(files, name)
        assert [d['driver']['session'] for _, d in docs] == ['backup', 'write', 'read-back']
        assert {d['driver']['expect'] for _, d in docs} == {expect}
        assert docs[0][1]['driver']['image'] == 'toypacket/proto/radio_edit_b.tpimg'
        assert len(docs[0][1]['driver']['generated']) == 5
    ok = driver_scenario(files, 'generated_write')[0][1]['driver']
    assert ok['tolerance'] == [dict(t, count=0) for t in ok['tolerance']]
    wrong = driver_scenario(files, 'generated_readback_wrong')[0][1]['driver']
    assert wrong['corrupt_at'] == 128
    outside = driver_scenario(files, 'generated_readback_outside')[0][1]['driver']
    assert outside['corrupt_at'] == 126


def test_the_generated_report_lists_every_declaration_in_order_without_a_value(files):
    d = driver_scenario(files, 'generated_write')[0][1]['driver']
    assert [(g['key'], g['kind'], g['offset'], g['size']) for g in d['generated']] == [
        ('tp_gen_random', 'random', 104, 4), ('tp_gen_clock', 'clock', 108, 4),
        ('tp_gen_local_time', 'local_time', 112, 6), ('tp_gen_host_name', 'host_name', 128, 10),
        ('tp_gen_adapter', 'adapter_address', 162, 6)]
    assert all(set(g) == {'key', 'kind', 'offset', 'size', 'count'} for g in d['generated'])
    assert b'fixed-host' not in json.dumps(d).encode()


def test_the_twin_encodes_the_fixed_sources_independently_of_the_code_under_test():
    from make_fixtures_toypacket import FIXED_CLOCK, gen_value, generated_decls
    by_key = {g['key']: gen_value(g) for g in generated_decls()}
    assert by_key['tp_gen_clock'] == FIXED_CLOCK.to_bytes(4, 'little')
    assert by_key['tp_gen_local_time'] == bytes([0x23, 0x11, 0x14, 0x22, 0x13, 0x20])
    assert by_key['tp_gen_host_name'] == b'fixed-host'
    assert by_key['tp_gen_adapter'] == bytes([2, 0, 0x5E, 0, 0, 1])
    assert len(by_key['tp_gen_random']) == 4


def test_the_transcripts_redact_every_host_value_and_keep_random_and_clock(files):
    from make_fixtures_toypacket import FIXED_ADAPTER, FIXED_HOST, FIXED_CLOCK, redact
    for _, doc in driver_scenario(files, 'generated_write'):
        frames = b''.join(bytes.fromhex(e.get('send') or e.get('recv') or '') for e in doc['events'])
        assert FIXED_HOST not in frames and FIXED_ADAPTER not in frames and bytes([0x23, 0x11, 0x14]) not in frames
        for r in doc.get('redactions', []):
            ev = doc['events'][r['event']]
            data = bytes.fromhex(ev.get('send') or ev.get('recv'))
            assert data[r['offset']:r['offset'] + r['size']] == bytes([0x2A]) * r['size']
    write = driver_scenario(files, 'generated_write')[1][1]
    assert {r['key'] for r in write['redactions']} == {'tp_gen_local_time', 'tp_gen_host_name', 'tp_gen_adapter'}
    assert FIXED_CLOCK.to_bytes(4, 'little') in b''.join(bytes.fromhex(e.get('send', '')) for e in write['events'])
    assert 'redactions' not in driver_scenario(files, 'generated_write')[0][1]
    assert redact([{'tick': 3}]) == ([{'tick': 3}], [])


# ---- the request-driven write (schema 0.3.15, P26)

def rq_scenario(files, name):
    prefix = 'toypacket/request_write/%s/' % name
    return [(k[len(prefix):], json.loads(v)) for k, v in sorted(files.items()) if k.startswith(prefix)]


def test_the_request_driven_scenarios_exist_with_their_sessions_and_results(files):
    names = sorted({k.split('/')[2] for k in files
                    if k.startswith('toypacket/request_write/') and k.endswith('.json')})
    assert names == ['forms', 'out_of_image', 'success']
    ok = rq_scenario(files, 'success')
    assert [d['driver']['session'] for _, d in ok] == ['backup', 'write', 'read-back']
    assert ok[0][1]['driver']['expect'] == 'ok'
    refused = rq_scenario(files, 'out_of_image')
    assert [d['driver']['session'] for _, d in refused] == ['backup', 'write']
    assert refused[0][1]['driver']['expect'] == 'served-bytes-differ'
    for _, doc in ok + refused:
        assert doc['driver']['image'] == 'toypacket/request_write/radio_rq_edit.tpimg'
        assert not any('control' in e for e in doc['events'])


def test_the_success_write_serves_the_requested_slices_in_the_radios_order_with_a_repeat_and_a_skip(files):
    normal, edited = tp.request_images()
    asks = tp.request_asks(normal, edited)
    (_, doc) = rq_scenario(files, 'success')[1]
    events = doc['events']
    requests = [bytes.fromhex(e['recv']) for e in events if 'recv' in e and bytes.fromhex(e['recv'])[3:5] == b'\x52\x03']
    assert requests == [tp.request_message(a, n) for a, n in asks] + [tp.request_message(0, 0)]
    data = [bytes.fromhex(e['send']) for e in events if 'send' in e and bytes.fromhex(e['send'])[3:5] == b'\x52\x02']
    assert data == [tp.message(tp.WRITE, tp.NORMAL, a, n, edited[a:a + n]) for a, n in asks]
    assert data[1] == data[2], 'a repeated request is served again'
    asked = {i for a, n in asks for i in range(a, a + n)}
    changed = {i for i in range(len(normal)) if normal[i] != edited[i]}
    assert changed <= asked, 'every changed byte is asked'
    skipped = set(range(len(normal))) - asked
    assert skipped and all(normal[i] == edited[i] for i in skipped), 'a skipped slice equals the backup'
    assert len({a for a, _ in asks}) < len(asks) and len({n for _, n in asks}) > 1, 'a repeat and varying sizes'
    # the backup read is the host's own, before any request
    first_request = next(i for i, e in enumerate(events) if 'recv' in e and bytes.fromhex(e['recv'])[3:5] == b'\x52\x03')
    assert sum(1 for e in events[:first_request] if 'send' in e) == 2 + 3


def test_the_refused_scenario_asks_outside_the_image_and_sends_no_data_frame(files):
    (_, doc) = rq_scenario(files, 'out_of_image')[1]
    sent = [bytes.fromhex(e['send']) for e in doc['events'] if 'send' in e]
    assert not any(f[3:5] == b'\x52\x02' for f in sent)
    last = bytes.fromhex(doc['events'][-1]['recv'])
    assert last == tp.request_message(*tp.RQ_OUT_OF_IMAGE)
    start, count = tp.RQ_OUT_OF_IMAGE
    assert start < tp.IMAGE_SIZE < start + count


def test_the_request_driven_images_carry_the_made_up_firmware_and_the_files_are_in_the_manifest(files):
    normal, edited = tp.request_images()
    assert normal[8:16] == b'RQ-1.0  ' and edited[8:16] == b'RQ-1.0  '
    assert files['toypacket/request_write/radio_rq_normal.tpimg'] == normal
    manifest = json.loads((ROOT / 'conformance' / 'MANIFEST.json').read_text(encoding='utf-8'))['files']
    mine = [k for k in files if k.startswith('toypacket/request_write/')]
    assert len(mine) == 4 + 8
    for k in mine:
        assert k in manifest and tp.sha(files[k]) == manifest[k]['sha256']
    decl = json.loads((ROOT / 'packs/toypacket/spec/protocol.json').read_text(encoding='utf-8'))['request_write'][0]
    assert decl['firmware'] == ['RQ-1.0'] and decl['models'] == ['TP1A']
    other = {d['driver']['image'] for k, v in files.items() if k.startswith('toypacket/driver/')
             for d in [json.loads(v)] if d.get('driver')}
    assert not any(normal[8:16] == fw for fw in (b'1.01     ',)), 'no existing image has this firmware'
    assert 'toypacket/request_write/radio_rq_edit.tpimg' not in other


# ---- the request-driven write with bit fields and a short and a long form (schema 0.3.30)

def bits(raw, first, count):
    """The unsigned integer of `count` bits of `raw` from bit `first`, bit 0 being the most significant bit of raw[0]."""
    return int(''.join(format(b, '08b') for b in raw)[first:first + count], 2)


def test_the_forms_scenario_requests_alternate_between_the_long_and_the_short_form_with_msb_first_bit_fields(files):
    normal, edited = tp.request_images(tp.RQ2_FIRMWARE)
    asks = tp.request_asks(normal, edited)
    docs = rq_scenario(files, 'forms')
    assert [d['driver']['session'] for _, d in docs] == ['backup', 'write', 'read-back']
    assert all(d['driver']['image'] == 'toypacket/request_write/radio_rq2_edit.tpimg' for _, d in docs)
    events = docs[1][1]['events']
    recvs = [bytes.fromhex(e['recv']) for e in events if 'recv' in e]
    # the radio's requests are the recorded frames that carry the 12 bit address and the 7 bit count of each ask, in order
    expected = [tp.forms_request(i, a, n) for i, (a, n) in enumerate(asks + [(0, 0)])]
    positions = [recvs.index(f) for f in expected]
    assert positions == sorted(positions)
    requests = expected
    seen = []
    for i, (frame, (a, n)) in enumerate(zip(requests, asks + [(0, 0)])):
        inner = frame[3:-1]
        assert len(inner) == (4 if i % 2 == 0 else 3), 'long form first, then alternating'
        # the numbering from the most significant bit of the first byte: 12 bit address, 4 flag bits, more, 7 bit count
        assert (bits(inner[:2], 0, 12), bits(inner[:2], 12, 4)) == (a, tp.RQ_FLAGS)
        assert (bits(inner[2:3], 0, 1), bits(inner[2:3], 1, 7)) == (1 if n else 0, n)
        assert tp.request_forms_message(a, n, long_form=i % 2 == 0, more=1 if n else 0) == frame
        if len(inner) == 4:
            assert inner[3] == tp.RQ_TAG
        seen.append(len(inner))
    assert set(seen) == {3, 4}
    data = [bytes.fromhex(e['send']) for e in events if 'send' in e and bytes.fromhex(e['send'])[3:5] == b'\x52\x02']
    assert data == [tp.message(tp.WRITE, tp.NORMAL, a, n, edited[a:a + n]) for a, n in asks]


def test_the_forms_images_carry_the_second_made_up_firmware_and_the_declaration_names_it():
    normal, edited = tp.request_images(tp.RQ2_FIRMWARE)
    assert normal[8:16] == b'RQ-2.0  ' and edited[8:16] == b'RQ-2.0  '
    proto = json.loads((ROOT / 'packs/toypacket/spec/protocol.json').read_text(encoding='utf-8'))
    decl = {d['key']: d for d in proto['request_write']}['tp_request_write_forms']
    assert decl['firmware'] == ['RQ-2.0'] and decl['models'] == ['TP1A']
    layouts = {l['key']: l for l in proto['frame_layouts']}
    inner = layouts['tp_rq_msg']
    assert inner['forms'] == {'short_length': 3, 'long_length': 4}
    # no gate entry reads a layout with a bit range or forms
    gate_layouts = {e['match'].get('layout') for k in ('read_allowlist', 'write_set', 'deny') for e in proto[k]}
    assert not gate_layouts & {'tp_rq_packet', 'tp_rq_msg'}


def test_the_padded_write_session_sends_every_stream_block_in_the_padded_request_framing(files):
    doc = json.loads(files['toypacket/padded_write/success/02-write.json'])
    framing = tp.request_framing()
    assert (framing['size'], framing['pad_byte'], framing['adjust']) == (80, '5a', 4)
    sends = [bytes.fromhex(e['send']) for e in doc['events'] if 'send' in e]
    padded = [f for f in sends if len(f) == 80]
    plain = [f for f in sends if len(f) != 80]
    stream = tp.compress(tp.padded_images()[1])
    blocks = tp.stream_blocks(stream)
    assert len(padded) == len(blocks) > 0 and len(plain) == 7
    for frame, (a, chunk) in zip(padded, blocks):
        packet = tp.message(tp.WRITE, tp.NORMAL, a, len(chunk), chunk)
        assert frame == tp.padded_request(packet)
        assert frame[:len(packet)] == packet and set(frame[len(packet):-1]) == {0x5A}
        assert frame[-1] == sum(frame[:-1]) & 0xFF
        assert int.from_bytes(frame[1:3], 'big') + 4 == len(packet)
    # every other frame, and every answer, is a plain packet
    assert all(f[0] == 0xA5 and f[-1] == sum(f[:-1]) & 0xFF and len(f) < 80 for f in plain)


def test_the_padded_write_scenario_has_its_sessions_images_and_manifest_entries(files):
    normal, edited = tp.padded_images()
    assert normal[8:16] == b'PD-1.0  ' and edited[8:16] == b'PD-1.0  '
    assert files['toypacket/padded_write/radio_pd_normal.tpimg'] == normal
    assert files['toypacket/padded_write/radio_pd_edit.tpimg'] == edited
    names = sorted(k for k in files if k.startswith('toypacket/padded_write/success/'))
    assert [k.rsplit('/', 1)[1] for k in names] == ['01-backup.json', '02-write.json', '03-read-back.json']
    for k in names:
        d = json.loads(files[k])
        assert d['driver']['image'] == 'toypacket/padded_write/radio_pd_edit.tpimg' and d['driver']['expect'] == 'ok'
    manifest = json.loads((ROOT / 'conformance' / 'MANIFEST.json').read_text(encoding='utf-8'))['files']
    mine = [k for k in files if k.startswith('toypacket/padded_write/')]
    assert len(mine) == 2 + 3
    for k in mine:
        assert k in manifest and tp.sha(files[k]) == manifest[k]['sha256']


def test_the_toypacket_padded_entry_has_the_match_and_the_targets_of_the_block_write():
    proto = json.loads((ROOT / 'packs/toypacket/spec/protocol.json').read_text(encoding='utf-8'))
    ws = {e['id']: e for e in proto['write_set']}
    assert ws['wr_block_padded']['match'] == ws['wr_block']['match']
    assert ws['wr_block_padded']['targets'] == ws['wr_block']['targets']
    assert ws['wr_block_padded']['request_framing'] == 'packet_request_fixed_padded'
    assert 'request_framing' not in ws['wr_block']
    framings = {f['key']: f for f in proto['framings']}
    assert framings['packet_request_fixed_padded']['kind'] == 'fixed_padded'
    assert framings['packet_request_fixed_padded']['evidence'] == '?' and 'Made up' in framings['packet_request_fixed_padded']['doc']


def test_the_named_files_hold_groups_members_and_a_reference_by_position(files):
    """F34: TPNM, the model, the pin, four groups, five members; the document shows {index, name}."""
    for name, (model, pin, groups, members) in tp.NAMED_FIXTURES.items():
        data = files['toypacket/files/%s.tpn' % name]
        assert len(data) == 69 and data[:8] == b'TPNM' + model.encode() and data[8:10] == bytes.fromhex('%04d' % pin)
        assert data[10:34] == b''.join(tp.text6(g) for g in groups)
        for i, (member, group) in enumerate(members):
            assert data[34 + 7 * i:34 + 7 * i + 7] == tp.text6(member) + bytes([group])
        plain = json.loads(files['toypacket/files/%s.plain.json' % name])
        for m, (_, group) in zip(plain['members'], members):
            assert m['group']['index'] == group
            assert m['group']['name'] == (None if group == tp.NAMED_NONE else groups[group])
        assert plain['header']['pin'] == {'redacted': True}
        assert json.loads(files['toypacket/files/%s.secrets.json' % name])['secrets'] == {'header.pin': pin}
    # one file has distinct names and a member without a group; the other has two groups with one name
    assert len(set(tp.NAMED_FIXTURES['named_a'][2])) == 4 and tp.NAMED_NONE in [g for _, g in tp.NAMED_FIXTURES['named_a'][3]]
    dup = tp.NAMED_FIXTURES['named_dup'][2]
    assert len(set(dup)) < len(dup)
    assert {g for _, g in tp.NAMED_FIXTURES['named_dup'][3]} >= {0, 1}


def test_the_dual_file_holds_prefixed_settings_four_places_of_rows_and_a_home_row(files):
    """ADR 0057: TPDL, the model, two settings, four places of rows and the same record once more."""
    model, squelch, level, rows, home = tp.DUAL_FIXTURES['dual_a']
    data = files['toypacket/files/dual_a.tpd']
    assert len(data) == 30 and data[:8] == b'TPDL' + model.encode() and data[8:10] == bytes([squelch, level])
    assert data[10:26] == b'Aaa\x0aBbb\x14' + b'\x00\x00\x00\xff' * 2 and data[26:] == b'Hom\x05'
    plain = json.loads(files['toypacket/files/dual_a.plain.json'])
    assert plain['settings'] == {'squelch': squelch, 'audio': {'level': level}}
    assert [r['name'] for r in plain['rows']] == ['Aaa', 'Bbb'] and plain['home'][0]['name'] == 'Hom'
    assert level < len(rows)   # the level names a live row


def test_the_dual_cases_change_only_the_places_that_the_edit_names(files):
    base = files['toypacket/files/dual_a.tpd']
    added = files['toypacket/edits/dual_add_second_region.tpd']
    assert added[:18] == base[:18] and added[18:22] == b'Ccc\x1e' and added[22:] == base[22:]
    assert json.loads(files['toypacket/edits/dual_add_second_region.json'])['edits'][0]['table'] == 'tp.dual_rows'
    squelch = files['toypacket/api_edits/dual_setting_prefixed.tpd']
    assert squelch[8] == 9 and squelch[9:] == base[9:] and squelch[:8] == base[:8]
    level = files['toypacket/api_edits/dual_setting_grouped.tpd']
    assert level[9] == 0 and level[:9] == base[:9] and level[10:] == base[10:]
    refused = json.loads(files['toypacket/api_edits/dual_setting_grouped_dangling.json'])
    assert refused['outcome']['kind'] == 'refused' and refused['outcome']['findings'][0]['offset'] == 9


def test_the_numbered_file_has_six_places_and_stores_no_number(files):
    """ADR 0059: TPNQ, the model, the picked number, six places of a label and a frequency; an unused place is zeros."""
    model, pick, places = tp.NUMBERED_FIXTURES['numbered_a']
    data = files['toypacket/files/numbered_a.tpq']
    assert len(data) == 45 and data[:8] == b'TPNQ' + model.encode() and data[8] == pick
    assert data[9:15] == b'P001' + (100).to_bytes(2, 'little') and data[15:21] == b'P002' + (200).to_bytes(2, 'little')
    assert data[21:33] == bytes(12) and data[33:39] == b'P005' + (500).to_bytes(2, 'little') and data[39:] == bytes(6)
    plain = json.loads(files['toypacket/files/numbered_a.plain.json'])
    assert [(e['slot'], e['label']) for e in plain['entries']] == [(1, 'P001'), (2, 'P002'), (5, 'P005')]
    assert 'toypacket/files/numbered_a.secrets.json' not in files
    assert tp.numbered_bytes(model, pick, places) == data


def test_the_numbered_cases_place_an_entry_by_its_number(files):
    base = files['toypacket/files/numbered_a.tpq']
    added = files['toypacket/api_edits/numbered_add_at.tpq']
    assert added[:21] == base[:21] and added[21:27] == bytes(6)
    assert added[27:33] == b'P004' + (400).to_bytes(2, 'little') and added[33:] == base[33:]
    assert files['toypacket/api_edits/numbered_add_value.tpq'] == added
    assert files['toypacket/edits/numbered_edit_add.tpq'] == added
    refused = json.loads(files['toypacket/api_edits/numbered_move.json'])
    assert refused['outcome'] == {'kind': 'error', 'error': 'request'}
    deleted = files['toypacket/api_edits/numbered_delete.tpq']
    assert deleted[15:21] == bytes(6) and deleted[8] == 5 and deleted[33:39] == base[33:39]


def test_the_masking_functions_match_hand_computed_vectors_and_are_their_own_inverse():
    """F37: xor_repeat repeats the seed; xor_lcg32 steps state * 1664525 + 1013904223 and takes the top byte."""
    assert tp.mask_repeat(bytes([0x11, 0x22, 0x33]), bytes([0xAA] * 8)) == bytes.fromhex('bb8899bb8899bb88')
    state, key = 1, []
    for _ in range(6):
        state = (state * 1664525 + 1013904223) % 2 ** 32
        key.append(state >> 24)
    assert key[0] == 0x3C
    assert tp.mask_lcg32(bytes([1, 0, 0, 0]), bytes(6)) == bytes(key)
    for seed in (bytes([1, 0, 0, 0]), bytes([0xDE, 0xAD, 0xBE, 0xEF])):
        data = bytes(range(20))
        assert tp.mask_lcg32(seed, tp.mask_lcg32(seed, data)) == data
        assert tp.mask_lcg32(seed, data) != data
    assert tp.mask_repeat(bytes([7, 9]), tp.mask_repeat(bytes([7, 9]), b'abcdef')) == b'abcdef'


def test_the_masked_files_store_their_fixed_seeds_and_unmask_to_the_declared_values(files):
    """F37: TPMK, the model, the masked callsign and its 4-byte seed, the masked passcode and its 2-byte seed, the gain;
    the plain document has no seed, the lossless one has both as hex, the secrets document holds the unmasked passcode."""
    assert len(tp.MASKED_FIXTURES) >= 2
    for name, (model, callsign, cseed, passcode, pseed, gain) in tp.MASKED_FIXTURES.items():
        data = files['toypacket/files/%s.tpk' % name]
        assert len(data) == 29 and data[:8] == b'TPMK' + model.encode()
        assert data[16:20] == cseed and data[26:28] == pseed
        assert tp.mask_lcg32(cseed, data[8:16]) == tp.text8(callsign)
        assert tp.mask_repeat(pseed, data[20:26]) == passcode.encode()
        assert data[28] == gain
        assert data[8:16] != tp.text8(callsign) and data[20:26] != passcode.encode()
        plain = json.loads(files['toypacket/files/%s.plain.json' % name])
        assert plain['settings'] == {'callsign': callsign, 'passcode': {'redacted': True}, 'gain': gain}
        lossless = json.loads(files['toypacket/files/%s.lossless.json' % name])
        assert lossless['settings']['callsign_seed'] == cseed.hex() and lossless['settings']['passcode_seed'] == pseed.hex()
        assert json.loads(files['toypacket/files/%s.secrets.json' % name])['secrets'] == {'settings.passcode': passcode}
        assert json.loads(files['toypacket/files/%s.findings.json' % name])['findings'] == []
    assert len({v[2] for v in tp.MASKED_FIXTURES.values()}) == len(tp.MASKED_FIXTURES)


def test_the_masks_of_the_dictionary_name_the_fields_the_generator_masks():
    decl = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'fields.json').read_text(encoding='utf-8'))
    masks = {m['field']: m for m in decl['masks']}
    assert masks['tp.masked_settings.callsign']['function'] == 'xor_lcg32'
    assert masks['tp.masked_settings.passcode']['function'] == 'xor_repeat'
    sizes = {f['key']: f['size'] for f in decl['fields']}
    assert sizes[masks['tp.masked_settings.callsign']['seed']] == 4
    assert sizes[masks['tp.masked_settings.passcode']['seed']] == 2


def test_the_dependency_cases_follow_the_made_up_rules_of_the_dictionary():
    """The api edit and UI cases of the rules are checked against the rules in packs/toypacket/spec/fields.json (the
    generator's own copy is the image description in make_fixtures_toypacket.py; the two must agree)."""
    import spec_check as sc
    files = tp.build_fixtures()
    schemas = sc.load_schemas(ROOT / 'spec' / 'schema')
    registry = sc.make_registry(schemas)
    rules = {r['key']: r for r in json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'fields.json').read_text(encoding='utf-8'))['dependencies']}
    cases = {n: json.loads(files['toypacket/api_edits/%s.json' % n]) for n in
             ('dep_refused', 'dep_applied', 'dep_effects', 'dep_setting_refused', 'dep_setting_effect')}
    for n, c in cases.items():
        assert list(sc.validation_errors(schemas, registry, 'api_edit_case.schema.json', c)) == [], n
    assert {t for c in cases.values() for t in c['covers']} >= {'dependency-refused', 'dependency-applied', 'dependency-effects'}
    # a refusal: one finding of the code field-not-editable on the locked dwell of channel 2 (AM), nothing else
    refused = cases['dep_refused']
    assert rules['tp.dep_dwell']['condition'] == {'field': 'tp.channel.mode', 'op': 'ne', 'value': 'AM'}
    (finding,) = refused['outcome']['findings']
    assert (finding['code'], finding['severity'], finding['region']) == ('field-not-editable', 'error', 'tp_image.channels')
    # the channels table starts at 72 (header and the directory of five tables); channel 2 is the third 16-byte record, the dwell is
    # at byte 14
    assert finding['offset'] == 72 + 2 * 16 + 14
    assert cases['dep_setting_refused']['outcome']['findings'][0]['region'] == 'tp_image.settings'
    # an applied edit of the condition and the dependent field together reports no side effect
    assert cases['dep_applied']['outcome']['effects'] == []
    # the side effects are the ones of the rule `tp.dep_mode` for a change to AM: power set, dwell reset to the default
    effects = rules['tp.dep_mode']['effects']
    assert [(e['target'], 'reset' if e.get('reset') else 'set') for e in effects] == [
        ('tp.channel.power', 'set'), ('tp.channel.dwell', 'reset')]
    got = cases['dep_effects']['outcome']['effects']
    assert [(e['target'], e['action'], e['cause']) for e in got] == [('power', 'set', 'mode'), ('dwell_ms', 'reset', 'mode')]
    assert got[0]['new'] == effects[0]['set'] and got[1]['new'] == 0
    language = rules['tp.dep_language']['effects'][0]
    assert cases['dep_setting_effect']['outcome']['effects'] == [
        {'target': 'volume', 'action': 'set', 'old': 11, 'new': language['set'], 'cause': 'language'}]
    # the UI case: the volume is locked before, the language change fires the effect, the volume is set
    ui = json.loads(files['toypacket/ui_e2e/dependency_rules.json'])
    assert list(sc.validation_errors(schemas, registry, 'ui_e2e_case.schema.json', ui)) == []
    assert ui['dependencies']['disabled_before'] == ['volume'] and ui['dependencies']['disabled_after'] == []
    assert ui['dependencies']['effects_shown'] == [{'target': 'volume', 'action': 'set', 'cause': 'language'}]
    assert 'toypacket/ui_e2e/' + ui['outcome']['image'] in files and 'toypacket/ui_e2e/' + ui['outcome']['document'] in files


# ---------------------------------------------------------------------------------------- the fixed padded read (0.3.18)

def _fixed_coverage(frame):
    """The coverages under which the checksum of a fixed padded frame verifies."""
    valid = struct.unpack('>H', frame[1:3])[0] + 3
    last = frame[-1]
    found = set()
    if sum(frame[:-1]) & 0xFF == last:
        found.add('padded')
    if sum(frame[:valid]) & 0xFF == last:
        found.add('unpadded')
    return found


def test_the_fixed_padded_constants_come_from_the_dictionary_of_the_pack():
    proto = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    framings = [f for f in proto['framings'] if f['kind'] == 'fixed_padded']
    assert [f['key'] for f in framings] == ['packet_answer_fixed_padded', 'packet_request_fixed_padded']
    assert tp.FIXED == framings[0] and tp.request_framing() == framings[1]
    assert (tp.FIXED_SIZE, tp.FIXED_PAD) == (framings[0]['size'], bytes.fromhex(framings[0]['pad_byte']))
    assert tp.FIXED_PAD != b'\x00'
    steps = [s['key'] for s in proto['steps'] if s['framing'] == 'packet_answer_fixed_padded']
    assert steps == ['read_block_fixed']
    seq = {q['key']: q for q in proto['sequences']}['tp_read_fixed']
    assert seq['steps'] == ['enter', 'ident', 'read_block_fixed', 'leave']


def test_the_fixed_padded_read_has_frames_of_the_declared_size_in_both_variants(files):
    seqs = sequences(files)
    seq = seqs['read_fixed']
    assert seq['machine'] == 'read_fixed' and seq['outcome'] == {'done': {'image': 'proto/radio_normal.tpimg'}}
    frames = frames_of(seq)
    assert [struct.unpack('>H', f[3:5])[0] for f in frames] == [tp.ENTER, tp.IDENT, tp.READ, tp.READ, tp.READ, tp.LEAVE]
    assert [struct.unpack('>HH', f[7:11]) for f in frames[2:5]] == [(0, 64), (64, 64), (128, 44)]
    big = [bytes.fromhex(e['recv']) for e in seq['events'] if 'recv' in e and len(e['recv']) // 2 == tp.FIXED_SIZE]
    assert len(big) == 3
    assert [_fixed_coverage(f) for f in big] == [{'padded'}, {'unpadded'}, {'padded'}]
    # the same requests as the whole-image read
    assert frames[2:5] == frames_of(seqs['read_image'])[2:5]


def test_the_fixed_padded_error_sequence_fails_with_checksum_at_the_bad_block(files):
    seq = sequences(files)['error_fixed_checksum']
    assert seq['outcome'] == {'failed': {'reason': 'checksum', 'step': 'read_block_fixed', 'address': 64, 'key': None}}
    big = [bytes.fromhex(e['recv']) for e in seq['events'] if 'recv' in e and len(e['recv']) // 2 == tp.FIXED_SIZE]
    assert [_fixed_coverage(f) for f in big] == [{'padded'}, set()]
    assert len(frames_of(seq)) == 4


def test_the_diagnostic_and_record_scenarios_hold_the_declared_frames_and_blobs(files):
    import jsonschema
    schema = json.loads((tp.ROOT / 'spec' / 'schema' / 'transcript.schema.json').read_text(encoding='utf-8'))
    for region in (1, 2):
        doc = json.loads(files['toypacket/diagnostic/region_%d/01-diagnostic.json' % region])
        jsonschema.validate(doc, schema)
        blob = files['toypacket/diagnostic/region_%d.bin' % region]
        assert blob == tp.diagnostic_blob(region) and doc['driver']['blob'].endswith('region_%d.bin' % region)
        chunks = [e for e in doc['events'] if 'send' in e and bytes.fromhex(e['send'])[3:5] == bytes([0x54, 0x03])]
        assert len(chunks) == -(-len(blob) // tp.DIAG_CHUNK)
    for name in ('size_over_max', 'size_zero'):
        events = json.loads(files['toypacket/diagnostic/%s/01-diagnostic.json' % name])['events']
        assert len([e for e in events if 'send' in e]) == 2      # the enter and the size query only
    undeclared = json.loads(files['toypacket/diagnostic/undeclared_region/01-diagnostic.json'])
    assert undeclared['events'] == [] and undeclared['driver']['expect'] == 'read-not-declared'
    ok = json.loads(files['toypacket/record/record_1_0/01-record.json'])
    assert len(ok['events']) == 2 and ok['driver']['record'] in ok['events'][1]['recv']
    for name in ('undeclared_id', 'undeclared_sub'):
        doc = json.loads(files['toypacket/record/%s/01-record.json' % name])
        assert doc['events'] == [] and doc['driver']['expect'] == 'read-not-declared'


# ---- the device-info scenarios (schema 0.3.21, P47)

def device_info_docs(files, scenario):
    base = 'toypacket/device_info/%s/' % scenario
    return {p[len(base):]: json.loads(d) for p, d in files.items() if p.startswith(base)}


def test_the_device_info_scenarios_are_three_sessions_with_their_expected_output(files):
    ok = device_info_docs(files, 'ok')
    assert sorted(ok) == ['01-record.json', '02-record.json', '03-record.json', 'expected.json',
                          'redacted/01-record.json', 'redacted/02-record.json', 'redacted/03-record.json']
    decl = tp.device_info_decl()
    assert [(d['driver']['id'], d['driver']['sub']) for d in
            (ok['01-record.json'], ok['02-record.json'], ok['03-record.json'])] == tp.device_info_records()
    for n in ('01', '02', '03'):
        events = ok['%s-record.json' % n]['events']
        assert len(events) == 2 and 'send' in events[0] and 'recv' in events[1]
    exp = ok['expected.json']
    names = [e['name'] for e in decl['entries']]
    private = [e['name'] for e in decl['entries'] if e.get('private')]
    assert len(private) == 2
    assert [e['name'] for e in exp['with_private']['entries']] == names
    assert exp['with_private']['left_out'] == []
    assert [e['name'] for e in exp['without_private']['entries']] == [n for n in names if n not in private]
    assert exp['without_private']['left_out'] == private
    assert [e['name'] for e in exp['with_private']['entries'] if e['private']] == private
    assert {e['type'] for e in exp['with_private']['entries']} == {'text', 'uint', 'bytes'}
    values = {e['name']: e['value'] for e in exp['with_private']['entries']}
    assert values['info.model_name'] == 'TPDEVICE' and values['info.revision'] == 258
    assert values['info.serial'] == 'SN4711' and values['info.owner'] == 'Mx Owl' and values['info.label'] == 'Toy'
    assert values['info.build'] == 0x00010203 and values['info.tag'] == 'a1b2c3d4'
    assert 'SN4711' not in json.dumps(exp['without_private']) and 'Mx Owl' not in json.dumps(exp['without_private'])


def test_the_expected_redacted_transcripts_hold_the_placeholder_at_exactly_the_private_spans(files):
    ok = device_info_docs(files, 'ok')
    decl = tp.device_info_decl()
    spans = {(e['id'], e['sub']): [] for e in decl['entries']}
    for e in decl['entries']:
        if e.get('private'):
            spans[(e['id'], e['sub'])].append((e['name'], decl['answer_offset'] + e['offset'], e['length']))
    for n, key in zip(('01', '02', '03'), tp.device_info_records()):
        plain = bytes.fromhex(ok['%s-record.json' % n]['events'][1]['recv'])
        red = ok['redacted/%s-record.json' % n]
        got = bytes.fromhex(red['events'][1]['recv'])
        assert red['events'][0] == ok['%s-record.json' % n]['events'][0]
        inside = {i for _, off, ln in spans[key] for i in range(off, off + ln)}
        assert len(got) == len(plain)
        for i, (a, b) in enumerate(zip(plain, got)):
            assert b == (tp.PLACEHOLDER if i in inside else a)
        want = [{'key': name, 'kind': 'private', 'event': 1, 'offset': off, 'size': ln} for name, off, ln in spans[key]]
        assert red.get('redactions', []) == want
    assert 'SN4711'.encode().hex() not in json.dumps(ok['redacted/01-record.json'])
    assert 'Mx Owl'.encode('utf-16-le').hex() not in json.dumps(ok['redacted/02-record.json'])


def test_the_short_answer_scenario_cuts_the_first_record_and_names_the_entry(files):
    s = device_info_docs(files, 'short_answer')
    assert s['expected.json']['error_contains'] == 'info.revision'
    first = bytes.fromhex(s['01-record.json']['events'][1]['recv'])
    full = bytes.fromhex(device_info_docs(files, 'ok')['01-record.json']['events'][1]['recv'])
    assert len(first) < len(full)
    decl = tp.device_info_decl()
    revision = [e for e in decl['entries'] if e['name'] == 'info.revision'][0]
    assert len(first) - decl['answer_offset'] - 1 < revision['offset'] + revision['length']


def test_the_device_info_declaration_is_made_up_and_marked_as_a_guess():
    decl = tp.device_info_decl()
    assert decl['evidence'] == '?' and all(e['evidence'] == '?' for e in decl['entries'])
    assert {e['type'] for e in decl['entries']} == {'text', 'uint', 'bytes'}
    assert {e['encoding'] for e in decl['entries'] if e['type'] == 'text'} == {'ascii', 'utf16le'}
    assert len({(e['id'], e['sub']) for e in decl['entries'] if e.get('private')}) == 2


# ---- the leave after a failure (ADR 0033, WP14)
LEAVE_SCENARIOS = {
    # name: (expected code, expected leave record)
    'enter_refused': ('machine-failed', None),
    'leave_unanswered': ('machine-failed', 'unanswered'),
    'password_request': ('machine-failed', 'answered'),
    'read_disconnect': ('machine-failed', 'unsent'),
    'read_error': ('machine-failed', 'answered'),
    'read_interrupt': ('interrupted', 'answered'),
    'verify_disconnect': ('machine-failed', 'unsent'),
    'verify_error': ('machine-failed', 'answered'),
    # the read-back of a sent write runs in full (no interruptible write skips it); the run ends with interrupted after it
    'verify_interrupt': ('interrupted', None),
    'write_disconnect': ('write-disconnected', 'unsent'),
    'write_error': ('machine-failed', 'answered'),
    'write_interrupt': ('interrupted', 'answered'),
}


def leave_scenario(files, name):
    prefix = 'toypacket/leave/%s/' % name
    return [(k[len(prefix):], json.loads(v)) for k, v in sorted(files.items()) if k.startswith(prefix)]


def test_the_leave_scenarios_name_their_session_failure_code_and_leave_record(files):
    names = sorted({k.split('/')[2] for k in files if k.startswith('toypacket/leave/')})
    assert names == sorted(LEAVE_SCENARIOS)
    for name, (code, leave) in LEAVE_SCENARIOS.items():
        docs = leave_scenario(files, name)
        for i, (file, doc) in enumerate(docs, 1):
            d = doc['driver']
            assert file.startswith('%02d-' % i) and d['scenario'] == name
            assert (d['expect'], d['leave']) == (code, leave), name
            assert d['kind'] in ('read', 'verify', 'write') and d['run'] in ('read', 'write')
            assert d['failure'] in ('error', 'interrupt', 'disconnect', 'password', 'refusal')
            assert (d['failure'] == 'interrupt') == (d['interrupt_ask'] is not None)
    for kind in ('read', 'verify', 'write'):
        for failure in ('error', 'interrupt', 'disconnect'):
            assert leave_scenario(files, '%s_%s' % (kind, failure))[0][1]['driver']['kind'] == kind


def test_the_leave_frame_is_the_last_frame_sent_in_every_scenario_that_entered_the_mode(files):
    leave = tp.message(tp.LEAVE, tp.NORMAL).hex()
    for name, (code, record) in LEAVE_SCENARIOS.items():
        failing = leave_scenario(files, name)[-1][1]
        sent = sends(failing)
        if name == 'verify_interrupt':
            # a complete read-back session: enter, ident, every block, and the leave frame once at its normal end
            assert sent[-1] == leave and sent.count(leave) == 1, name
            assert len(sent) == 2 + tp.BACKUP_BLOCKS + 1, name
        elif record in ('answered', 'unanswered'):
            assert sent[-1] == leave, name
            assert sent.count(leave) == 1, name
        else:
            # unsent: the link refuses the frame after the disconnect; no leave is recorded. Refused enter: no leave.
            assert leave not in sent, name
        if record == 'unsent':
            assert failing['events'][-1] == {'disconnect': True}


def test_a_leave_the_radio_answers_has_a_recv_and_one_it_does_not_ends_with_the_leave_timeout(files):
    answered = leave_scenario(files, 'read_error')[0][1]['events']
    assert 'recv' in answered[-1] and answered[-2]['send'] == tp.message(tp.LEAVE, tp.NORMAL).hex()
    cold = leave_scenario(files, 'leave_unanswered')[0][1]['events']
    assert cold[-2]['send'] == tp.message(tp.LEAVE, tp.NORMAL).hex()
    assert cold[-1]['tick'] > cold[-2 - 1].get('at', 0) + tp.STEP_TIMEOUT['leave']


def test_the_password_request_scenario_sends_the_enter_frame_then_the_leave_only(files):
    (_, doc), = leave_scenario(files, 'password_request')
    assert sends(doc) == [tp.enter_request().hex(), tp.message(tp.LEAVE, tp.NORMAL).hex()]
    asked = bytes.fromhex(doc['events'][1]['recv'])
    assert asked[6] == tp.STATUS_PASSWORD and doc['driver']['asks_password'] is True
    (_, refused), = leave_scenario(files, 'enter_refused')
    assert sends(refused) == [tp.enter_request().hex()] and refused['driver']['leave'] is None


def test_an_interrupt_is_asked_at_the_progress_step_of_the_session_it_names(files):
    # asks: every block read of the backup (3), then the write session's own backup read (3), then its stream blocks
    stream = len(tp.stream_blocks(tp.compress(tp.radio_images()[1])))
    assert leave_scenario(files, 'read_interrupt')[0][1]['driver']['interrupt_ask'] == 1
    assert leave_scenario(files, 'write_interrupt')[0][1]['driver']['interrupt_ask'] == 2 * tp.BACKUP_BLOCKS + 1
    assert leave_scenario(files, 'verify_interrupt')[0][1]['driver']['interrupt_ask'] == (
        2 * tp.BACKUP_BLOCKS + stream + 1)
    # an interrupted write leaves the radio's image as it was: the announced stream is cut short
    docs = leave_scenario(files, 'write_interrupt')
    writes = [e for e in docs[-1][1]['events'] if 'send' in e and bytes.fromhex(e['send'])[3:5] == tp.WRITE.to_bytes(2, 'big')]
    assert len(writes) == 1 < stream
    assert 'read-back' not in [d['driver']['session'] for _, d in docs]
    # the interrupted verify shows a complete read-back session
    verify = leave_scenario(files, 'verify_interrupt')
    assert [d['driver']['session'] for _, d in verify] == ['backup', 'write', 'read-back']
    assert verify[-1][1]['events'] == tp.d_read(tp.radio_images()[1]).events


def test_the_leave_files_are_in_the_manifest_and_generation_is_byte_identical(files):
    manifest = json.loads((ROOT / 'conformance' / 'MANIFEST.json').read_text(encoding='utf-8'))['files']
    committed = [k for k in files if k.startswith('toypacket/leave/')]
    assert committed
    for k in committed:
        assert k in manifest and tp.sha(files[k]) == manifest[k]['sha256']
    assert tp.leave_files() == tp.leave_files()
    assert {k: v for k, v in files.items() if k.startswith('toypacket/leave/')} == tp.leave_files()


# ---- the credential frame class and the unlock scenarios (schema 0.3.33, P60)

def test_the_gate_corpus_decides_credential_frames_with_and_without_the_marker_on_both_paths(files):
    corpus = json.loads(files['toypacket/gate/corpus.json'])
    marked = {c['name'] for c in corpus['configs'] if c.get('secret_marker')}
    assert marked == {'read_secret', 'write_secret'}
    by_frame = {}
    for case in corpus['cases']:
        by_frame.setdefault(case['frame'], {})[case['config']] = case['twin']
    good, relock = tp.unlock_frame().hex(), tp.relock_frame().hex()
    for frame, entry in ((good, 'cr_unlock'), (relock, 'cr_relock')):
        for config, twin in by_frame[frame].items():
            if config in marked:
                assert (twin['decision'], twin['entry']) == ('admit', entry), config
            else:
                assert (twin['decision'], twin['refusal']) == ('refuse', 'not_admitted'), config
    # a wrong checksum, another layout and the set-secret frame are never admitted, marked or not
    bad = [f[:-1] + bytes([f[-1] ^ 1]) for f in (tp.unlock_frame(), tp.relock_frame())] + [tp.unlock_frame(sync=0xB2),
           tp.relock_frame(sync=0xB1), tp.setsecret_frame(), tp.setsecret_frame(sync=0xB1)]
    for frame in bad:
        assert frame.hex() in by_frame
        assert all(t['decision'] == 'refuse' for t in by_frame[frame.hex()].values()), frame.hex()
    assert {c['path'] for c in corpus['configs'] if c['name'] in marked} == {'read', 'write'}


def test_the_marked_configurations_decide_every_ordinary_frame_as_the_unmarked_ones(files):
    corpus = json.loads(files['toypacket/gate/corpus.json'])
    by_frame = {}
    for case in corpus['cases']:
        by_frame.setdefault(case['frame'], {})[case['config']] = case['twin']
    credential = {tp.unlock_frame(p).hex() for p in (b'ab  ', b'wxyz', b'    ')} | {tp.relock_frame().hex()}
    for frame, configs in by_frame.items():
        if frame not in credential:
            assert configs['read_secret'] == configs['read']
            assert configs['write_secret'] == configs['write']


def test_the_unlock_scenarios_are_generated_listed_and_byte_identical(files):
    manifest = json.loads((ROOT / 'conformance' / 'MANIFEST.json').read_text(encoding='utf-8'))['files']
    found = {k: v for k, v in files.items() if k.startswith('toypacket/unlock/')}
    assert found == tp.unlock_files()
    assert all(k in manifest and tp.sha(v) == manifest[k]['sha256'] for k, v in found.items())
    names = sorted({k.split('/')[2] for k in found if k.endswith('.json')})
    assert names == ['relock_refused', 'unlock_accepted', 'unlock_refused', 'unlock_silent']
    frames = {n: [bytes.fromhex(e['send']) for e in json.loads(files['toypacket/unlock/%s/01-read.json' % n])['events']
                  if 'send' in e] for n in names}
    unlock = tp.unlock_frame(b'ok  ')
    for n in names:
        assert frames[n][0] == unlock and frames[n].count(unlock) == 1
    assert len(frames['unlock_refused']) == len(frames['unlock_silent']) == 1
    for n in ('unlock_accepted', 'relock_refused'):
        assert frames[n][-2:] == [tp.relock_frame(), tp.message(tp.LEAVE, tp.NORMAL)]
        assert frames[n].count(tp.relock_frame()) == 1
    for n in names:
        doc = json.loads(files['toypacket/unlock/%s/01-read.json' % n])
        assert doc['driver']['image'] == 'toypacket/unlock/radio_locked.tpimg' and doc['driver']['secret'] == 'ok'
    assert files['toypacket/unlock/radio_locked.tpimg'][8:16] == b'LK-1.0  '


# ---- the operator value scenarios (schema 0.3.27, P52)

def test_the_operator_value_write_sends_the_stamp_frame_after_the_last_stream_block(files):
    docs = driver_scenario(files, 'operator_value_write')
    assert [d['driver']['session'] for _, d in docs] == ['backup', 'write', 'read-back']
    drv = docs[0][1]['driver']
    assert drv['expect'] == 'ok' and drv['operator_values'] == {'tp_unit_id': '1234'}
    assert drv['image'] == 'toypacket/operator_value/radio_id_edit.tpimg'
    sent = [bytes.fromhex(e['send']) for e in docs[1][1]['events'] if 'send' in e]
    stamp = tp.message(tp.STAMP, tp.NORMAL, 1234)
    assert sent.count(stamp) == 1
    assert sent[sent.index(stamp) + 1] == tp.message(tp.LEAVE, tp.NORMAL)
    assert sent[sent.index(stamp) - 1][3:5] == tp.WRITE.to_bytes(2, 'big')
    normal, edited = tp.operator_images()
    assert files['toypacket/operator_value/radio_id_normal.tpimg'] == normal
    assert files['toypacket/operator_value/radio_id_edit.tpimg'] == edited
    assert normal[8:16] == b'ID-1.0  ' and normal[4:8] == b'TP1A'


def test_the_two_operator_value_refusals_end_before_any_session_opens(files):
    for name, expect, values in (('operator_value_missing', 'operator-value-missing', {}),
                                 ('operator_value_out_of_range', 'operator-value-invalid', {'tp_unit_id': '10000'})):
        docs = driver_scenario(files, name)
        assert len(docs) == 1
        doc = docs[0][1]
        assert doc['events'] == []
        assert doc['driver']['expect'] == expect and doc['driver']['operator_values'] == values
        assert doc['driver']['image'] is None and doc['driver']['write_image'] == 'toypacket/operator_value/radio_id_edit.tpimg'
        assert doc['driver']['corrupt_at'] is None


def test_the_stamp_frame_is_admitted_inside_the_declared_range_only(files):
    corpus = json.loads(files['toypacket/gate/corpus.json'])
    stamps = {}
    for case in corpus['cases']:
        frame = bytes.fromhex(case['frame'])
        if case['class'] == 'boundary' and len(frame) == 12 and frame[3:5] == tp.STAMP.to_bytes(2, 'big'):
            unit = int.from_bytes(frame[7:9], 'big')
            if case['config'] == 'write_narrow':
                stamps[unit] = case['twin']['decision']
    assert stamps == {0: 'refuse', 1: 'admit', 1234: 'admit', 9999: 'admit', 10000: 'refuse', 65535: 'refuse'}


def test_the_interrupted_identify_is_generated_listed_and_byte_identical(files):
    name = 'toypacket/identify/interrupted/01-identify.json'
    doc = json.loads(files[name])
    assert doc['driver']['expect'] == 'interrupted' and doc['driver']['interrupt_ask'] == 1
    assert doc['events'] == tp.d_identify(tp.radio_images()[0]).events
    manifest = json.loads((ROOT / 'conformance' / 'MANIFEST.json').read_text(encoding='utf-8'))['files']
    assert tp.sha(files[name]) == manifest[name]['sha256']
    assert tp.identify_files() == tp.identify_files() and files[name] == tp.identify_files()[name]


# ---- the made-up Bluetooth model (schema 0.3.28, ADR 0037)

def test_the_ble_transcripts_cut_every_message_at_the_mtu_minus_3_and_hold_events_between_messages(files):
    names = ['record_1_0', 'files_export_0']
    slice_len = tp.BLE_MTU - 3
    declared = {e['id']: e for e in json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json')
                                                .read_text(encoding='utf-8'))['events']}
    assert set(declared) == set(tp.BLE_EVENTS)
    for name in names:
        gatt = json.loads(files['toypacket/ble/%s/01-gatt.json' % name])
        stream = json.loads(files['toypacket/ble/%s/01-stream.json' % name])
        assert gatt['kind'] == 'packet' and stream['kind'] == 'stream'
        assert all(len(bytes.fromhex(e.get('send') or e['recv'])) <= slice_len for e in gatt['events'])
        # the packets joined per direction are the stream's messages
        def joined(doc, key):
            return b''.join(bytes.fromhex(e[key]) for e in doc['events'] if key in e)
        assert joined(gatt, 'send') == joined(stream, 'send') and joined(gatt, 'recv') == joined(stream, 'recv')
        assert len([e for e in gatt['events'] if 'recv' in e]) > len([e for e in stream['events'] if 'recv' in e])
        times = [e['at'] for e in gatt['events'] if 'recv' in e]
        assert times == sorted(times) and len(set(times)) == len(times)
        # every event is a frame of the declared kind: the command word at offset 3
        listed = gatt['driver']['events']
        assert len(listed) == 2 and {e['id'] for e in listed} == set(declared)
        for e in listed:
            frame = bytes.fromhex(e['frame'])
            want = bytes.fromhex(declared[e['id']]['bytes'])
            assert frame[3:3 + len(want)] == want and frame in joined(stream, 'recv')
    assert any(len(bytes.fromhex(e['send'])) > slice_len for e in
               json.loads(files['toypacket/ble/files_export_0/01-stream.json'])['events'] if 'send' in e)
    gatt = json.loads(files['toypacket/ble/files_export_0/01-gatt.json'])
    assert sum(1 for e in gatt['events'] if 'send' in e) > sum(
        1 for e in json.loads(files['toypacket/ble/files_export_0/01-stream.json'])['events'] if 'send' in e)


def test_the_ble_run_scenarios_list_their_events_and_are_in_the_manifest(files):
    manifest = json.loads((ROOT / 'conformance' / 'MANIFEST.json').read_text(encoding='utf-8'))['files']
    fixtures = tp.ble_run_fixtures()
    assert fixtures == tp.ble_run_fixtures()
    assert {k.split('/')[0] for k in fixtures} == {'identify_events', 'read_events', 'read_events_failed',
                                                   'write_events'}
    for key, doc in fixtures.items():
        name = 'toypacket/ble/' + key
        assert tp.sha(files[name]) == manifest[name]['sha256']
        received = b''.join(bytes.fromhex(e['recv']) for e in doc['events'] if 'recv' in e)
        for event in doc['driver']['events']:
            assert bytes.fromhex(event['hex']) in received and event['session'] == doc['driver']['session']
        if key.endswith('-gatt.json'):
            stream = fixtures[key[:-len('gatt.json')] + 'stream.json']
            assert [e['hex'] for e in stream['driver']['events']] == [e['hex'] for e in doc['driver']['events']]
    failed = fixtures['read_events_failed/01-read-gatt.json']
    assert failed['events'][-1] == {'disconnect': True} and len(failed['driver']['events']) == 1
    assert not fixtures['write_events/02-write-gatt.json']['driver']['events']


def test_the_toypacket_protocol_declares_schema_1_2_0_with_a_ble_link():
    doc = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    assert doc['schema_version'] == '1.2.0'
    assert doc['ble']['min_mtu'] == 23 and doc['ble']['write_kind'] == 'without_response'


def test_the_ble_driver_scenarios_are_packet_transcripts_cut_at_the_mtu_and_listed_in_the_manifest(files):
    manifest = json.loads((ROOT / 'conformance' / 'MANIFEST.json').read_text(encoding='utf-8'))['files']
    fixtures = tp.ble_driver_fixtures()
    assert fixtures == tp.ble_driver_fixtures()
    assert {k.split('/')[0] for k in fixtures} == {
        'identify', 'read', 'success', 'reconnect_then_read_back', 'firmware_mismatch', 'maintenance_identity',
        'disconnect_during_write', 'read_back_mismatch'}
    usb = tp.driver_fixtures()
    for key, doc in fixtures.items():
        name = 'toypacket/ble_driver/' + key
        assert (tp.sha(files[name]), len(files[name])) == (manifest[name]['sha256'], manifest[name]['size'])
        meta = doc['driver']
        assert doc['kind'] == 'packet' and meta['mtu'] == 23 and key.startswith(meta['scenario'] + '/')
        assert meta['session'] and meta['path'] in ('read', 'write') and meta['expect']
        for e in doc['events']:
            for kind in ('send', 'recv'):
                assert len(bytes.fromhex(e.get(kind, ''))) <= 20, name
        # the same bytes as the USB session of the same name
        if key in usb:
            for kind in ('send', 'recv'):
                assert (''.join(e.get(kind, '') for e in doc['events'])
                        == ''.join(e.get(kind, '') for e in usb[key]['events'])), name
    assert sorted(k for k in fixtures if k.startswith('reconnect'))[2:4] == [
        'reconnect_then_read_back/03-reopen.json', 'reconnect_then_read_back/04-reopen.json']
    assert not any(k.startswith('read/') for k in usb)


def restore_scenarios(files):
    """-> {scenario: [(session, transcript)] in file order} of the packet restore scenarios."""
    found = {}
    for name in sorted(files):
        if name.startswith('toypacket/restore/') and name.endswith('.json'):
            _, _, scenario, session = name.split('/')
            doc = json.loads(files[name])
            assert doc['driver']['scenario'] == scenario
            assert doc['driver']['input'] in files
            found.setdefault(scenario, []).append((session[:-len('.json')], doc))
    return found


def test_the_restore_scenarios_hold_their_sessions_in_order(files):
    found = restore_scenarios(files)
    assert sorted(found) == ['full', 'live_set_failed', 'other_model', 'restart_timeout', 'stamped',
                             'undeclared_model', 'write_failed']
    write = ['backup', 'write', 'read-back']
    probes = ['restart-probe'] * 3
    live = ['live-backup', 'live-get', 'live-set', 'live-read-back']
    for scenario, sessions in (('full', write + probes + live), ('stamped', write + probes + live),
                               ('restart_timeout', write + ['restart-probe'] * 6),
                               ('other_model', write + ['restart-probe'] * 2), ('write_failed', write),
                               ('live_set_failed', write + ['restart-probe'] + live[:3])):
        assert [name for name, _ in found[scenario]] == ['%02d-%s' % (i, s) for i, s in enumerate(sessions, 1)]
        assert [doc['driver']['session'] for _, doc in found[scenario]] == sessions
    assert [name for name, _ in found['undeclared_model']] == ['scenario']
    assert 'events' not in found['undeclared_model'][0][1]


def test_a_failed_restore_probe_open_is_a_disconnect_only(files):
    full = restore_scenarios(files)['full']
    probes = [doc['events'] for name, doc in full if name.endswith('restart-probe')]
    assert probes[0] == probes[1] == [{'disconnect': True}]
    assert probes[2][0] != {'disconnect': True}


def test_the_restore_set_frames_follow_the_declared_item_order(files):
    full = restore_scenarios(files)['full']
    sends = [e['send'] for name, doc in full if name.endswith('live-set') for e in doc['events'] if 'send' in e]
    tone, gain = tp.live_set_request('tone', 5).hex(), tp.live_set_request('gain', 12).hex()
    assert sends.index(tone) < sends.index(gain)
    assert full[0][1]['driver']['items'] == [['gain', 12], ['tone', 5]]


def test_only_the_stamped_restore_write_session_sends_the_stamp_frame(files):
    stamp = tp.message(tp.STAMP, tp.NORMAL, tp.OPERATOR_UNIT).hex()
    sent_in = [name for name, doc in restore_scenarios(files)['stamped']
               if any(e.get('send') == stamp for e in doc['events'])]
    assert sent_in == ['02-write']


def test_the_live_scenarios_have_one_transcript_per_session(files):
    found = {}
    for name, data in files.items():
        if name.startswith('toypacket/live/'):
            _, _, scenario, session = name.split('/')
            doc = json.loads(data)
            assert doc['driver']['scenario'] == scenario
            assert session.endswith('-%s.json' % doc['driver']['session'])
            found.setdefault(scenario, []).append((session[:-5], doc))
    ordered = {k: [s for s, _ in sorted(v)] for k, v in found.items()}
    assert ordered == {
        'get': ['01-live-get'],
        'set': ['01-backup', '02-live-get', '03-live-set', '04-live-read-back'],
        'gate_refused': ['01-live-set'],
        'write_disconnected': ['01-backup', '02-live-get', '03-live-set'],
        'machine_failed': ['01-backup', '02-live-get', '03-live-set'],
        'readback_mismatch': ['01-backup', '02-live-get', '03-live-set', '04-live-read-back'],
        'identity_mismatch': ['01-backup'],
    }
    assert found['gate_refused'][0][1]['events'] == []


def test_the_gate_corpus_holds_the_live_frames_on_their_paths(files):
    cases = json.loads(files['toypacket/gate/corpus.json'])['cases']

    def decisions(frame):
        return {c['config']: c['twin']['decision'] for c in cases if c['frame'] == frame.hex()}

    get = decisions(tp.live_get_request('gain'))
    assert (get['read'], get['write_narrow']) == ('admit', 'admit')
    setting = decisions(tp.live_set_request('gain', 12))
    # TP1C (config write_target) is no target of the set rule
    assert (setting['read'], setting['write_narrow'], setting['write_target']) == ('refuse', 'admit', 'refuse')


def test_the_team_image_holds_a_bitmap_of_members_and_the_lead():
    item = {'name': 'Red', 'members': [0, 1, 3], 'lead': 1}
    assert tp.tagged_record_bytes('teams', item) == b'Red \x0b\x01'
    files = tp.team_api_cases()
    assert files['toypacket/api_edits/team_mark_delete.tpimg'] == tp.image_bytes(
        tp.team_image(['Ma1', 'Ma2', 'Ma3'], [('Red', (0, 2), 0), ('Blue', (1,), 255)]))
    assert b'dangling-reference' in files['toypacket/api_edits/team_lead_refused.json']
