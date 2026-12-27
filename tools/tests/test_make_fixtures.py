"""Unit tier for tools/make_fixtures.py (data-free: the fixtures are made up and generated in memory)."""
import hashlib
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
    assert len(names) == 10
    for p in names:
        stem = p.rsplit('.', 1)[0]
        for ext in ('plain', 'lossless', 'secrets', 'detect', 'findings'):
            assert '%s.%s.json' % (stem, ext) in files, (p, ext)
    mutants = [p for p in files if p.startswith('toyclone/check/') and not p.endswith('.json')]
    assert len(mutants) >= 15
    for p in mutants:
        assert p.rsplit('.', 1)[0] + '.findings.json' in files


def test_image_sizes_and_magic(files):
    a = files['toyclone/files/image_a_basic.tcimg']
    b = files['toyclone/files/image_b_basic.tcimg']
    assert (len(a), len(b)) == (1734, 3334) == (mf.layout_geometry('a')['size'], mf.layout_geometry('b')['size'])
    assert a[:8] == b'TCIMTC1A' and b[:8] == b'TCIMTC1B'
    c = files['toyclone/files/container_a.tcx']
    assert c[:4] == b'TOYC' and len(c) == 20 + 8 + 160 + 24 + 1734 + 2
    assert struct.unpack('<H', c[-2:])[0] == sum(c[:-2]) & 0xFFFF


def test_the_container_info_holds_the_load_length_the_save_count_and_the_state(files):
    for name, load, save, state in (('container_a', 1734, 7, 1), ('container_b', 3334, 258, 2)):
        c = files['toyclone/files/%s.tcx' % name]
        assert struct.unpack('<HHB', c[20:25]) == (load, save, state) and c[25:28] == bytes(3)
        assert load == len(c) - 20 - 8 - 160 - 24 - 2
    bad = files['toyclone/check/load_length_wrong.tcx']
    assert struct.unpack('<H', bad[20:22])[0] == 9999
    assert struct.unpack('<H', bad[-2:])[0] == sum(bad[:-2]) & 0xFFFF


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
    # the plain sidecar lists only the live slots (R5.3); the lossless one holds every slot and the liveness list
    plain = json.loads(files['toyclone/files/image_a_basic.plain.json'])
    assert [e['index'] for e in plain['channels']] == [0, 1, 2, 3, 4, 5, 9, 40] and 'used' not in plain['slots']
    assert 'file' not in plain['source']
    doc = json.loads(files['toyclone/files/image_a_basic.lossless.json'])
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
    assert zlib.decompress(mf.binascii.a2b_base64(blob['b64z'])) == mf.blob_pattern(160)
    assert 'unknown_hex' not in blob and blob['offset'] == 28 and doc['container']['version'] == 1
    assert [e['offset'] for e in doc['unknown_hex']] == sorted(e['offset'] for e in doc['unknown_hex'])


def test_the_banner_text_is_the_crc32_of_the_range_and_the_declared_suffix(files):
    banners = {p: d for p, d in files.items() if p.startswith('toyclone/files/') and p.endswith('.tcb')}
    assert len(banners) >= 2
    seen = set()
    for p, data in banners.items():
        crc = zlib.crc32(data[12:] + mf.banner_suffix())
        assert data[:4] == b'TCBN' and data[4:12] == ('%08X' % crc).encode('ascii'), p
        trim, hold = struct.unpack('<bB', data[12:14])
        plain = json.loads(files[p.replace('.tcb', '.plain.json')])['banner']
        assert plain['trim'] == trim / 2 and plain['hold'] == ('off' if hold == 0 else hold * 10), p
        seen.add((trim < 0 and trim % 2 != 0, trim > 0 and trim % 2 == 0, hold == 0, hold != 0))
    assert any(a for a, _, _, _ in seen) and any(b for _, b, _, _ in seen)
    assert any(c for _, _, c, _ in seen) and any(d for _, _, _, d in seen)
    found = json.loads(files['toyclone/check/bad_banner_crc.findings.json'])['findings']
    assert [(f['code'], f['offset'], f['region']) for f in found] == [('structure', 4, 'tc_banner.banner')]


def test_every_mutant_differs_from_its_base_and_names_its_findings(files):
    for p, data in files.items():
        if not p.startswith('toyclone/check/') or p.endswith('.json'):
            continue
        meta = json.loads(files[p.rsplit('.', 1)[0] + '.findings.json'])
        # only the canonical-form case has no finding: its difference is a note of the report (ADR 0050); the value
        # that means not set is stored without a finding (ADR 0052)
        assert meta['findings'] or p.endswith(('linked_note_padding_zero.tcl', 'unset_value_stored.tcimg')), p
        base = meta['base']
        ext = {'tc_container': '.tcx', 'tc_banner': '.tcb', 'tc_linked': '.tcl', 'tc_zones': '.tcz'}.get(meta['format'], '.tcimg')
        assert data != files['toyclone/files/' + base + ext], p
        offs = [f['offset'] for f in meta['findings']]
        assert offs == sorted(offs), p
        for f in meta['findings']:
            assert f['severity'] == mf.RULE_SEVERITY.get(f['rule'], mf.SEVERITY[f['code']])


def test_the_canonical_form_case_differs_from_its_base_only_in_the_note_padding(files):
    case = files['toyclone/check/linked_note_padding_zero.tcl']
    base = files['toyclone/files/linked_g.tcl']
    assert json.loads(files['toyclone/check/linked_note_padding_zero.findings.json'])['findings'] == []
    assert [i for i, (x, y) in enumerate(zip(case, base)) if x != y] == [34, 35]
    assert case[34:36] == b'\x00\x00' and base[34:36] == b'  '
    assert len(case) == len(base)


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


def test_the_verified_and_unverified_models_follow_the_version_dictionary(files):
    """P43: TC1E became verified (no finding), TC1C stays unverified; TC1F (unverified) has no file fixture."""
    version = json.loads((mf.ROOT / 'packs/toyclone/spec/version.json').read_text(encoding='utf-8'))
    listed = {m['code']: m['verified'] for m in version['models']}
    assert listed == {'TC1A': True, 'TC1B': True, 'TC1C': False, 'TC1D': True, 'TC1E': True, 'TC1F': False}
    for name, model in (('image_e_edit', 'TC1E'), ('image_b_unverified', 'TC1C')):
        d = json.loads(files['toyclone/files/%s.detect.json' % name])
        want = 'verified' if listed[model] else 'unverified'
        assert d['model_status'] == want, name
        f = json.loads(files['toyclone/files/%s.findings.json' % name])
        assert bool(f['findings']) == (not listed[model]), name


def test_the_unverified_driver_scenarios_carry_the_flag_only_where_it_writes(files):
    refused = json.loads(files['toyclone/driver/unverified_refused/01-backup.json'])['driver']
    allowed = json.loads(files['toyclone/driver/unverified_allowed/01-backup.json'])['driver']
    assert refused['expect'] == 'model-unverified' and 'allow_unverified' not in refused
    assert allowed['expect'] == 'ok' and allowed['allow_unverified'] is True
    assert refused['image'] == allowed['image'] == 'toyclone/restore/inputs/image_f_edit.tcimg'
    assert not any(p.startswith('toyclone/driver/unverified_refused/0') and p.endswith('-write.json') for p in files)
    for kind, key in (('live_set', 'live_set'), ('restore', 'restore')):
        refused = [p for p in files if p.startswith('toyclone/%s/unverified_refused/' % kind)]
        assert refused, kind
        for p in refused:
            doc = json.loads(files[p])[key]
            assert doc['expect'] == 'model-unverified' and doc['allow_unverified'] is False
        others = [p for p in files if p.startswith('toyclone/%s/' % kind) and p.endswith('.json')
                  and '/unverified_refused/' not in p and '/inputs/' not in p]
        for p in others:
            doc = json.loads(files[p]).get(key)
            if doc is not None:
                assert doc['allow_unverified'] is True, p


def test_the_unverified_model_has_its_warning(files):
    f = json.loads(files['toyclone/files/image_b_unverified.findings.json'])
    assert [(x['code'], x['offset']) for x in f['findings']] == [('unverified-model', 4)]
    d = json.loads(files['toyclone/files/image_b_unverified.detect.json'])
    assert d['model_status'] == 'unverified'


PROTO = 'toyclone/proto/'
FAILED_REASONS = {'timeout', 'nak', 'short-answer', 'checksum', 'disconnected', 'unexpected-answer', 'image-size'}


def proto_docs(files):
    return {p[len(PROTO):-len('.json')]: json.loads(files[p]) for p in files if p.startswith(PROTO)}


def test_the_recorded_protocol_sequences_are_all_there(files):
    docs = proto_docs(files)
    assert sorted(docs) == ['clone_read', 'clone_read_rate_change', 'clone_write', 'clone_write_all_blocks',
                            'error_checksum',
                            'error_disconnect', 'error_nak', 'error_rate_change_no_answer', 'error_short_answer',
                            'error_timeout', 'live_get', 'live_set', 'probe']
    for name, d in docs.items():
        assert d['name'] == name and d['machine'] in ('clone_read', 'clone_read_rate', 'clone_write', 'live_get',
                                                      'live_set', 'probe')
        assert d['events'] and ('done' in d['outcome']) != ('failed' in d['outcome'])


def test_every_error_sequence_names_a_documented_failed_reason(files):
    errors = {n: d for n, d in proto_docs(files).items() if n.startswith('error_')}
    assert len(errors) == 6
    reasons = set()
    for d in errors.values():
        f = d['outcome']['failed']
        assert f['reason'] in FAILED_REASONS and f['step'] and 'address' in f and 'key' in f
        reasons.add(f['reason'])
    assert reasons == {'timeout', 'nak', 'short-answer', 'checksum', 'disconnected'}


def test_the_clone_sequences_hold_the_fixture_images(files):
    docs = proto_docs(files)
    basic = files['toyclone/files/image_a_basic.tcimg']
    edit = files['toyclone/files/image_a_edit.tcimg']
    assert docs['clone_read']['outcome']['done']['image'] == 'files/image_a_basic.tcimg'
    assert docs['clone_write']['outcome']['save_backup'] == 'files/image_a_basic.tcimg'
    assert docs['clone_write']['inputs']['image'] == 'files/image_a_edit.tcimg'
    # the answers of the read blocks, put together, are the image
    got = b''
    for ev in docs['clone_read']['events'][2:]:
        if 'recv' in ev:
            got += bytes.fromhex(ev['recv'])
    stripped = b''
    pos = 0
    while pos < len(got):
        n = int.from_bytes(got[pos + 3:pos + 5], 'big')
        stripped += got[pos + 5:pos + 5 + n]
        pos += n + 6
    assert stripped == basic and len(basic) == len(edit) == 1734
    # a write frame carries the edited bytes: only the changed blocks, or every block with the all-blocks marker
    blocks = mf.p_blocks()
    changed = [(a, n) for a, n in blocks if basic[a:a + n] != edit[a:a + n]]
    assert 0 < len(changed) < len(blocks)
    for name, want in (('clone_write', changed), ('clone_write_all_blocks', blocks)):
        writes = [bytes.fromhex(e['send']) for e in docs[name]['events'] if 'send' in e and e['send'].startswith('57')]
        assert b''.join(w[5:-1] for w in writes) == b''.join(edit[a:a + n] for a, n in want)
        assert all(w[-1] == sum(w[:-1]) % 256 for w in writes)
    assert docs['clone_write_all_blocks']['inputs']['all_blocks'] is True
    assert 'all_blocks' not in docs['clone_write']['inputs']


def test_the_live_sequences_use_the_cr_terminated_commands(files):
    docs = proto_docs(files)
    assert [e['send'] for e in docs['live_get']['events'] if 'send' in e] == [b'VOL?\r'.hex(), b'BL?\r'.hex()]
    assert docs['live_get']['outcome']['done']['values'] == [['volume', 12], ['backlight', 'high']]
    assert docs['live_set']['inputs']['pairs'] == [['volume', 7], ['squelch', 3]]


def test_the_manifest_lists_every_protocol_file(files):
    manifest = json.loads(files['MANIFEST.json'])['files']
    listed = {p for p in manifest if p.startswith(PROTO)}
    assert listed == {p for p in files if p.startswith(PROTO)} and len(listed) == 13


GATE = 'toyclone/gate/corpus.json'
# classes that can only be refused, and (class, config) pairs whose frames the configuration cannot admit
REFUSED_ONLY = {'wrong_mode', 'broken_framing'}
NO_ADMIT = {('boundary', 'read_without_bound')}


def test_the_gate_corpus_is_listed_and_has_every_class_and_configuration(files):
    assert GATE in json.loads(files['MANIFEST.json'])['files']
    c = json.loads(files[GATE])
    assert c['protocol'] == 'packs/toyclone/spec/protocol.json' and c['seed'] == mf.GATE_SEED
    names = [g['name'] for g in c['configs']]
    assert len(names) == len(set(names)) >= 6
    paths = {(g['path'], bool(g['opt_ins']), g['target'] is not None, g['bounds'] != {'image_length': 1734})
             for g in c['configs']}
    # read and write, each with and without the opt-in; a target identity; a session bound
    assert {('read', False, False, False), ('read', True, False, False), ('write', False, False, False),
            ('write', True, False, False)} <= paths
    assert any(t for _, _, t, _ in paths) and any(b for _, _, _, b in paths)
    assert set(c['classes']) == {'random', 'mutated', 'boundary', 'wrong_mode', 'broken_framing'}
    for cls in c['classes']:
        for name in names:
            got = {x['twin']['decision'] for x in c['cases'] if x['class'] == cls and x['config'] == name}
            if cls in REFUSED_ONLY or (cls, name) in NO_ADMIT:
                assert got == {'refuse'}, (cls, name)
            else:
                assert got == {'admit', 'refuse'}, (cls, name)


def test_the_gate_corpus_records_refinements_and_every_refusal_kind(files):
    c = json.loads(files[GATE])
    admits = [x['twin'] for x in c['cases'] if x['twin']['decision'] == 'admit']
    assert any(a['refinement'] for a in admits) and not all(a['refinement'] for a in admits)
    kinds = {x['twin']['refusal'] for x in c['cases'] if x['twin']['decision'] == 'refuse'}
    assert kinds == {'denied', 'not_admitted', 'opt_in_disabled', 'bound_exceeded'}


def test_the_padded_cases_come_after_every_other_case_under_the_existing_classes(files):
    c = json.loads(files[GATE])
    padded = mf.padded_gate_frames()
    others = len(mf.gate_frames()) - len(padded)
    n = len(c['configs'])
    assert mf.gate_frames()[others:] == padded
    assert all(cls in c['classes'] for cls, _ in padded)
    tail = c['cases'][others * n:]
    assert len(tail) == len(padded) * n
    for i, case in enumerate(tail):
        cls, frame = padded[i // n]
        assert (case['class'], case['frame'], case['config']) == (cls, frame.hex(), c['configs'][i % n]['name'])
    assert len(c['cases']) == (others + len(padded)) * n


def _padded_decisions(files, frame):
    c = json.loads(files[GATE])
    return {x['config']: x['twin'] for x in c['cases'] if x['frame'] == frame.hex() and len(frame) == mf.PAD_SIZE}


def test_the_padded_cases_cover_each_kind_under_read_and_write_configurations(files):
    read, write = mf.pad_valid_read(0x10), mf.pad_valid_write(0x20, bytes(range(1, 9)))
    good_read, good_write = mf.pad_frame(read), mf.pad_frame(write)
    got = _padded_decisions(files, good_read)
    assert {got[k]['entry'] for k in ('read', 'write')} == {'rd_padded'}
    got = _padded_decisions(files, good_write)
    assert got['write']['entry'] == 'wr_padded' and got['read']['refusal'] == 'not_admitted'
    over = _padded_decisions(files, mf.pad_frame(mf.pad_valid_write(1022, bytes(4))))
    assert over['write_bound']['refusal'] == 'bound_exceeded' and over['write']['decision'] == 'admit'
    deny = _padded_decisions(files, mf.pad_frame(mf.pad_valid_read(1728)))
    assert {deny[k]['deny'] for k in ('read', 'write')} == {'dn_padded_tail'}
    assert {deny[k]['refusal'] for k in ('read', 'write')} == {'denied'}
    refused = [mf.pad_frame(read, pad=0x00), mf.pad_frame(read, vlen=3), mf.pad_frame(read, vlen=5),
               mf.pad_frame(read, vlen=2), mf.pad_frame(read, vlen=32), mf.pad_frame(read, fix=False),
               mf.pad_frame(read, coverage='unpadded'), good_read[:-1], good_read + b'\x00']
    for frame in refused:
        c = json.loads(files[GATE])
        assert {x['twin']['decision'] for x in c['cases'] if x['frame'] == frame.hex()} == {'refuse'}, frame.hex()
    # the unpadded valid bytes are never admitted by the padded-only entries
    for frame in (read, write):
        c = json.loads(files[GATE])
        assert {x['twin']['decision'] for x in c['cases'] if x['frame'] == frame.hex()} == {'refuse'}


def test_padded_frames_are_built_with_the_padding_the_length_and_the_checksum_of_the_framing():
    f = mf.pad_frame(mf.pad_valid_read(0x10))
    assert len(f) == mf.PAD_SIZE == 32 and f[:4] == bytes([0x50, 4, 0, 0x10])
    assert set(f[4:-1]) == {mf.PAD_BYTE} and f[-1] == sum(f[:-1]) & 0xFF
    u = mf.pad_frame(mf.pad_valid_read(0x10), coverage='unpadded')
    assert u[-1] == sum(u[:4]) & 0xFF and u[-1] != f[-1]
    proto = json.loads((ROOT / 'packs/toyclone/spec/protocol.json').read_text(encoding='utf-8'))
    framing = next(x for x in proto['framings'] if x['key'] == 'tc_padded_request')
    assert (framing['kind'], framing['size'], framing['pad_byte'], framing['evidence']) == ('fixed_padded', 32, 'a5', '?')
    assert 'Made up' in framing['doc']
    named = {e['id']: e['request_framing'] for k in ('read_allowlist', 'write_set') for e in proto[k]
             if 'request_framing' in e}
    assert named == {'rd_padded': 'tc_padded_request', 'wr_padded': 'tc_padded_request'}
    wr = next(e for e in proto['write_set'] if e['id'] == 'wr_padded')
    assert wr['match']['where'][-1]['address_range']['bound'] == 'image_length'
    assert all(e['evidence'] == '?' and 'Made up' in e['doc'] for e in proto['read_allowlist'] + proto['write_set']
               + proto['deny'] if 'padded' in e['id'])


def test_the_frame_generator_is_deterministic():
    assert mf.gate_frames() == mf.gate_frames()
    a, b = mf.Lcg(7), mf.Lcg(7)
    assert [a.next(1000) for _ in range(20)] == [b.next(1000) for _ in range(20)]
    assert a.pick('xyz') in 'xyz'


DRIVER = 'toyclone/driver/'
DRIVER_EXPECT = {
    'success': ('ok', ['backup', 'write', 'read-back']),
    'model_mismatch': ('model-mismatch', ['backup']),
    'firmware_mismatch': ('firmware-mismatch', ['backup']),
    'size_mismatch': ('size-mismatch', ['backup']),
    'disconnect_during_write': ('write-disconnected', ['backup', 'write']),
    'reconnect_then_read_back': ('ok', ['backup', 'write', 'reopen', 'reopen', 'read-back']),
    'read_back_mismatch': ('readback-mismatch', ['backup', 'write', 'read-back']),
    'volatile_difference': ('ok', ['backup', 'write', 'read-back']),
    'partial_read_back_mismatch': ('readback-mismatch', ['backup', 'write', 'read-back']),
    'all_blocks': ('ok', ['backup', 'write', 'read-back']),
    'unchanged': ('unchanged', ['backup']),
    'variant_unconfirmed': ('variant-confirmation-required', ['backup']),
    'variant_confirmed': ('policy-refused', ['backup']),
    'rate_search_found': ('ok', ['probe', 'probe', 'probe']),
    'rate_search_none': ('rate-not-found', ['probe', 'probe', 'probe']),
    'rate_change': ('ok', ['backup', 'write', 'read-back']),
    'identify': ('ok', ['identify']),
    'readback_tolerated': ('ok', ['backup', 'write', 'read-back']),
    'readback_outside_mask': ('readback-mismatch', ['backup', 'write', 'read-back']),
    'readback_outside_range': ('readback-mismatch', ['backup', 'write', 'read-back']),
    'drift_refused': ('drift-detected', ['backup', 'drift-check']),
    'verify_accepted': ('ok', ['backup', 'write', 'read-back', 'verification']),
    'verify_mismatch': ('readback-mismatch', ['backup', 'write', 'read-back', 'verification']),
    'preserve_merge': ('ok', ['backup', 'write', 'read-back']),
    'preserve_clone': ('ok', ['backup', 'write', 'read-back']),
    'preserve_readback_mismatch': ('readback-mismatch', ['backup', 'write', 'read-back']),
    'unverified_refused': ('model-unverified', ['backup']),
    'unverified_allowed': ('ok', ['backup', 'write', 'read-back']),
    'compat_refused': ('model-mismatch', ['backup']),
    'compat_as_is': ('ok', ['backup', 'write', 'read-back']),
    'compat_convert': ('ok', ['backup', 'write', 'read-back']),
    'secret_refused': ('secret-differs', ['backup']),
    'secret_allowed': ('ok', ['backup', 'write', 'read-back']),
    'payload_stored': ('ok', ['backup', 'write', 'read-back']),
    'payload_second': ('ok', ['backup', 'write', 'read-back']),
}


def driver_docs(files):
    """scenario -> [(file name, document)] in file order."""
    out = {}
    for p in sorted(files):
        if p.startswith(DRIVER):
            scenario, name = p[len(DRIVER):].split('/')
            out.setdefault(scenario, []).append((name, json.loads(files[p])))
    return out


def blocks_of(events):
    """The data of the block-read answers of a session, put together."""
    got = b''.join(bytes.fromhex(e['recv']) for e in events if 'recv' in e)
    got = got[len(mf.IDENT_ANS):]
    if got.startswith(mf.RATE_ANS):
        got = got[len(mf.RATE_ANS):]
    data, pos = b'', 0
    while pos < len(got) and got[pos] == 0x41:
        n = int.from_bytes(got[pos + 3:pos + 5], 'big')
        data += got[pos + 5:pos + 5 + n]
        pos += n + 6
    return data


def test_the_driver_scenarios_are_numbered_sessions_with_their_expected_result(files):
    docs = driver_docs(files)
    assert sorted(docs) == sorted(DRIVER_EXPECT)
    for scenario, sessions in docs.items():
        expect, names = DRIVER_EXPECT[scenario]
        assert [n for n, _ in sessions] == ['%02d-%s.json' % (i, s) for i, s in enumerate(names, 1)]
        for _, d in sessions:
            assert d['schema_version'] == mf.SCHEMA_VERSION and d['description']
            assert d['driver']['scenario'] == scenario and d['driver']['expect'] == expect
            assert d['driver']['path'] == ('write' if d['driver']['session'] == 'write' else 'read')
            if d['driver']['session'] == 'identify':
                # an identity read writes no image: one line, the ident only
                assert d['driver']['image'] is None
                assert d['driver']['identity'] == {'model': 'TC1A', 'firmware': '', 'size': 1734}
                assert [e.get('send', e.get('recv')) for e in d['events'][1:]] == [mf.IDENT_REQ.hex(),
                                                                                    mf.IDENT_ANS.hex()]
                assert d['events'][0] == {'control': mf.DRIVER_LINE}
                continue
            if d['driver']['session'] == 'probe':
                # a rate search writes no image; each line is set to its candidate first
                assert d['driver']['image'] is None
                assert d['events'][0]['control']['rate'] in mf.RATE_CANDIDATES
                assert d['events'][1] == {'send': mf.IDENT_REQ.hex()}
                continue
            assert d['driver']['image'] in files
            if d['driver']['session'] == 'reopen':
                assert d['events'] == [{'disconnect': True}]
            else:
                # a line control first, then the ident
                assert d['events'][0] == {'control': mf.DRIVER_LINE}
                # a TC1E (schema 0.3.13) opens its sessions with the diagnostics request in the place of the ident
                first = mf.DIAG_REQ if d['driver']['scenario'] == 'drift_refused' else mf.IDENT_REQ
                # schema 0.3.29: the verification read opens with the diagnostics request
                if d['driver']['session'] == 'verification':
                    first = mf.DIAG_REQ
                # P45: the backup read runs before the radio's model is known, under the image's model (a TC1E)
                if d['driver']['scenario'] in ('compat_as_is', 'secret_refused', 'secret_allowed') \
                        and d['driver']['session'] == 'backup':
                    first = mf.DIAG_REQ
                # the TC1F scenarios (generation 2, P43) open with the ident of generation 2
                if d['driver']['scenario'].startswith('unverified_') or d['driver']['scenario'] == 'compat_convert':
                    first = b'TC2?\r\n'
                assert d['events'][1] == {'send': first.hex()}


def test_the_variant_scenarios_record_the_declared_variant_model_and_the_confirmation(files):
    docs = driver_docs(files)
    for scenario in ('variant_unconfirmed', 'variant_confirmed'):
        (name, d), = docs[scenario]
        assert name == '01-backup.json' and d['driver']['image'] == 'toyclone/files/image_a_edit.tcimg'
        # the radio holds the base image with the variant model code TC1D
        got = blocks_of(d['events'])
        assert got[4:8] == b'TC1D' and got[8:16] == b'1.01    '
        # only the confirmed scenario records the confirmation
        assert ('confirm_variant' in d['driver']) == (scenario == 'variant_confirmed')
        assert d['driver'].get('confirm_variant', True) is True
    for scenario, sessions in docs.items():
        if scenario not in ('variant_unconfirmed', 'variant_confirmed'):
            assert all('confirm_variant' not in d['driver'] for _, d in sessions), scenario


def test_every_driver_transcript_follows_the_transcript_schema(files):
    import jsonschema
    schema = json.loads((ROOT / 'spec/schema/transcript.schema.json').read_text(encoding='utf-8'))
    assert schema['x-schema-version'] == '1.0.1'
    docs = driver_docs(files)
    for sessions in docs.values():
        for _, d in sessions:
            jsonschema.validate(d, schema)


def test_the_purge_scenario_follows_the_transcript_schema_and_holds_the_stray_bytes(files):
    import jsonschema
    schema = json.loads((ROOT / 'spec/schema/transcript.schema.json').read_text(encoding='utf-8'))
    doc = json.loads(files['toyclone/purge/stray_bytes.json'])
    jsonschema.validate(doc, schema)
    assert doc['schema_version'] == '1.0.0'
    events = doc['events']
    stray = mf.PURGE_STRAY.hex()
    first_send = next(i for i, e in enumerate(events) if 'send' in e)
    before = events[:first_send]
    # the reset's two modem controls, the line, the stray bytes, then one purge control, all before the first frame
    assert before[0] == {'control': {'kind': 'modem', 'dtr': False, 'rts': False}}
    assert before[1] == {'control': {'kind': 'modem', 'dtr': True, 'rts': True}}
    assert before[2] == {'control': mf.DRIVER_LINE}
    assert [e['recv'] for e in before if 'recv' in e] == [stray]
    assert [e for e in before if 'control' in e and e['control']['kind'] == 'purge'] == [
        {'control': {'kind': 'purge'}}]
    assert before.index({'control': {'kind': 'purge'}}) > [i for i, e in enumerate(before) if 'recv' in e][0]
    assert events[first_send] == {'send': mf.IDENT_REQ.hex()}
    assert doc['purge']['discarded'] == [stray]
    assert doc['purge']['sequence'] == 'clone_read_purge' and doc['purge']['settle_ms'] == 40
    # the rest is the ordinary clone read of the recorded radio
    basic = files['toyclone/files/image_a_basic.tcimg']
    assert blocks_of(events[first_send:]) == basic
    # the plain driver scenarios are not touched: no purge control in any of them
    for rel, data in files.items():
        if rel.startswith('toyclone/driver/'):
            assert b'"purge"' not in data


def test_the_timing_scenarios_follow_the_transcript_schema_and_hold_their_made_up_events(files):
    import jsonschema
    schema = json.loads((ROOT / 'spec/schema/transcript.schema.json').read_text(encoding='utf-8'))
    names = ['slow_first_answer', 'lost_block_answer', 'repeated_start_answer', 'write_lost_backup']
    docs = {n: json.loads(files['toyclone/timing/%s.json' % n]) for n in names}
    for n, doc in docs.items():
        jsonschema.validate(doc, schema)
        assert doc['timing']['scenario'] == n and doc['schema_version'] == mf.TIMING_SCHEMA_VERSION
    ident = mf.IDENT_REQ.hex()
    # a slow first answer: the ident answer comes after the 500 ms of the plain step
    slow = docs['slow_first_answer']['events']
    first_recv = next(e for e in slow if 'recv' in e)
    assert first_recv['recv'] == mf.IDENT_ANS.hex() and first_recv['at'] > 500
    # a lost block answer: one request is sent twice in a row, everything else once
    sends = [e['send'] for e in docs['lost_block_answer']['events'] if 'send' in e]
    lost = docs['lost_block_answer']['timing']['lost_block']
    assert sends[lost + 1] == sends[lost + 2] and len(sends) == len(mf.p_blocks()) + 2
    assert len(set(sends)) == len(sends) - 1 and sends[0] == ident
    # a repeated start answer: the copies come after the first block request
    ev = docs['repeated_start_answer']['events']
    recvs = [e['recv'] for e in ev if 'recv' in e]
    assert recvs.count(mf.IDENT_ANS.hex()) == 1 + mf.TIMING_COPIES
    assert [e['send'] for e in ev if 'send' in e][0] == ident
    # the write scenario ends at the lost backup answer: no write frame, no end frame
    sends = [e['send'] for e in docs['write_lost_backup']['events'] if 'send' in e]
    assert len(sends) == mf.TIMING_LOST_BLOCK + 2 and len(set(sends)) == len(sends)
    assert all(not s.startswith('57') and s != mf.END_REQ.hex() for s in sends)


def test_the_radio_started_scenarios_follow_the_schema_and_hold_the_radio_first_events(files):
    import jsonschema
    schema = json.loads((ROOT / 'spec/schema/transcript.schema.json').read_text(encoding='utf-8'))
    started = json.loads(files['toyclone/radio_started/radio_started.json'])
    never = json.loads(files['toyclone/radio_started/never_starts.json'])
    for doc in (started, never):
        jsonschema.validate(doc, schema)
        assert doc['schema_version'] == mf.RADIO_STARTED_SCHEMA_VERSION
        assert doc['radio_started']['sequence'] == 'clone_read_radio_started'
    basic = files['toyclone/files/image_a_basic.tcimg']
    events = [e for e in started['events'] if 'control' not in e]
    # no host frame before the radio's first frame, and one acknowledgement after every data frame
    assert 'recv' in events[0]
    blocks = mf.p_blocks()
    sends = [e['send'] for e in events if 'send' in e]
    assert sends == [mf.p_block_ack(a).hex() for a, _ in blocks]
    data = b''.join(bytes.fromhex(e['recv']) for e in events if 'recv' in e)
    assert data == b''.join(mf.p_read_ans(a, basic[a:a + n]) for a, n in blocks)
    # every acknowledgement follows the data frame of its block, before the next one
    seen = 0
    for e in events:
        if 'recv' in e:
            seen += len(bytes.fromhex(e['recv']))
        elif 'send' in e:
            done = sum(len(mf.p_read_ans(a, basic[a:a + n])) for a, n in blocks[:sends.index(e['send']) + 1])
            assert seen == done
    # the radio that never starts: no frame at all, only the wait running out
    assert [e for e in never['events'] if 'send' in e or 'recv' in e] == []
    assert never['events'][-1] == {'tick': mf.RADIO_STARTED_FIRST_FRAME_MS}


def test_the_prepared_scenarios_follow_the_schema_and_send_no_block_request_without_an_answer_in_time(files):
    import jsonschema
    schema = json.loads((ROOT / 'spec/schema/transcript.schema.json').read_text(encoding='utf-8'))
    docs = {n: json.loads(files['toyclone/prepared/%s.json' % n]) for n in ('success', 'missing_answer', 'late_answer')}
    for doc in docs.values():
        jsonschema.validate(doc, schema)
        assert doc['schema_version'] == mf.PREPARED_SCHEMA_VERSION and doc['prepared']['mode'] == 'prepared'
    basic = files['toyclone/files/image_a_basic.tcimg']
    sends = [e['send'] for e in docs['success']['events'] if 'send' in e]
    assert sends[0] == mf.PREPARE_REQ.hex() and len(sends) == 1 + len(mf.p_blocks())
    first = [e for e in docs['success']['events'] if 'recv' in e][0]
    assert first['at'] <= mf.PREPARE_WAIT_MS and bytes.fromhex(first['recv']) == mf.prepare_answer(len(basic))
    for n in ('missing_answer', 'late_answer'):
        assert [e['send'] for e in docs[n]['events'] if 'send' in e] == [mf.PREPARE_REQ.hex()]
    assert docs['missing_answer']['events'][-1] == {'tick': mf.PREPARE_WAIT_MS}
    late = [e for e in docs['late_answer']['events'] if 'recv' in e][0]
    assert late['at'] > mf.PREPARE_WAIT_MS


def test_the_generation_scenarios_follow_the_transcript_schema_and_speak_their_generation(files):
    import jsonschema
    schema = json.loads((ROOT / 'spec/schema/transcript.schema.json').read_text(encoding='utf-8'))
    names = ['read_g1', 'read_g2', 'identify_g2', 'identify_variant', 'identify_below_minimum', 'write_below_minimum']
    docs = {n: json.loads(files['toyclone/generation/%s.json' % n]) for n in names}
    sends = {}
    for n, doc in docs.items():
        jsonschema.validate(doc, schema)
        assert doc['generation']['scenario'] == n and doc['schema_version'] == mf.GENERATION_SCHEMA_VERSION
        sends[n] = [e['send'] for e in doc['events'] if 'send' in e]
    # generation 1 sends no generation 2 frame, generation 2 sends its own ident and no generation 1 ident
    assert sends['read_g1'][0] == mf.IDENT_REQ.hex() and mf.IDENT_G2_REQ.hex() not in sends['read_g1']
    assert sends['read_g2'][0] == mf.IDENT_G2_REQ.hex() and mf.IDENT_REQ.hex() not in sends['read_g2']
    assert len(sends['read_g1']) == len(sends['read_g2']) == len(mf.p_blocks()) + 1
    # the identify scenarios send the ident of the empty session; only the variant scenario asks the query
    for n in ('identify_g2', 'identify_variant', 'identify_below_minimum'):
        assert sends[n][0] == mf.IDENT_REQ.hex(), n
    assert sends['identify_g2'] == [mf.IDENT_REQ.hex()] and sends['identify_variant'][1:] == [mf.VARIANT_REQ.hex()]
    recvs = [e['recv'] for e in docs['identify_variant']['events'] if 'recv' in e]
    assert recvs == [mf.g2_ident_answer('TC1B', '2.10').hex(), mf.VARIANT_ERR.hex()]
    assert docs['identify_variant']['generation']['identity']['model'] == 'TC1C'
    # the sessions below the minimum end on the read path: no write frame, no end frame
    for n in ('identify_below_minimum', 'write_below_minimum'):
        assert docs[n]['generation']['expect'] == 'firmware-below-minimum'
        assert all(not s.startswith('57') and s not in (mf.END_REQ.hex(), mf.END_G2_REQ.hex()) for s in sends[n])
    assert mf.with_firmware(files['toyclone/files/image_a_basic.tcimg'], '0.50')[8:16] == b'0.50    '


def test_the_driver_sessions_hold_the_radio_and_the_written_images(files):
    docs = driver_docs(files)
    basic = files['toyclone/files/image_a_basic.tcimg']
    edit = files['toyclone/files/image_a_edit.tcimg']
    b_basic = files['toyclone/files/image_b_basic.tcimg']
    success = dict(docs['success'])
    assert blocks_of(success['01-backup.json']['events']) == basic
    assert blocks_of(success['03-read-back.json']['events']) == edit
    writes = [bytes.fromhex(e['send']) for e in success['02-write.json']['events']
              if 'send' in e and e['send'].startswith('57')]
    changed = [(a, n) for a, n in mf.p_blocks() if basic[a:a + n] != edit[a:a + n]]
    assert 0 < len(changed) < len(mf.p_blocks())
    assert b''.join(w[5:-1] for w in writes) == b''.join(edit[a:a + n] for a, n in changed)
    every = [bytes.fromhex(e['send']) for e in dict(docs['all_blocks'])['02-write.json']['events']
             if 'send' in e and e['send'].startswith('57')]
    assert b''.join(w[5:-1] for w in every) == edit
    assert dict(docs['all_blocks'])['01-backup.json']['driver']['all_blocks'] is True
    assert success['01-backup.json']['driver']['all_blocks'] is False
    # unchanged: the backup read only, nothing else
    assert [n for n, _ in docs['unchanged']] == ['01-backup.json']
    # the partial read-back mismatch: one inverted byte in a block the write did not send
    pbad = blocks_of(dict(docs['partial_read_back_mismatch'])['03-read-back.json']['events'])
    assert [i for i in range(len(edit)) if pbad[i] != edit[i]] == [mf.DRIVER_PARTIAL_CORRUPT_AT]
    assert not any(a <= mf.DRIVER_PARTIAL_CORRUPT_AT < a + n for a, n in changed)
    assert dict(docs['size_mismatch'])['01-backup.json']['events'] and \
        blocks_of(dict(docs['size_mismatch'])['01-backup.json']['events']) == b_basic[:1734]
    model = blocks_of(dict(docs['model_mismatch'])['01-backup.json']['events'])
    assert model[4:8] == b'TC1B' and model[8:] == basic[8:]
    firmware = blocks_of(dict(docs['firmware_mismatch'])['01-backup.json']['events'])
    assert firmware[8:16] == b'1.00    '
    # the read-back differences: one inverted byte, one volatile byte
    bad = blocks_of(dict(docs['read_back_mismatch'])['03-read-back.json']['events'])
    assert [i for i in range(len(edit)) if bad[i] != edit[i]] == [mf.DRIVER_CORRUPT_AT]
    vol = blocks_of(dict(docs['volatile_difference'])['03-read-back.json']['events'])
    assert [i for i in range(len(edit)) if vol[i] != edit[i]] == [mf.DRIVER_VOLATILE_AT]
    # the write that is cut off: one block write (the only changed block), then the disconnect
    cut = dict(docs['disconnect_during_write'])['02-write.json']['events']
    assert cut[-1] == {'disconnect': True}
    assert sum(1 for e in cut if 'send' in e and e['send'].startswith('57')) == 1


def test_the_manifest_lists_every_driver_transcript(files):
    manifest = json.loads(files['MANIFEST.json'])['files']
    listed = {p for p in manifest if p.startswith(DRIVER)}
    assert listed == {p for p in files if p.startswith(DRIVER)} and len(listed) == 87


def test_the_verification_scenarios_hold_the_scoped_difference_the_marker_decides(files):
    """Schema 0.3.29: the same masked bit differs in a normal-pass record (accepted) and in a verification-pass record
    (caught by the exact compare of the verification read)."""
    docs = {p.split('/')[-2:][0] + '/' + p.split('/')[-1]: json.loads(d) for p, d in files.items()
            if p.startswith(DRIVER + 'verify_')}
    assert sorted(docs) == sorted('verify_%s/%02d-%s.json' % (n, i, s) for n in ('accepted', 'mismatch')
                                  for i, s in enumerate(['backup', 'write', 'read-back', 'verification'], 1))
    edit = files['toyclone/verify/inputs/image_d_edit.tcimg']
    assert edit[4:8] == b'TC1D'
    for name, at in (('accepted', mf.vf_at(mf.VF_NORMAL_RECORD, mf.VF_MASK_REL)),
                     ('mismatch', mf.vf_at(mf.VF_VERIFIED_RECORD, mf.VF_MASK_REL))):
        back = blocks_of(docs['verify_%s/03-read-back.json' % name]['events'])
        assert back[at] == edit[at] ^ 0x05
        # the verification read returns the same bytes of the replaced range and sends the diagnostics request first
        ver = docs['verify_%s/04-verification.json' % name]['events']
        assert ver[1] == {'send': mf.DIAG_REQ.hex()}
        got = blocks_of(ver)
        assert got[at] == back[at]
        sends = [e['send'] for e in ver if 'send' in e]
        assert all(x == mf.DIAG_REQ.hex() or x.startswith('52') for x in sends)
    # the accepted scenario also has the rewritten tail; both lists name the scoped entries with relative offsets
    tol = docs['verify_accepted/01-backup.json']['driver']['tolerance']
    assert [(t['key'], t['offset'], t['count']) for t in tol] == [('tc_channel_flags', 6, 1), ('tc_channel_tail', 14, 2)]
    assert docs['verify_mismatch/01-backup.json']['driver']['corrupt_at'] == mf.vf_at(mf.VF_VERIFIED_RECORD, mf.VF_MASK_REL)


# ---------------------------------------------------------------- rate search and rate change (schema 0.3.2)

def test_the_rate_facts_match_the_pack_protocol():
    proto = json.loads((ROOT / 'packs/toyclone/spec/protocol.json').read_text(encoding='utf-8'))
    search, change = proto['rate_search'], proto['rate_change']
    assert tuple(search['rates']) == mf.RATE_CANDIDATES and search['attempts'] == mf.RATE_ATTEMPTS
    assert search['pause_ms'] == mf.RATE_PAUSE_MS and change['rate'] == mf.RATE_NEW
    literal = [e for e in proto['read_allowlist'] if e['id'] == 'rd_rate_change'][0]['match']
    assert literal == {'kind': 'literal', 'bytes': mf.RATE_REQ.hex()} and mf.RATE_REQ.endswith(b'\r\n')
    assert proto['transport']['rate'] == 19200


def test_the_rate_sequences_change_the_rate_after_the_ident(files):
    docs = proto_docs(files)
    probe = docs['probe']
    assert [e for e in probe['events'] if 'send' in e] == [{'send': mf.IDENT_REQ.hex()}]
    assert probe['outcome'] == {'done': {'completed': True}}
    rate = docs['clone_read_rate_change']
    sends = [bytes.fromhex(e['send']) for e in rate['events'] if 'send' in e]
    assert sends[:3] == [mf.IDENT_REQ, mf.RATE_REQ, mf.p_read_req(0, 256)] and len(sends) == 2 + 7
    assert blocks_of(rate['events']) == files['toyclone/files/image_a_basic.tcimg']
    lost = docs['error_rate_change_no_answer']
    sends = [bytes.fromhex(e['send']) for e in lost['events'] if 'send' in e]
    assert sends == [mf.IDENT_REQ, mf.RATE_REQ, mf.p_read_req(0, 256)]
    assert lost['outcome']['failed'] == {'reason': 'timeout', 'step': 'read_block', 'address': 0, 'key': None}
    assert lost['events'][-1] == {'tick': lost['events'][-3]['at'] + mf.PROTO_TIMEOUT['read_block'] + 1}


def test_the_rate_search_scenarios_probe_each_candidate_in_order(files):
    docs = driver_docs(files)
    for scenario, found in (('rate_search_found', 12500), ('rate_search_none', None)):
        sessions = [d for _, d in docs[scenario]]
        assert [d['events'][0]['control']['rate'] for d in sessions] == list(mf.RATE_CANDIDATES)
        assert all(d['driver']['rate_found'] == found for d in sessions)
        probes = [sum(1 for e in d['events'] if 'send' in e) for d in sessions]
        answered = [any('recv' in e for e in d['events']) for d in sessions]
        if found:
            assert probes == [2, 2, 1] and answered == [False, False, True]
        else:
            assert probes == [2, 2, 2] and not any(answered)
        for d in sessions:
            assert all(e.get('send') in (None, mf.IDENT_REQ.hex()) for e in d['events'])


def test_the_rate_change_scenario_moves_the_line_before_the_first_block(files):
    docs = dict(driver_docs(files)['rate_change'])
    basic = files['toyclone/files/image_a_basic.tcimg']
    edit = files['toyclone/files/image_a_edit.tcimg']
    for name, image in (('01-backup.json', basic), ('02-write.json', basic), ('03-read-back.json', edit)):
        events = docs[name]['events']
        keys = [next(iter(e)) for e in events]
        change = events.index({'send': mf.RATE_REQ.hex()})
        line = events.index({'control': dict(mf.DRIVER_LINE, rate=mf.RATE_NEW)})
        first_block = keys.index('send', change + 1)
        assert change < line < first_block
        assert blocks_of(events) == image


def test_the_gate_corpus_has_the_rate_change_request_as_an_admitted_seed(files):
    assert mf.RATE_REQ in mf.admitted_seeds()
    corpus = json.loads(files['toyclone/gate/corpus.json'])
    seen = {(c['config'], c['twin'].get('entry'))
            for c in corpus['cases'] if c['frame'] == mf.RATE_REQ.hex()}
    assert ('read', 'rd_rate_change') in seen and ('write', 'rd_rate_change') in seen


VENDOR = 'toyclone/gate/vendor_corpus.json'


def test_the_vendor_corpus_is_listed_and_covers_every_class_configuration_and_refusal(files):
    assert VENDOR in json.loads(files['MANIFEST.json'])['files']
    c = json.loads(files[VENDOR])
    assert c['protocol'] == 'packs/toyclone/spec/protocol.json' and c['seed'] == mf.VENDOR_SEED
    names = [g['name'] for g in c['configs']]
    assert len(names) == len(set(names)) >= 4
    assert {(g['path'], tuple(g['opt_ins'])) for g in c['configs']} >= {
        ('read', ()), ('read', ('tc_bridge_diag',)), ('write', ()), ('write', ('tc_bridge_diag',))}
    assert set(c['classes']) == {'listed', 'unlisted', 'edge_of_range', 'out_of_range', 'wrong_direction',
                                 'length_bound', 'denied', 'opt_in', 'random'}
    assert {x['class'] for x in c['cases']} == set(c['classes'])
    assert {x['config'] for x in c['cases']} == set(names)
    kinds = {x['twin'].get('refusal') for x in c['cases']}
    assert kinds == {None, 'denied', 'not_admitted', 'opt_in_disabled'}
    # every denied case is refused whatever the configuration; an opt-in case is admitted only with the opt-in
    for x in c['cases']:
        if x['class'] == 'denied':
            assert x['twin']['refusal'] == 'denied', x
        if x['class'] == 'opt_in':
            want = 'admit' if x['config'] == 'read_bridge_opt_in' else 'refuse'
            assert x['twin']['decision'] == want, x
    for r in (x['request'] for x in c['cases']):
        assert ('data' in r) == (r['direction'] == 'out') and ('length' in r) == (r['direction'] == 'in')


def test_the_vendor_request_generator_is_deterministic():
    assert mf.vendor_requests() == mf.vendor_requests()
    assert mf.vendor_corpus() == mf.vendor_corpus()


# ---------------------------------------------------------------------------------------------- table edit cases (R21)

def test_the_edit_models_follow_the_rules_of_the_slot_table():
    base = mf.fixture_images()['image_a_basic']
    new = mf.chan(rx=145700000, name='Added 1')
    added, slot = mf.py_add(base, new)
    assert slot == 6 and added['used'] == sorted(base['used'] + [6]) and base['used'] != added['used']
    assert mf.py_add(base, new, at=20)[1] == 20
    gone = mf.py_delete(base, 1)
    assert gone['scan'] == [0, 40] and gone['scan_tail'] == bytes([0, 17]) and 1 not in gone['used']
    assert mf.py_delete(base, 3)['skip'] == [9]
    moved = mf.py_move(base, 1, 12)
    assert moved['scan'] == [0, 12, 40] and 12 in moved['used'] and 1 not in moved['used']
    assert moved['channels'][1] == base['channels'][1], 'the stale record stays'
    assert mf.py_move(base, 3, 7)['skip'] == [7, 9]


def test_every_edit_case_has_its_expected_file_and_follows_the_schema(files):
    cases = [p for p in files if p.startswith('toyclone/edits/') and p.endswith('.json')]
    assert len(cases) >= 7
    covered = set()
    for p in cases:
        case = json.loads(files[p])
        assert case['base'] and case['edits'] and case['schema_version'] == '1.0.0'
        assert set(case) == {'name', 'description', 'base', 'edits', 'outcome', 'covers', 'schema_version'}
        assert 'toyclone/' + case['base'] in files
        covered.update(case['covers'])
        out = case['outcome']
        if out['kind'] == 'bytes':
            assert 'toyclone/edits/' + out['file'] in files
        else:
            assert out['findings'][0]['code'] == 'table-full'
    assert {'add', 'delete', 'move', 'slot', 'drop', 'follow', 'table-full'} <= covered


def schema_errors(schema, doc):
    sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
    import spec_check as sc
    schemas = sc.load_schemas(ROOT / 'spec' / 'schema')
    return list(sc.validation_errors(schemas, sc.make_registry(schemas), schema, doc))


def test_every_api_edit_case_has_its_expected_file_follows_the_schema_and_is_reproducible(files):
    cases = [p for p in files if p.startswith('toyclone/api_edits/') and p.endswith('.json')]
    assert len(cases) >= 6
    covered, calls = set(), set()
    for p in cases:
        case = json.loads(files[p])
        assert schema_errors('api_edit_case.schema.json', case) == [], p
        assert 'toyclone/' + case['base'] in files
        covered.update(case['covers'])
        calls.add(case['call']['fn'])
        out = case['outcome']
        if out['kind'] == 'bytes':
            assert 'toyclone/api_edits/' + out['file'] in files
        elif out['kind'] == 'error':
            assert out['error'] == 'request' and case['schema_version'] == '1.1.0'
        else:
            assert {f['code'] for f in out['findings']} <= {'dangling-reference', 'table-full'}
    assert calls == {'channels_set', 'channels_delete', 'settings_set', 'channels_add', 'channels_duplicate',
                     'channels_move', 'channels_set_many'}
    assert {'set-in-place', 'set-create', 'delete', 'setting-range', 'dangling-reference', 'add', 'duplicate',
            'move', 'set-many', 'out-of-range'} <= covered
    again = mf.api_edit_cases(mf.fixture_images())
    assert again == {p: files[p] for p in again}


def test_the_api_edit_cases_expect_what_the_image_description_says(files):
    base = mf.fixture_images()['image_a_basic']
    made = mf.image_bytes
    assert files['toyclone/api_edits/setting_range.tcimg'] == made(dict(base, squelch=5))
    assert files['toyclone/api_edits/delete_two.tcimg'] == made(mf.py_delete(mf.py_delete(base, 3), 1))
    refused = json.loads(files['toyclone/api_edits/setting_dangling.json'])['outcome']['findings']
    assert refused == [{'code': 'dangling-reference', 'severity': 'error', 'offset': mf.OFF_SET + 5,
                        'region': 'tc_image.settings'}]


def test_the_ui_e2e_case_follows_its_schema_and_has_its_outcome_files(files):
    cases = [p for p in files if p.startswith('toyclone/ui_e2e/') and p.endswith('.json') and not p.endswith('.lossless.json')]
    assert cases == ['toyclone/ui_e2e/channel_and_setting.json']
    case = json.loads(files[cases[0]])
    assert schema_errors('ui_e2e_case.schema.json', case) == []
    assert 'toyclone/' + case['base'] in files
    assert 'toyclone/ui_e2e/' + case['outcome']['image'] in files
    assert 'toyclone/ui_e2e/' + case['outcome']['document'] in files
    assert case['outcome']['document'].endswith('.lossless.json')
    assert schema_errors('document.schema.json', json.loads(files['toyclone/ui_e2e/' + case['outcome']['document']])) == []
    assert [e['fn'] for e in case['edits']] == ['channels_set', 'settings_set']
    assert mf.ui_e2e_cases(mf.fixture_images()) == {p: files[p] for p in files if p.startswith('toyclone/ui_e2e/')}
    # the toypacket case of the dependency rules is made by make_fixtures_toypacket (its own tests check it)
    assert [p for p in files if p.startswith('toypacket/ui_e2e/') and p.endswith('.json') and not p.endswith('.lossless.json')] == [
        'toypacket/ui_e2e/dependency_rules.json']


def test_the_ui_e2e_case_expects_what_the_image_description_says(files):
    base = mf.fixture_images()['image_a_basic']
    case = json.loads(files['toyclone/ui_e2e/channel_and_setting.json'])
    first, second = case['edits']
    name, squelch = first['values']['name'], second['value']
    assert name != base['channels'][1]['name'] and len(name) <= 8
    assert squelch != base['squelch'] and 0 <= squelch <= 9
    im = dict(base, channels=dict(base['channels']), squelch=squelch)
    im['channels'][1] = dict(base['channels'][1], name=name)
    assert first['slot'] == 1 and second['setting'] == 'squelch'
    assert files['toyclone/ui_e2e/channel_and_setting.tcimg'] == mf.image_bytes(im)
    _data, _plain, lossless, _secrets = mf.expected_for_image(im, 'channel_and_setting')
    expected = (json.dumps(lossless, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')
    assert files['toyclone/ui_e2e/channel_and_setting.lossless.json'] == expected
    assert files['toyclone/ui_e2e/channel_and_setting.tcimg'] != files['toyclone/files/image_a_basic.tcimg']


def test_the_full_image_has_every_slot_used():
    full = mf.fixture_images()['image_a_full']
    assert len(full['used']) == 100 and len(full['channels']) == 100
    assert len(mf.image_bytes(full)) == 1734


# ---------------------------------------------------------------------------------------- F18, F19 cases (ADR 0018)

def case_dirs(files):
    cases = {}
    for rel in files:
        parts = rel.split('/')
        if len(parts) == 4 and parts[0] == 'toyclone' and parts[1] in ('convert', 'template'):
            cases.setdefault('/'.join(parts[:3]), []).append(parts[3])
    return cases


def test_every_convert_and_template_case_holds_inputs_expected_bytes_and_expected_notes(files):
    cases = case_dirs(files)
    assert len(cases) >= 15
    for d, names in cases.items():
        spec = json.loads(files[d + '/case.json'])
        assert spec['op'] in ('merge', 'defaults', 'convert'), d
        if 'refused' in spec:
            assert 'expected.bin' not in names and spec['refused'], d
            continue
        assert {'expected.bin', 'expected.notes.json'} <= set(names), d
        notes = json.loads(files[d + '/expected.notes.json'])
        for n in notes:
            assert sorted(n) == ['code', 'from', 'path', 'text', 'to'], d
    assert 'MANIFEST.json' in files
    listed = json.loads(files['MANIFEST.json'])['files']
    assert all(rel in listed for rel in files if rel != 'MANIFEST.json')


def test_the_cross_pack_case_has_a_note_of_every_code(files):
    notes = json.loads(files['toyclone/convert/toypacket_image_to_image_defaults/expected.notes.json'])
    assert {n['code'] for n in notes} == {'out-of-range', 'enum-unmapped', 'text-charset', 'text-truncated',
                                          'field-missing', 'entry-dropped', 'defaulted'}


def test_the_defaulted_notes_are_sorted_and_secret_notes_hold_no_value(files):
    notes = json.loads(files['toyclone/template/defaults_image_a_empty/expected.notes.json'])
    paths = [n['path'] for n in notes]
    assert paths == sorted(paths)
    lock = next(n for n in notes if n['path'] == 'tc.settings.lock_code')
    assert lock['from'] is None and lock['to'] is None


def test_every_lookup_case_follows_its_schema_and_is_reproducible(files):
    cases = [p for p in files if p.startswith('toyclone/lookup/')]
    assert len(cases) >= 15
    for p in cases:
        case = json.loads(files[p])
        assert schema_errors('lookup_case.schema.json', case) == [], p
        assert case['pack'] == 'toyclone'
    names = {json.loads(files[p])['name'] for p in cases}
    assert {'describe_admitted', 'describe_denied', 'describe_opt_in', 'describe_not_admitted', 'describe_key',
            'spec_version', 'lookup_hit', 'lookup_miss'} <= names


def test_the_lookup_cases_expect_what_the_dictionaries_and_the_gate_twin_say(files):
    admitted = json.loads(files['toyclone/lookup/describe_admitted.json'])['expect']['result']
    assert admitted['read_path']['rule'] == 'rd_ident' and admitted['write_path']['verdict'] == 'admitted'
    opt_in = json.loads(files['toyclone/lookup/describe_opt_in.json'])['expect']['result']
    assert opt_in['read_path']['reason'] == 'opt_in_disabled' and opt_in['read_path']['opt_in'] == 'tc_diagnostics'
    denied = json.loads(files['toyclone/lookup/describe_denied.json'])['expect']['result']
    assert denied['write_path'] == {'verdict': 'denied', 'reason': 'deny', 'rule': 'dn_unlisted_set',
                                    'opt_in': None, 'bound': None}
    version = json.loads(files['toyclone/lookup/spec_version.json'])['expect']['result']
    assert [p['id'] for p in version['packs']] == ['toyclone']


def test_every_port_case_follows_its_schema_and_covers_the_classes(files):
    cases = {p: json.loads(v) for p, v in files.items() if '/ports/' in p}
    assert {p.split('/')[0] for p in cases} == {'toyclone', 'toypacket'}
    for p, case in cases.items():
        assert schema_errors('port_case.schema.json', case) == [], p
        assert p == '%s/ports/%s.json' % (p.split('/')[0], case['name'])
    covers = {t for c in cases.values() for t in c['covers']}
    assert {'class-programming', 'class-excluded', 'offered', 'first-pack-wins', 'unclassified', 'request-error',
            'link-settings', 'unsupported', 'unknown-pack'} <= covers
    both = json.loads(files['toyclone/ports/ports_first_pack_wins.json'])
    assert both['kit'] == ['toyclone', 'toypacket']
    assert both['expect']['result'][0]['packs'] == ['toyclone', 'toypacket']
    assert both['expect']['result'][0]['class'] == 'programming'


def test_the_port_cases_expect_what_the_dictionaries_say(files):
    ordered = json.loads(files['toyclone/ports/ports_keep_the_input_order.json'])['expect']['result']
    assert [(e['name'], e['class'], e['offered']) for e in ordered] == [
        ('z-last', 'programming', True), ('toy-modem2', 'excluded', False), ('a-first', 'unclassified', False)]
    assert all(set(e) == {'name', 'class', 'offered', 'reason', 'packs'} for e in ordered)
    link = json.loads(files['toyclone/ports/link_settings_toyclone.json'])['expect']['result']
    assert link['allowed_bauds'] == [19200, 25000, 12500] and link['flow_control'] == 'none'
    assert json.loads(files['toypacket/ports/link_settings_unsupported.json'])['expect'] == {
        'kind': 'error', 'error': 'unsupported'}
    alone = json.loads(files['toyclone/ports/ports_vendor_alone_is_not_enough.json'])['expect']['result']
    assert alone[0]['class'] == 'unclassified' and alone[0]['packs'] == []


# ---------------------------------------------------------------------------- foreign captures (P37)

CAP = 'toyclone/capture_import/'


def test_the_capture_import_fixtures_are_the_four_cases_with_expected_results(files):
    names = sorted(k[len(CAP):] for k in files if k.startswith(CAP))
    assert names == ['full_read.usb.expected.json', 'full_read.usb.json', 'full_read.wire.expected.json',
                     'full_read.wire.txt', 'missing_answer.usb.expected.json', 'missing_answer.usb.json',
                     'unexplained.wire.expected.json', 'unexplained.wire.txt']
    manifest = json.loads(files['MANIFEST.json'])['files']
    assert all(CAP + n in manifest for n in names)


def exp(files, name):
    return json.loads(files[CAP + name])


def test_the_full_read_expectations_pair_every_request_and_rebuild_the_image(files):
    image = files['toyclone/files/image_a_basic.tcimg']
    for name in ('full_read.usb.expected.json', 'full_read.wire.expected.json'):
        e = exp(files, name)
        assert len(e['pairs']) == 8 == e['compare']['summary']['planned']
        assert e['unexplained'] == [] and e['missing_answers'] == []
        assert all(p['answer_hex'] for p in e['pairs'])
        assert all(r['verdict'] == 'equal' for r in e['compare']['rows'])
        assert e['image']['sha256'] == mf.hashlib.sha256(image).hexdigest() and e['image']['size'] == len(image)
        assert e['image_failure'] is None and e['compare']['summary']['plan_complete'] is True
    usb = exp(files, 'full_read.usb.expected.json')
    assert len(usb['controls']) == 3 and usb['chunks']['dropped_zero_length'] > 0
    assert exp(files, 'full_read.wire.expected.json')['controls'] == []


def test_the_usb_capture_keeps_controls_apart_and_splits_answers_and_requests(files):
    doc = json.loads(files[CAP + 'full_read.usb.json'])
    recs = doc['records']
    assert doc['format'] == 'usb_monitor' and doc['schema_version'] == '1.0.0'
    assert [r['time'] for r in recs] == sorted(r['time'] for r in recs)
    assert sum(r['kind'] == 'control' for r in recs) == 3 and all('setup' in r for r in recs if r['kind'] == 'control')
    bulk_in = [r for r in recs if r['kind'] == 'bulk' and r['direction'] == 'in']
    assert any(r['data'] == '' for r in bulk_in) and max(len(r['data']) for r in bulk_in) == 200
    outs = [r for r in recs if r['kind'] == 'bulk' and r['direction'] == 'out']
    assert len(outs) > 8   # some requests are split over two records
    e = exp(files, 'full_read.usb.expected.json')
    assert e['chunks']['dropped_zero_length'] == sum(r['data'] == '' for r in bulk_in)


def test_the_unexplained_case_holds_one_host_frame_and_its_answer_outside_the_plan(files):
    e = exp(files, 'unexplained.wire.expected.json')
    assert [(u['direction'], u['reason']) for u in e['unexplained']] == [('host', 'not_planned'),
                                                                         ('radio', 'not_planned')]
    assert e['unexplained'][0]['hex'] == b'TCXYZ\r\n'.hex() and len(e['pairs']) == 9
    assert e['compare']['summary'] == {'planned': 8, 'captured': 9, 'equal': 8, 'first_non_equal': None,
                                       'plan_complete': True}
    text = files[CAP + 'unexplained.wire.txt'].decode('utf-8')
    assert '#' in text and '\n\n' in text


def test_the_missing_answer_case_ends_after_the_last_request(files):
    e = exp(files, 'missing_answer.usb.expected.json')
    assert e['image'] is None and e['image_failure'] == 'timeout'
    assert e['pairs'][-1]['answer_hex'] is None and e['pairs'][-1]['answer_time'] is None
    assert e['missing_answers'] == [{'index': 7, 'time': e['pairs'][-1]['request_time']}]
    assert e['compare']['summary']['plan_complete'] is False
    last = json.loads(files[CAP + 'missing_answer.usb.json'])['records'][-1]
    assert last['direction'] == 'out' and last['kind'] == 'bulk'


def test_the_read_back_tolerance_scenarios_record_the_counts_their_transcripts_hold(files):
    docs = driver_docs(files)
    edit = mf.image_bytes(mf.fixture_images()['image_a_edit'])
    tolerated = blocks_of(dict(docs['readback_tolerated'])['03-read-back.json']['events'])
    diff = [i for i in range(len(edit)) if tolerated[i] != edit[i]]
    assert diff == [120, 121, 1698, 1699]
    recorded = dict(docs['readback_tolerated'])['01-backup.json']['driver']['tolerance']
    # every declared entry is listed, in declaration order, masks first, with the count of differing bytes in it
    assert [(t['kind'], t['key'], t['offset'], t['size']) for t in recorded] == [
        ('mask', 'tc_status_bits', 120, 2), ('commit-rewritten', 'tc_commit_stamp', 1698, 4),
        ('commit-rewritten', 'tc_commit_spare', 1702, 2)]
    assert [t['count'] for t in recorded] == [
        len([i for i in diff if t['offset'] <= i < t['offset'] + t['size']]) for t in recorded] == [2, 2, 0]
    # the masked bits are inside the mask byte, one bit outside it fails
    assert tolerated[120] ^ edit[120] == 0x05 and tolerated[121] ^ edit[121] == 0x80
    outside = blocks_of(dict(docs['readback_outside_mask'])['03-read-back.json']['events'])
    assert [i for i in range(len(edit)) if outside[i] != edit[i]] == [120] and outside[120] ^ edit[120] == 0x10
    beyond = blocks_of(dict(docs['readback_outside_range'])['03-read-back.json']['events'])
    assert [i for i in range(len(edit)) if beyond[i] != edit[i]] == [1704]
    for name, at in (('readback_outside_mask', 120), ('readback_outside_range', 1704)):
        assert dict(docs[name])['01-backup.json']['driver']['corrupt_at'] == at


def test_the_drift_scenario_reads_the_declared_range_twice_and_one_byte_differs(files):
    docs = dict(driver_docs(files)['drift_refused'])
    assert docs['01-backup.json']['driver']['drift_at'] == 66
    session = docs['02-drift-check.json']['events']
    sends = [bytes.fromhex(e['send']) for e in session if 'send' in e]
    # the diagnostics request, the block that holds the range, the request again, the block again; no write frame
    assert sends[0] == sends[2] == mf.DIAG_REQ and sends[1] == sends[3] and sends[1][0] == 0x52
    assert not any(f[0] == 0x57 for f in sends)
    got = b''.join(bytes.fromhex(e['recv']) for e in session if 'recv' in e)
    _, before, after = got.split(mf.DIAG_ANS)
    assert len(before) == len(after)
    assert sum(1 for x, y in zip(before[5:-1], after[5:-1]) if x != y) == 1


# ---- the live-set scenarios (schema 0.3.16, P30)

LIVE_SET_SCENARIOS = ['refused', 'stray_answer', 'unchanged', 'unanswered_in_backup', 'link_last',
                      'restore_after_error', 'interrupt', 'interrupt_before_set']


def live_set_docs(files, scenario):
    names = sorted(n for n in files if n.startswith('toyclone/live_set/%s/' % scenario))
    return [json.loads(files[n]) for n in names]


def live_set_sends(doc):
    return [bytes.fromhex(e['send']) for e in doc['events'] if 'send' in e]


def live_set_sessions(files, scenario):
    return [(d['live_set']['session'], live_set_sends(d)) for d in live_set_docs(files, scenario)]


def test_the_live_set_scenarios_are_generated_and_listed_in_the_manifest(files):
    manifest = json.loads(files['MANIFEST.json'])['files']
    for scenario in LIVE_SET_SCENARIOS:
        docs = live_set_docs(files, scenario)
        assert len(docs) >= 2 and docs[0]['live_set']['session'] == 'backup'
        for d in docs:
            assert d['live_set']['scenario'] == scenario and d['schema_version'] == mf.LIVE_SET_SCHEMA_VERSION
            assert d['live_set']['radio_model'] == 'TC1C'
    live = [n for n in files if n.startswith('toyclone/live_set/')]
    assert live and all(n in manifest for n in live)
    assert all(manifest[n]['sha256'] == mf.sha(files[n]) for n in live)


def test_the_live_set_scenarios_hold_their_made_up_frames(files):
    # a refused item: the next item is still sent; the old value of the squelch is restored; the link item is last
    refused = live_set_sessions(files, 'refused')
    assert [s for s, _ in refused] == ['backup', 'live-get', 'live-set', 'live-restore', 'live-read-back', 'live-link']
    sends = dict(refused)
    assert sends['live-set'] == [b'VOL 9\r', b'SQL 4\r'] and sends['live-restore'] == [b'SQL 2\r']
    assert sends['live-link'] == [b'BL 2\r'] and sends['live-read-back'] == [b'SQL?\r']
    doc = live_set_docs(files, 'refused')[2]
    assert [e['recv'] for e in doc['events'] if 'recv' in e][0] == b'ERR\r'.hex()
    # a stray answer: the late answer of the volume comes before the answer of the squelch
    stray = live_set_docs(files, 'stray_answer')[1]
    assert [bytes.fromhex(e['recv']) for e in stray['events'] if 'recv' in e][1] == b'VOL=5\rSQL=2\r'
    # an unchanged item: no set frame; an unanswered item: a get that times out and no set frame
    assert dict(live_set_sessions(files, 'unchanged'))['live-set'] == [b'SQL 4\r']
    unanswered = live_set_docs(files, 'unanswered_in_backup')[1]
    assert any('tick' in e for e in unanswered['events'])
    assert dict(live_set_sessions(files, 'unanswered_in_backup'))['live-set'] == [b'SQL 4\r']
    # the link item goes last whatever the request order, and it is not read back
    link = live_set_sessions(files, 'link_last')
    assert link[-1] == ('live-link', [b'BL 2\r']) and live_set_docs(files, 'link_last')[0]['live_set']['pairs'][0][0] == 'backlight'
    assert all(not f.startswith(b'BL') for s, fs in link if s == 'live-read-back' for f in fs)
    # an error after a changed temporary item: restore and read back, original error code
    err = live_set_docs(files, 'restore_after_error')
    assert err[0]['live_set']['expect'] == 'write-disconnected'
    assert [s for s, _ in live_set_sessions(files, 'restore_after_error')][-2:] == ['live-restore', 'live-read-back']
    assert any('disconnect' in e for e in err[2]['events'])
    # an interrupt: one set frame, then the restore; the link item is never sent; an early one sends nothing
    assert dict(live_set_sessions(files, 'interrupt'))['live-set'] == [b'SQL 4\r']
    assert live_set_docs(files, 'interrupt')[0]['live_set']['interrupt'] == {'after_set_frames': 1}
    assert not any(s.startswith('live-link') for s, _ in live_set_sessions(files, 'interrupt'))
    early = live_set_sessions(files, 'interrupt_before_set')
    assert [s for s, _ in early] == ['backup', 'live-get']
    assert live_set_docs(files, 'interrupt_before_set')[0]['live_set']['interrupt'] == {'after_set_frames': 0}


# ---- the restore scenarios (schema 0.3.17, P31 and F25)

RESTORE_SCENARIOS = ['full', 'restart_timeout', 'write_failed', 'live_set_failed', 'new_file_refused']


def restore_docs(files, scenario):
    names = sorted(n for n in files if n.startswith('toyclone/restore/%s/' % scenario))
    return [json.loads(files[n]) for n in names]


def restore_sessions(files, scenario):
    return [(d['restore']['session'], live_set_sends(d)) for d in restore_docs(files, scenario) if 'session' in d['restore']]


def test_the_restore_scenarios_are_generated_and_listed_in_the_manifest(files):
    manifest = json.loads(files['MANIFEST.json'])['files']
    for scenario in RESTORE_SCENARIOS:
        docs = restore_docs(files, scenario)
        assert docs and all(d['restore']['scenario'] == scenario for d in docs)
        assert all(d['schema_version'] == mf.RESTORE_SCHEMA_VERSION for d in docs)
    mine = [n for n in files if n.startswith('toyclone/restore/')]
    assert mine and all(n in manifest and manifest[n]['sha256'] == mf.sha(files[n]) for n in mine)


def test_a_full_restore_runs_write_then_silent_probes_then_one_answer_then_the_live_sets_in_declared_order(files):
    names = [s for s, _ in restore_sessions(files, 'full')]
    assert names == ['backup', 'write', 'read-back'] + ['restart-probe'] * 3 + [
        'live-backup', 'live-get', 'live-set', 'live-restore', 'live-read-back', 'live-link']
    docs = restore_docs(files, 'full')
    probes = [d for d in docs if d['restore']['session'] == 'restart-probe']
    assert len(probes) == mf.RESTORE_SILENT_PROBES + 1
    for silent in probes[:-1]:
        assert any('tick' in e for e in silent['events']) and not any('recv' in e for e in silent['events'])
    answered = [bytes.fromhex(e['recv']) for e in probes[-1]['events'] if 'recv' in e]
    assert answered and answered[0].startswith(b'TCOK2 TC1F ')
    sends = dict(restore_sessions(files, 'full'))
    # the request lists the link item first; the squelch is set first, put back, and the link item is last
    assert docs[0]['restore']['items'][0][0] == 'backlight'
    assert sends['live-set'] == [b'SQL 4\r'] and sends['live-restore'] == [b'SQL 2\r'] and sends['live-link'] == [b'BL 2\r']
    assert sends['live-get'] == [b'SQL?\r', b'BL?\r'] and names[-1] == 'live-link'
    assert all(not f.startswith(b'BL') for f in sends['live-read-back'])


def test_a_failed_step_ends_the_scenario_and_no_later_step_has_a_line(files):
    timeout = restore_sessions(files, 'restart_timeout')
    assert [s for s, _ in timeout] == ['backup', 'write', 'read-back'] + ['restart-probe'] * mf.RESTORE_TIMEOUT_PROBES
    assert all(d['restore']['expect'] == 'restore-restart-timeout' and d['restore']['failed_step'] == 'restart'
               for d in restore_docs(files, 'restart_timeout'))
    failed = restore_sessions(files, 'write_failed')
    assert [s for s, _ in failed] == ['backup', 'write', 'read-back']
    assert restore_docs(files, 'write_failed')[0]['restore']['failed_step'] == 'write'
    live = restore_sessions(files, 'live_set_failed')
    assert [s for s, _ in live] == ['backup', 'write', 'read-back', 'restart-probe', 'live-backup']
    assert restore_docs(files, 'live_set_failed')[0]['restore']['failed_step'] == 'live-set'
    assert not any(s.startswith('live-') for s, _ in failed + timeout)


def test_the_new_file_scenario_has_no_transcript_line_and_names_its_refusal(files):
    docs = restore_docs(files, 'new_file_refused')
    assert len(docs) == 1 and 'session' not in docs[0]['restore'] and 'events' not in docs[0]
    assert docs[0]['restore']['expect'] == 'backup-not-radio-read'
    assert docs[0]['restore']['path'].endswith('container_new_file.tcx')


def test_the_restore_containers_hold_their_state_and_the_same_embedded_image(files):
    read = files['toyclone/restore/inputs/container_radio_read.tcx']
    new = files['toyclone/restore/inputs/container_new_file.tcx']
    assert read[:4] == new[:4] == b'TOYC' and read[6:10] == b'TC1F'
    assert read[24] == mf.STATE['radio_read'] and new[24] == mf.STATE['new_file']
    base = 20 + 8 + 160 + 24
    assert read[base:-2] == new[base:-2] == mf.image_bytes(mf.restore_image(mf.fixture_images()))


def test_the_linked_fixtures_follow_the_facts_of_the_format(files):
    """The linked files (F32, F35) from the facts written down in the generator: the copies, the ring, the self index."""
    def slots(data, i):
        return tuple(data[40 + i * 8 + k] for k in range(4))

    for name in ('linked_g', 'linked_h', 'linked_copy_diff', 'linked_stale'):
        data = files['toyclone/files/%s.tcl' % name]
        assert len(data) == 82 and data[:4] == b'TCLK' and data[4:8] in (b'TC1A', b'TC1B'), name
    g = files['toyclone/files/linked_g.tcl']
    # the authoritative copy is the words with each 4-byte element reversed; the head is the first 4 bytes of the block
    assert g[16:20] == g[8:12][::-1] and g[20:24] == g[12:16][::-1]
    assert g[36:40] == g[24:28]
    # live slots 0, 2 and 3: the ring in slot order, stored plus 1; the other slot holds 0
    assert [slots(g, i) for i in range(4)] == [(1, 3, 4, 1), (0, 0, 0, 2), (1, 4, 1, 3), (1, 1, 3, 4)]
    assert g[72:80] == b'AlBrMiZu'
    # the file that differs: the stored original words, the head and one tag differ from their authoritative sides
    d = files['toyclone/files/linked_copy_diff.tcl']
    assert d[8:16] != g[8:16] and d[16:24] == g[16:24] and d[36:40] == b'Zed!' and d[72:80] == b'AlBrXxZu'
    # the stale file: one next link and one own number differ from the regenerated ones
    s = files['toyclone/files/linked_stale.tcl']
    assert [i for i in range(40, 72) if s[i] != g[i]] == [41, 67]
    # the other model keeps its links as stored: they are not the ring of its live slots
    h = files['toyclone/files/linked_h.tcl']
    assert [slots(h, i) for i in range(4)] == [(0, 0, 0, 9), (1, 7, 5, 2), (0, 0, 0, 9), (1, 4, 3, 2)]


def test_the_notes_files_hold_the_image_unchanged_the_count_and_the_notes_behind_it(files):
    """F31: header (8), the image verbatim, then the count and the entries (slot, byte length, text)."""
    image = files['toyclone/files/image_a_basic.tcimg']
    for name, (image_name, notes) in mf.NOTES_FIXTURES.items():
        data = files['toyclone/files/%s.tcn' % name]
        assert data[:8] == b'TCNT' + b'TC1A'
        img = files['toyclone/files/%s.tcimg' % image_name]
        assert data[8:8 + len(img)] == img
        table = data[8 + len(img):]
        assert table[0] == len(notes)
        at = 1
        for slot, text in notes:
            raw = text.encode('utf-8')
            assert table[at:at + 2] == bytes([slot, len(raw)]) and table[at + 2:at + 2 + len(raw)] == raw
            at += 2 + len(raw)
        assert at == len(table), 'the table ends the file'
        plain = json.loads(files['toyclone/files/%s.plain.json' % name])
        assert [(e['slot'], e['value']) for e in plain['notes']] == notes
    assert image == files['toyclone/files/image_a_basic.tcimg']
    # a note with non-ASCII text: more bytes than characters; an empty table: one zero byte
    text = dict(mf.NOTES_FIXTURES['notes_utf8'][1])[2]
    assert len(text.encode('utf-8')) > len(text)
    assert files['toyclone/files/notes_empty.tcn'][-1] == 0


def test_the_note_edit_cases_grow_and_shrink_the_file_by_the_entry(files):
    base = files['toyclone/files/notes_basic.tcn']
    grow = files['toyclone/api_edits/note_set_grow.tcn']
    clear = files['toyclone/api_edits/note_clear.tcn']
    assert len(grow) == len(base) + 2 + len('Nets on the 40 m band')
    assert len(clear) == len(base) - 2 - len('Hilltop relay')
    for case in ('note_set_grow', 'note_clear', 'note_set_change'):
        d = json.loads(files['toyclone/api_edits/%s.json' % case])
        assert d['base'] == 'files/notes_basic.tcn' and d['outcome'] == {'kind': 'bytes', 'file': case + '.tcn'}
        assert d['call']['fn'] == 'channels_set' and 'note' in d['call']['values']


def _changes(old, new, path=()):
    """The leaf differences between two documents: (path, kind) with kind added, removed or changed."""
    if isinstance(old, dict) and isinstance(new, dict):
        out = []
        for k in sorted(set(old) | set(new)):
            if k not in new:
                out.append((path + (k,), 'removed'))
            elif k not in old:
                out.append((path + (k,), 'added'))
            else:
                out += _changes(old[k], new[k], path + (k,))
        return out
    if isinstance(old, list) and isinstance(new, list) and len(old) == len(new):
        out = []
        for i, (a, b) in enumerate(zip(old, new)):
            out += _changes(a, b, path + (i,))
        return out
    return [] if old == new else [(path, 'changed')]


def _walk(doc, pointer):
    for part in [p for p in pointer.split('/')[1:]]:
        doc = doc[int(part)] if isinstance(doc, list) else doc[part]
    return doc


def test_every_schema_case_follows_its_schema_has_one_mutation_and_names_a_path_of_the_source_export(files):
    for pack in ('toyclone', 'toypacket'):
        cases = sorted(p for p in files if p.startswith(pack + '/schema/'))
        assert len(cases) >= 8, pack
        names = set()
        for p in cases:
            case = json.loads(files[p])
            assert schema_errors('schema_case.schema.json', case) == [], p
            names.add(case['name'])
            # the source export: the case's base fixture, the plain document of the file
            source = None
            for q in files:
                if q.startswith(pack + '/files/') and q.endswith('.plain.json'):
                    doc = json.loads(files[q])
                    if doc['source']['format'] == case['format'] or case['format'] in ('tc_image', 'tp_image'):
                        changes = _changes(doc, case['document'])
                        if len(changes) == 1 or (len(changes) == 2 and case['name'] == 'too_many_entries'):
                            source = (doc, changes)
                            break
            assert source is not None, p
            doc, changes = source
            # one mutation: one changed leaf (a counted array grows by one entry: that is one more entry and its index)
            assert len(changes) in (1, 2), (p, changes)
            for violation in case['violations']:
                parent = violation['path'].rsplit('/', 1)[0] if violation['keyword'] == 'additionalProperties' else violation['path']
                assert _walk(doc, parent) is not None, (p, parent)
            assert case['mutated'] == '' or case['mutated'] not in json.dumps(doc)
        assert {'wrong_type', 'enum_outside_list', 'number_outside_range', 'missing_required_key', 'unknown_property',
                'too_many_entries', 'lossless_key_in_plain', 'secret_wrong_form'} | (
                    {'unset_value_outside'} if pack == 'toyclone' else set()) == names


def test_the_compatibility_driver_scenarios_pin_their_outcome_flags_and_written_bytes(files):
    """P45 (schema 0.3.25): refused after the backup, write as is with the radio's model code, convert by image_scaled."""
    docs = driver_docs(files)
    refused = docs['compat_refused'][0][1]['driver']
    assert refused['expect'] == 'model-mismatch' and refused['image'] == 'toyclone/files/image_a_edit.tcimg'
    assert [n for n, _ in docs['compat_refused']] == ['01-backup.json']
    assert not any(p.startswith(DRIVER + 'compat_refused/') and p.endswith('-write.json') for p in files)
    as_is = {n: d for n, d in docs['compat_as_is']}
    first = as_is['01-backup.json']['driver']
    assert first['expect'] == 'ok' and first['image'] == 'toyclone/files/image_e_edit.tcimg'
    assert 'allow_unverified' not in first
    assert first['compatibility'] == {'image_model': 'TC1E', 'radio_model': 'TC1A', 'outcome': 'write-as-is',
                                      'conversion': None}
    # the written image is the image with the radio's model code at the declared position: the bytes of image_a_edit
    image = files['toyclone/files/image_e_edit.tcimg']
    basic = files['toyclone/files/image_a_basic.tcimg']
    edit = files['toyclone/files/image_a_edit.tcimg']
    p = mf.COMPAT_POSITION
    written = image[:p] + basic[p:p + 4] + image[p + 4:]
    assert written == edit and image[p:p + 4] == b'TC1E' and basic[p:p + 4] == b'TC1A'
    # the read-back is the written image
    assert blocks_of(as_is['03-read-back.json']['events']) == written
    convert = {n: d for n, d in docs['compat_convert']}
    first = convert['01-backup.json']['driver']
    assert first['expect'] == 'ok' and first['allow_unverified'] is True
    assert first['image'] == 'toyclone/restore/inputs/image_f_edit.tcimg'
    assert first['compatibility'] == {'image_model': 'TC1F', 'radio_model': 'TC1A', 'outcome': 'convert',
                                      'conversion': 'image_scaled'}
    # the converted image is the user's image with the radio's model code (offset_scale 1 changes no value)
    user = files['toyclone/restore/inputs/image_f_edit.tcimg']
    converted = user[:p] + b'TC1A' + user[p + 4:]
    assert converted != user and len(converted) == len(user)
    writes = [bytes.fromhex(e['send']) for e in convert['02-write.json']['events'] if 'send' in e]
    assert writes, 'the convert scenario writes blocks'
    # every block the write sends is a slice of the converted image
    for frame in writes:
        if frame[:1] == b'W':
            addr = int.from_bytes(frame[1:3], 'big')
            n = int.from_bytes(frame[3:5], 'big')
            assert converted[addr:addr + n] == frame[5:5 + n]


def test_the_preserve_driver_scenarios_pin_their_set_parts_and_session_lists(files):
    """P44 (schema 0.3.26): a marker-chosen merge, a clone write and a read-back against the unmerged image."""
    docs = driver_docs(files)
    user = files['toyclone/preserve/inputs/preserve_user.tcimg']
    marker_at, marker = mf.PRESERVE_MARKER_AT, mf.PRESERVE_MARKER
    scenarios = ('preserve_merge', 'preserve_clone', 'preserve_readback_mismatch')
    for scenario in scenarios:
        assert [n for n, _ in docs[scenario]] == ['01-backup.json', '02-write.json', '03-read-back.json']
        first = docs[scenario][0][1]['driver']
        assert first['image'] == 'toyclone/preserve/inputs/preserve_user.tcimg'
        assert first['preserve']['set'] == 'marked'
        # the radio's backup carries the marker that chooses the set; the user's image carries it too (the header)
        backup = blocks_of(docs[scenario][0][1]['events'])
        assert backup[marker_at:marker_at + 2] == marker == user[marker_at:marker_at + 2]
    plain, clone = docs['preserve_merge'][0][1]['driver'], docs['preserve_clone'][0][1]['driver']
    assert plain['clone'] is False and plain['preserve']['kind'] is None
    assert [p['id'] for p in plain['preserve']['parts']] == ['marked_reserved', 'marked_first_channel']
    assert clone['clone'] is True and clone['preserve']['kind'] == 'clone'
    assert [p['id'] for p in clone['preserve']['parts']] == ['marked_reserved', 'marked_first_channel', 'clone_spare',
                                                              'clone_second_channel']
    assert all(p['changed'] > 0 for p in clone['preserve']['parts'])
    # the write session sends the merged bytes and the read-back equals them
    for scenario in ('preserve_merge', 'preserve_clone'):
        radio = blocks_of(docs[scenario][0][1]['events'])
        merged = blocks_of(docs[scenario][2][1]['events'])
        assert merged != user and merged != radio
        sent = bytearray(radio)
        for e in docs[scenario][1][1]['events']:
            frame = bytes.fromhex(e['send']) if 'send' in e else b''
            if frame[:1] == b'W':
                addr, n = int.from_bytes(frame[1:3], 'big'), int.from_bytes(frame[3:5], 'big')
                sent[addr:addr + n] = frame[5:5 + n]
        assert bytes(sent) == merged, scenario
        # a byte outside every declared part is the user's
        parts = docs[scenario][0][1]['driver']['preserve']['parts']
        for i in range(len(user)):
            if not any(p['start'] <= i < p['start'] + p['length'] for p in parts):
                assert merged[i] == user[i], i
    mismatch = docs['preserve_readback_mismatch'][0][1]['driver']
    assert mismatch['expect'] == 'readback-mismatch'
    assert blocks_of(docs['preserve_readback_mismatch'][2][1]['events']) == user
    merged = blocks_of(docs['preserve_merge'][2][1]['events'])
    assert mismatch['corrupt_at'] == min(i for i, (a, b) in enumerate(zip(user, merged)) if a != b)


def test_the_secret_scenarios_hold_a_radio_that_differs_in_the_secret_range_and_record_the_flag(files):
    docs = driver_docs(files)
    want = {'view': 'tc_secret_keys', 'offset': 300, 'size': 4, 'region': 'tc_image.channels'}
    for scenario, flag in (('secret_refused', False), ('secret_allowed', True)):
        sessions = docs[scenario]
        for _, d in sessions:
            assert d['driver']['secret'] == want
            assert d['driver']['allow_secret_change'] is flag
            assert d['driver']['image'] == 'toyclone/files/image_e_edit.tcimg'
        # the privileged backup holds the radio's bytes in the range; the image holds other bytes
        backup = sessions[0][1]
        radio = blocks_of(backup['events'][:1] + backup['events'][2:])
        assert radio[300:304] == mf.SECRET_RADIO_BYTES
        image = (mf.ROOT / 'conformance' / 'toyclone' / 'files' / 'image_e_edit.tcimg').read_bytes()
        assert image[300:304] != mf.SECRET_RADIO_BYTES
    assert [d['driver']['session'] for _, d in docs['secret_refused']] == ['backup']
    assert [d['driver']['session'] for _, d in docs['secret_allowed']] == ['backup', 'write', 'read-back']
    assert docs['secret_allowed'][0][1]['driver']['compatibility']['outcome'] == 'write-as-is'
    for scenario, sessions in docs.items():
        if not scenario.startswith('secret_'):
            assert all('allow_secret_change' not in d['driver'] for _, d in sessions), scenario


def test_the_payload_scenarios_pin_the_expected_payload_and_the_write_before(files):
    docs = driver_docs(files)
    want = {'payload_stored': 'image_a_edit', 'payload_second': 'image_a_basic'}
    shas = {}
    for scenario, image in want.items():
        raw = (mf.ROOT / 'conformance' / 'toyclone' / 'files' / ('%s.tcimg' % image)).read_bytes()
        for _, d in docs[scenario]:
            assert d['driver']['image'] == 'toyclone/files/%s.tcimg' % image
            assert d['driver']['payload_sha256'] == hashlib.sha256(raw).hexdigest()
            assert d['driver']['expect'] == 'ok'
        shas[scenario] = docs[scenario][0][1]['driver']['payload_sha256']
    assert shas['payload_stored'] != shas['payload_second']
    assert all('follows' not in d['driver'] for _, d in docs['payload_stored'])
    assert all(d['driver']['follows'] == 'payload_stored' for _, d in docs['payload_second'])
    for scenario, sessions in docs.items():
        if not scenario.startswith('payload_'):
            assert all('payload_sha256' not in d['driver'] for _, d in sessions), scenario


def test_the_interrupted_restore_scenarios_name_their_code_step_and_interrupt_ask(files):
    manifest = json.loads(files['MANIFEST.json'])['files']
    want = {'write_interrupted': ('write', ['backup', 'write']),
            'readback_interrupted': ('restart', ['backup', 'write', 'read-back']),
            'probe_interrupted': ('restart', ['backup', 'write', 'read-back', 'restart-probe'])}
    for scenario, (step, sessions) in want.items():
        docs = restore_docs(files, scenario)
        assert [d['restore']['session'] for d in docs] == sessions, scenario
        for d in docs:
            assert d['restore']['expect'] == 'interrupted' and d['restore']['failed_step'] == step
            assert isinstance(d['restore']['interrupt_ask'], int) and d['restore']['interrupt_ask'] > 0
        assert all(n in manifest for n in files if n.startswith('toyclone/restore/%s/' % scenario))
    # the write session is cut inside its write frames: fewer frames than the uninterrupted run, no end frame
    full = dict(restore_sessions(files, 'full'))['write']
    cut = dict(restore_sessions(files, 'write_interrupted'))['write']
    assert cut == full[:len(cut)] and len(cut) == mf.RESTORE_INTERRUPT_WRITE_SENDS < len(full)
    # the read-back of readback_interrupted is the whole read-back of the uninterrupted run
    assert dict(restore_sessions(files, 'readback_interrupted'))['read-back'] == dict(restore_sessions(files, 'full'))['read-back']
    # no other existing restore scenario names an interrupt ask
    assert not any('interrupt_ask' in d['restore'] for s in RESTORE_SCENARIOS for d in restore_docs(files, s))


def test_the_container_mirror_repeats_the_image_settings_and_one_mutant_breaks_it(files):
    """The 24 bytes before the embedded image repeat its settings (made up); the mutant flips one byte of them."""
    base, at = mf.IMG_BASE, mf.OFF_SET
    for name in ('container_a', 'container_b'):
        c = files['toyclone/files/%s.tcx' % name]
        assert c[mf.OFF_MIRROR:base] == c[base + at:base + at + mf.SET]
    bad = files['toyclone/check/container_mirror_differs.tcx']
    good = files['toyclone/files/container_a.tcx']
    diff = [i for i in range(len(good) - 2) if good[i] != bad[i]]
    assert diff == [mf.OFF_MIRROR + 5]
    assert struct.unpack('<H', bad[-2:])[0] == sum(bad[:-2]) & 0xFFFF
    found = json.loads(files['toyclone/check/container_mirror_differs.findings.json'])['findings']
    assert [(f['rule'], f['offset'], f['region']) for f in found] == [
        ('tc_copy', mf.OFF_MIRROR + 5, 'tc_container.settings_mirror')]


def test_the_zones_fixtures_hold_every_selector_value_and_a_raw_fallback(files):
    """Schema 0.1.16: the region code of the zones file chooses the coding of band and levels, written down again here."""
    names = ['zones_names', 'zones_offset', 'zones_names_offset', 'zones_raw']
    docs = {n: json.loads(files['toyclone/files/%s.plain.json' % n]) for n in names}
    for n in names:
        data = files['toyclone/files/%s.tcz' % n]
        assert data[:4] == b'TCZN' and len(data) == 26, n
        assert json.loads(files['toyclone/files/%s.detect.json' % n])['format'] == 'tc_zones', n
        lossless = json.loads(files['toyclone/files/%s.lossless.json' % n])
        assert {k: v for k, v in lossless.items() if k != 'source'} == {k: v for k, v in docs[n].items() if k != 'source'}, n
        assert lossless['source']['format'] == docs[n]['source']['format'] and 'file' not in docs[n]['source'], n
        secrets = json.loads(files['toyclone/files/%s.secrets.json' % n])['secrets']
        assert secrets == {'header.pin': struct.unpack('<H', data[9:11])[0]}, n
    assert [docs[n]['header']['region_code'] for n in names] == [0, 1, 2, 2]
    band = {n: [z['band'] for z in docs[n]['zones']] for n in names}
    assert band['zones_names'] == ['low', 'mid', 'top']
    assert band['zones_offset'] == [100, 105, 300]  # an offset-shifted number
    assert band['zones_names_offset'] == ['alpha', 'beta', 'gamma']  # an offset-shifted name
    assert band['zones_raw'] == ['alpha', 107, 355]  # outside the selected enum: the number
    # the same stored byte reads differently by the region code
    assert files['toyclone/files/zones_names.tcz'][11] == files['toyclone/files/zones_names_offset.tcz'][11] == 0
    assert docs['zones_names']['zones'][0]['band'] != docs['zones_names_offset']['zones'][0]['band']
    # the check mutant has an undeclared region code and one finding per selected field of each zone
    meta = json.loads(files['toyclone/check/zones_undeclared_selector.findings.json'])
    mutant = files['toyclone/check/zones_undeclared_selector.tcz']
    assert mutant[8] == 9 and mutant != files['toyclone/files/zones_names.tcz']
    assert [(f['code'], f['rule'], f['region']) for f in meta['findings']] == [('value', 'field_enum', 'tc_zones.body')] * 6
    assert [f['offset'] for f in meta['findings']] == [11, 12, 16, 17, 21, 22]
    manifest = json.loads(files['MANIFEST.json'])['files']
    assert all('toyclone/files/%s.tcz' % n in manifest for n in names)


# ---- the mirrored live item (schema 0.3.30)

def test_the_mirror_transcript_names_the_selector_the_item_and_the_target_instance(tmp_path):
    doc = mf.mirror_fixture()
    assert doc['machine'] == 'live_get' and doc['inputs'] == {'keys': ['channel', 'channel_tone']}
    sent = [bytes.fromhex(e['send']) for e in doc['events'] if 'send' in e]
    assert sent == [b'CH?\r', b'CT?\r']
    values = dict(doc['outcome']['done']['values'])
    target = doc['mirror']['target']
    # the selector counts from 1: channel 3 is the instance 2 of the 100 channel records
    assert target['instance'] == values['channel'] - 1 == 2
    assert target['value'] == values['channel_tone'] and doc['mirror']['instances'] == 100
    proto = json.loads((ROOT / 'packs/toyclone/spec/protocol.json').read_text(encoding='utf-8'))
    item = {i['key']: i for i in proto['items']}['channel_tone']
    assert item['mirror'] == {'record': target['record'], 'field': target['field'], 'selector': 'channel'}


def test_the_unset_value_cases_follow_the_facts_of_the_fields(files):
    """ADR 0052: the offset of a channel (range 5 to 50000, unset_value 0) stored as 0 gives no finding, 50005 gives one
    field_range finding; a conversion carries the not-set timeout 0 to the step's unset_value 31875 without a note and
    gives one out-of-range note for the squelch, which has none, and one for the clamped timeout."""
    assert json.loads(files['toyclone/check/unset_value_stored.findings.json'])['findings'] == []
    found = json.loads(files['toyclone/check/unset_value_range_exceeded.findings.json'])['findings']
    assert [(f['code'], f['rule'], f['path']) for f in found] == [('value', 'field_range', 'channels.2.offset_khz')]
    fields = json.loads((ROOT / 'packs' / 'toyclone' / 'spec' / 'fields.json').read_text(encoding='utf-8'))
    unset = {f['key']: f['unset_value'] for f in fields['fields'] if 'unset_value' in f}
    assert unset == {'tc.settings.step': 31875, 'tc.settings.timeout': 0, 'tc.channel_a.offset': 0,
                     'tc.channel_b.group': 255}
    for name in ('container_unset_template', 'container_unset_defaults'):
        notes = json.loads(files['toyclone/convert/%s/expected.notes.json' % name])
        shown = [(n['code'], n['path']) for n in notes if n['code'] == 'out-of-range']
        assert shown == [('out-of-range', 'settings.squelch'), ('out-of-range', 'settings.timeout_s')], name
    case = json.loads(files['toyclone/schema/unset_value_outside.json'])
    assert case['violations'] == [{'path': '/channels/0/offset_khz', 'keyword': 'anyOf'}]


def test_the_apply_cases_name_a_base_a_configuration_and_an_outcome(files):
    """ADR 0053: every case of toyclone/apply/ has its base, its configuration and bytes with notes or a refusal."""
    names = sorted({p.split('/')[2] for p in files if p.startswith('toyclone/apply/')})
    for want in ('01_slot_in_place', '07d_decoded_region_outside_settings', '07e1_header_magic_refused',
                 '07f_full_export_unchanged', '07g_container_setting', '07h_firmware_differs', '14_nothing_changes'):
        assert want in names, want
    for n in names:
        case = json.loads(files['toyclone/apply/%s/case.json' % n])
        assert 'toyclone/apply/%s/%s' % (n, case['base']) in files and 'toyclone/apply/%s/config.json' % n in files
        assert ('refused' in case) != ('expect' in case), n
        if 'expect' in case:
            assert 'toyclone/apply/%s/expected.bin' % n in files and 'toyclone/apply/%s/expected.notes.json' % n in files


def test_the_configuration_form_lists_the_live_slots_and_drops_tails_and_the_source_file():
    doc = {'source': {'format': 'f', 'file': {'size': 1, 'sha256': 'x'}}, 'slots': {'used': [1], 'skip': [1]},
           'channels': [{'index': 0}, {'index': 1}], 'settings': {'list': [1], 'list_tail_hex': '00'}}
    out = mf.config_form(doc, [('channels', 'slots.used')])
    assert out == {'source': {'format': 'f'}, 'slots': {'skip': [1]}, 'channels': [{'index': 1}],
                   'settings': {'list': [1]}}
    assert 'file' in doc['source'] and 'used' in doc['slots']   # the input is not changed
