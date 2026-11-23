"""Unit tier for tools/spec_check.py (data-free: the checks run on copies of the repository's schemas and of the
synthetic pack in a temporary directory, which the tests then damage)."""
import copy
import json
import pathlib
import shutil
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import spec_check as sc  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]


@pytest.fixture()
def tree(tmp_path):
    """A copy of the schemas, the toyclone pack (spec and Rust sources) and the conformance documents."""
    shutil.copytree(ROOT / 'spec' / 'schema', tmp_path / 'spec' / 'schema')
    shutil.copytree(ROOT / 'packs' / 'toyclone', tmp_path / 'packs' / 'toyclone',
                    ignore=shutil.ignore_patterns('target', 'tests'))
    shutil.copytree(ROOT / 'conformance', tmp_path / 'conformance')
    return tmp_path


def load(path):
    return json.loads(path.read_text(encoding='utf-8'))


def save(path, obj):
    path.write_text(json.dumps(obj, indent=1, ensure_ascii=False) + '\n', encoding='utf-8')


def edit_dictionary(tree, name, fn):
    p = tree / 'packs' / 'toyclone' / 'spec' / name
    doc = load(p)
    fn(doc)
    save(p, doc)


def problems_of(tree, **kw):
    return sc.check(tree, **kw)[0]


def test_the_repository_passes():
    problems, notes = sc.check(ROOT)
    assert problems == []
    assert '2 packs' in notes[0]


def test_the_toypacket_dictionaries_pass_and_declare_the_usb_protocol_0_3_1(tmp_path):
    shutil.copytree(ROOT / 'spec' / 'schema', tmp_path / 'spec' / 'schema')
    shutil.copytree(ROOT / 'packs' / 'toypacket', tmp_path / 'packs' / 'toypacket',
                    ignore=shutil.ignore_patterns('target', 'tests'))
    assert problems_of(tmp_path) == []
    proto = load(tmp_path / 'packs' / 'toypacket' / 'spec' / 'protocol.json')
    assert proto['schema_version'] == '0.3.1' and 'usb' in proto and 'transport' not in proto
    fields = tmp_path / 'packs' / 'toypacket' / 'spec' / 'fields.json'
    d = load(fields)
    # a fixed layout must be tiled by its regions: the variable layout is what lets the pack supply them at run time
    d['formats'][0]['layouts'][0].pop('variable')
    d['formats'][0]['layouts'][0]['size'] = 33
    save(fields, d)
    assert any('layout main' in x for x in problems_of(tmp_path))


def test_main_returns_the_exit_code(tree, capsys):
    assert sc.main(['--root', str(tree)]) == 0
    assert 'spec check: ok' in capsys.readouterr().out
    edit_dictionary(tree, 'fields.json', lambda d: d['regions'].append(copy.deepcopy(d['regions'][0])))
    assert sc.main(['--root', str(tree)]) == 1
    assert 'problem(s)' in capsys.readouterr().out


def test_a_schema_change_without_a_version_bump_fails(tree):
    p = tree / 'spec' / 'schema' / 'enums.schema.json'
    doc = load(p)
    doc['description'] = doc.get('description', '') + ' changed'
    save(p, doc)
    problems = problems_of(tree)
    assert any('enums.schema.json: the schema changed without a version bump' in x for x in problems), problems


def test_a_version_bump_that_is_not_recorded_fails(tree):
    p = tree / 'spec' / 'schema' / 'enums.schema.json'
    doc = load(p)
    doc['x-schema-version'] = '0.1.9'
    doc['description'] = 'changed'
    save(p, doc)
    problems = problems_of(tree)
    assert any('enums.schema.json: x-schema-version is 0.1.9, versions.json says' in x for x in problems), problems
    # the version is recorded in versions.json, but the sha256 is the old one
    table_path = tree / 'spec' / 'schema' / 'versions.json'
    table = load(table_path)
    table['schemas']['enums.schema.json']['version'] = '0.1.9'
    save(table_path, table)
    assert any('enums.schema.json: the schema changed without a version bump' in x for x in problems_of(tree))
    # a correct bump passes (and the dictionaries still follow the same minor)
    import hashlib
    table['schemas']['enums.schema.json']['sha256'] = hashlib.sha256(p.read_bytes()).hexdigest()
    save(table_path, table)
    assert problems_of(tree) == []


def test_unlisted_and_missing_schemas_are_reported(tree):
    table_path = tree / 'spec' / 'schema' / 'versions.json'
    table = load(table_path)
    row = table['schemas'].pop('check.schema.json')
    table['schemas']['ghost.schema.json'] = row
    save(table_path, table)
    problems = problems_of(tree)
    assert 'check.schema.json: not listed in versions.json' in problems
    assert 'versions.json lists ghost.schema.json, which does not exist' in problems
    table_path.unlink()
    assert 'spec/schema/versions.json is missing' in problems_of(tree)


def test_a_bad_schema_version_text_is_reported(tree):
    p = tree / 'spec' / 'schema' / 'common.schema.json'
    doc = load(p)
    doc['x-schema-version'] = 'one'
    save(p, doc)
    assert any("x-schema-version 'one' is not x.y.z" in x for x in problems_of(tree))


def test_a_dictionary_that_breaks_its_schema_fails(tree):
    edit_dictionary(tree, 'enums.json', lambda d: d['enums'][0].pop('values'))
    assert any('enums.json: does not follow enums.schema.json' in x and 'values' in x for x in problems_of(tree))
    edit_dictionary(tree, 'check.json', lambda d: d.update(extra=1))
    assert any('check.json: does not follow check.schema.json' in x for x in problems_of(tree))


def test_the_schema_version_of_a_dictionary_must_follow_the_kits(tree):
    edit_dictionary(tree, 'version.json', lambda d: d.update(schema_version='0.2.0'))
    assert any('version.json: schema_version 0.2.0 is not supported by version.schema.json' in x for x in problems_of(tree))
    edit_dictionary(tree, 'version.json', lambda d: d.update(schema_version='0.1.7'))
    assert problems_of(tree) == []  # a patch version of the same minor is fine before 1.0
    assert sc.compatible((1, 0, 0), (1, 2, 5)) and not sc.compatible((1, 3, 0), (1, 2, 5))
    assert not sc.compatible((2, 0, 0), (1, 2, 5)) and not sc.compatible((1, 1, 0), (0, 1, 0))


def test_missing_required_dictionaries_and_bad_json(tree):
    (tree / 'packs' / 'toyclone' / 'spec' / 'version.json').unlink()
    assert 'toyclone: spec/version.json is missing' in problems_of(tree)
    (tree / 'packs' / 'toyclone' / 'spec' / 'enums.json').write_text('{', encoding='utf-8')
    assert any('enums.json: not JSON' in x for x in problems_of(tree))


def test_a_dictionary_of_the_packs_own_is_left_alone(tree):
    (tree / 'packs' / 'toyclone' / 'spec' / 'extra.json').write_text('{"free": true}', encoding='utf-8')
    assert problems_of(tree) == []


def test_duplicate_keys_are_reported_in_every_table(tree):
    def dup(d):
        for table in ('formats', 'regions', 'records', 'fields'):
            d[table].append(copy.deepcopy(d[table][0]))
    edit_dictionary(tree, 'fields.json', dup)
    edit_dictionary(tree, 'enums.json', lambda d: d['enums'].append(copy.deepcopy(d['enums'][0])))
    edit_dictionary(tree, 'undecoded.json', lambda d: d['ranges'].append(copy.deepcopy(d['ranges'][0])))
    edit_dictionary(tree, 'check.json', lambda d: (d['codes'].append(copy.deepcopy(d['codes'][0])),
                                                     d['rules'].append(copy.deepcopy(d['rules'][0]))))
    text = '\n'.join(problems_of(tree))
    for what in ('format', 'region', 'record', 'field', 'enum', 'undecoded range', 'check code', 'check rule'):
        assert '%s ' % what in text and 'is defined twice' in text, what
    edit_dictionary(tree, 'version.json', lambda d: d['models'].append(copy.deepcopy(d['models'][0])))
    assert any("model 'TC1A' is defined twice" in x for x in problems_of(tree))


def test_references_must_resolve(tree):
    def damage(d):
        d['regions'][0]['format'] = 'nope'
        d['regions'][1]['layouts'] = ['zz']
        d['regions'][2]['record'] = 'nope.rec'
        d['regions'][3]['parent'] = 'nope.region'
        d['regions'][4]['copy_of'] = 'tc_image.header'
        d['formats'][1]['embeds'] = 'nope'
        d['fields'][0]['record'] = 'nope.rec'
        d['fields'][5]['enum'] = 'nope.enum'
        d['fields'][6]['element'] = 'nope.el'
    edit_dictionary(tree, 'fields.json', damage)
    text = '\n'.join(problems_of(tree))
    for part in ('unknown format nope', 'has no layout zz', 'unknown record nope.rec', 'unknown parent nope.region',
                 'copy_of tc_image.header must be', 'embeds unknown nope', 'unknown enum nope.enum',
                 'unknown element record nope.el'):
        assert part in text, part


def test_field_rules(tree):
    def damage(d):
        by = {f['key']: f for f in d['fields']}
        by['tc.header.serial']['offset'] = 23                 # ends beyond the record
        by['tc.header.build']['type'] = 'tc_nope'              # nobody registers it
        by['tc.settings.scan_list']['count_from'] = 'tc.settings.squelch'   # has a doc_key
        by['tc.settings.squelch']['empty_text'] = 'x'          # not text
        by['tc.channel_b.base'].pop('element')                 # record without element
        by['tc.header.beep']['mask'] = 'zz'
        by['tc.settings.title']['union'] = {'tag': 'tc.header.serial', 'cases': [{'tag': 1, 'record': 'nope'}]}
    edit_dictionary(tree, 'fields.json', damage)
    text = '\n'.join(problems_of(tree))
    for part in ('ends at byte 27', 'type tc_nope is neither built in nor registered', 'count_from tc.settings.squelch needs',
                 'empty_text on a field that is not text', 'type record without element', 'bad mask zz',
                 'union tag tc.header.serial is not a field of the same record', 'unknown union record nope'):
        assert part in text, part


def test_a_registered_type_is_found_in_the_pack_source(tree):
    assert sc.registered_types(tree / 'packs' / 'toyclone') == {'tc_digits'}
    (tree / 'packs' / 'toyclone' / 'src' / 'digits.rs').write_text('// nothing\n', encoding='utf-8')
    assert any('type tc_digits is neither built in nor registered' in x for x in problems_of(tree))


def test_regions_must_tile_every_fixed_layout(tree):
    def shift(d):
        next(r for r in d['regions'] if r['key'] == 'tc_image.bitmaps')['offset'] = 25
    edit_dictionary(tree, 'fields.json', shift)
    assert any('gap or overlap before region tc_image.bitmaps' in x for x in problems_of(tree))

    def shrink(d):
        next(r for r in d['regions'] if r['key'] == 'tc_image.vendor')['size'] = 11
    edit_dictionary(tree, 'fields.json', lambda d: (d['regions'].__setitem__(slice(None), [r for r in d['regions']]),
                                                     None))
    save(tree / 'packs' / 'toyclone' / 'spec' / 'fields.json', load(ROOT / 'packs' / 'toyclone' / 'spec' / 'fields.json'))
    edit_dictionary(tree, 'fields.json', shrink)
    assert any('the regions end at 1733, the layout has 1734 bytes' in x for x in problems_of(tree))

    def drop(d):
        d['regions'][:] = [r for r in d['regions'] if r['format'] != 'tc_container']
    save(tree / 'packs' / 'toyclone' / 'spec' / 'fields.json', load(ROOT / 'packs' / 'toyclone' / 'spec' / 'fields.json'))
    edit_dictionary(tree, 'fields.json', drop)
    assert any('layout a has no regions' in x for x in problems_of(tree))


def test_undecoded_ranges_and_check_rules_must_resolve(tree):
    def damage_undecoded(d):
        d['ranges'][0]['regions'] = ['nope']
        d['ranges'][0]['field'] = 'nope.field'
        d['ranges'][0]['values_seen'] = ['00']
        d['ranges'][1]['format'] = 'nope'
    edit_dictionary(tree, 'undecoded.json', damage_undecoded)

    def damage_check(d):
        d['rules'][0]['code'] = 'not-a-code'
        d['rules'][1]['formats'] = ['nope']
    edit_dictionary(tree, 'check.json', damage_check)
    text = '\n'.join(problems_of(tree))
    for part in ('unknown region nope', 'unknown field nope.field', 'is not 12 bytes', 'unknown format nope',
                 'code not-a-code is not defined'):
        assert part in text, part


def test_spec_versions_and_models_must_agree(tree):
    edit_dictionary(tree, 'enums.json', lambda d: d.update(spec_version='9.9.9'))
    edit_dictionary(tree, 'version.json', lambda d: d.update(spec_version='8.8.8'))
    text = '\n'.join(problems_of(tree))
    assert 'enums.json: spec_version 9.9.9 differs from fields.json' in text
    assert 'version.json: spec_version 8.8.8 differs from fields.json' in text
    edit_dictionary(tree, 'version.json', lambda d: (d.update(spec_version='1.0.0'), d['models'].pop(0)))
    edit_dictionary(tree, 'enums.json', lambda d: d.update(spec_version='1.0.0'))
    assert any('names model TC1A, which version.json does not list' in x for x in problems_of(tree))


def test_conformance_documents_must_follow_their_schemas(tree):
    base = tree / 'conformance' / 'toyclone'
    f = base / 'check' / 'truncated.findings.json'
    doc = load(f)
    doc['findings'][0]['severity'] = 'fatal'
    save(f, doc)
    n = base / 'normalisation' / 'step_tie.json'
    doc = load(n)
    doc['schema_version'] = '0.9.0'
    save(n, doc)
    d = base / 'files' / 'image_a_empty.plain.json'
    doc = load(d)
    del doc['radio']
    save(d, doc)
    (base / 'files' / 'image_a_empty.lossless.json').write_text('not json', encoding='utf-8')
    text = '\n'.join(problems_of(tree))
    assert 'truncated.findings.json: does not follow findings.schema.json' in text
    assert 'step_tie.json: schema_version 0.9.0 is not supported by normalisation_case.schema.json' in text
    assert 'image_a_empty.plain.json: does not follow document.schema.json' in text
    assert 'image_a_empty.lossless.json: not JSON' in text


def test_a_repository_without_conformance_or_packs_is_fine(tmp_path):
    shutil.copytree(ROOT / 'spec' / 'schema', tmp_path / 'spec' / 'schema')
    problems, notes = sc.check(tmp_path)
    assert problems == [] and '0 packs, 0 conformance documents' in notes[0]


def test_kaitai_is_skipped_with_a_note_when_there_is_nothing_to_do(tree, monkeypatch):
    problems, notes = sc.check(tree, kaitai=True)
    assert problems == [] and 'kaitai: no .ksy files' in notes
    ksy = tree / 'packs' / 'toyclone' / 'spec' / 'a.ksy'
    ksy.write_text('meta:\n  id: a\n', encoding='utf-8')
    monkeypatch.setattr(sc.shutil, 'which', lambda name: None)
    problems, notes = sc.check(tree, kaitai=True)
    assert problems == [] and any('not installed (skipped)' in n for n in notes)


def test_kaitai_failures_are_reported(tree, monkeypatch):
    (tree / 'packs' / 'toyclone' / 'spec' / 'a.ksy').write_text('broken', encoding='utf-8')
    monkeypatch.setattr(sc.shutil, 'which', lambda name: '/bin/kaitai')

    class Done:
        returncode = 1
        stderr = 'syntax error'
    monkeypatch.setattr(sc.subprocess, 'run', lambda *a, **k: Done())
    problems, _ = sc.check(tree, kaitai=True)
    assert any('a.ksy: kaitai-struct-compiler -t python failed: syntax error' in x for x in problems)

    class Ok:
        returncode = 0
        stderr = ''
    monkeypatch.setattr(sc.subprocess, 'run', lambda *a, **k: Ok())
    assert sc.check(tree, kaitai=True)[0] == []


def test_a_protocol_dictionary_must_follow_its_schema(tree):
    assert problems_of(tree) == []
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(read_allowlist=[]))
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(tree))
    edit_dictionary(tree, 'protocol.json', lambda d: d.pop('read_allowlist'))
    assert problems_of(tree) == []
    edit_dictionary(tree, 'protocol.json', lambda d: d.pop('schema_version'))
    assert any('protocol.json: does not follow protocol.schema.json' in x and 'schema_version' in x
               for x in problems_of(tree))
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(schema_version='0.1.0'))
    assert any('protocol.json: schema_version 0.1.0 is not supported by protocol.schema.json' in x
               for x in problems_of(tree))


def test_protocol_references_and_block_ranges_are_checked(tree):
    def damage(d):
        d['steps'][0]['framing'] = 'nope'
        d['sequences'][0]['steps'].append('nowhere')
        d['framings'].append(copy.deepcopy(d['framings'][0]))
        d['block_plan']['read'] = [{'start': 0, 'length': 100}, {'start': 50, 'length': 10},
                                   {'start': 1700, 'length': 100}]
    edit_dictionary(tree, 'protocol.json', damage)
    found = problems_of(tree)
    for needle in ('names the unknown framing nope', 'names the unknown step nowhere', 'is defined twice',
                   'range at 50 overlaps', 'range at 1700 leaves the image'):
        assert any(needle in x for x in found), (needle, found)


def _entry(d, id_):
    for name in ('read_allowlist', 'write_set', 'deny'):
        for e in d.get(name, []):
            if e['id'] == id_:
                return e
    raise KeyError(id_)


def _gate_problem(tree, fn, id_, needle):
    edit_dictionary(tree, 'protocol.json', fn)
    found = problems_of(tree)
    want = 'toyclone/protocol.json: %s: ' % id_
    assert any(want in x and needle in x for x in found), (id_, needle, found)


def test_an_unknown_match_kind_is_refused(tree):
    _gate_problem(tree, lambda d: _entry(d, 'rd_ident').update(match={'kind': 'glob', 'bytes': '00'}), 'rd_ident',
                  'unknown match kind glob')


def test_an_unknown_predicate_is_refused(tree):
    _gate_problem(tree, lambda d: _entry(d, 'rd_block')['match']['where'].append({'field': 'kind', 'gt': 1}),
                  'rd_block', 'unknown predicate gt')


def test_an_undeclared_opt_in_is_refused(tree):
    _gate_problem(tree, lambda d: _entry(d, 'rd_live_get').update(opt_in='tc_nope'), 'rd_live_get',
                  'names the undeclared opt-in tc_nope')


def test_a_refinement_in_a_deny_entry_is_refused(tree):
    _gate_problem(tree, lambda d: _entry(d, 'dn_unlisted_set').update(refinement='tc_backlight_code'),
                  'dn_unlisted_set', 'a deny entry cannot carry refinement')


def test_an_except_id_that_is_not_an_allow_entry_is_refused(tree):
    _gate_problem(tree, lambda d: _entry(d, 'dn_unlisted_set')['except'].append('tc_diagnostics'), 'dn_unlisted_set',
                  'except names tc_diagnostics, which is not an allow entry')


def test_a_duplicate_id_across_the_gate_lists_is_refused(tree):
    _gate_problem(tree, lambda d: _entry(d, 'wr_end').update(id='rd_ident'), 'rd_ident', 'the id is used twice')
    _gate_problem(tree, lambda d: d['opt_ins'][0].update(id='dn_unlisted_set'), 'dn_unlisted_set',
                  'the id is used twice')


def test_an_undeclared_layout_or_field_is_refused(tree):
    _gate_problem(tree, lambda d: _entry(d, 'rd_block')['match'].update(layout='tc_nope'), 'rd_block',
                  'names the undeclared layout tc_nope')
    _gate_problem(tree, lambda d: _entry(d, 'wr_block')['match']['where'].append({'field': 'mode', 'equals': 1}),
                  'wr_block', 'the layout tc_block_data has no field mode')


@pytest.mark.parametrize('pattern', ['(?=VOL)VOL\\?\\r', '(VOL)\\1', '(?<!X)VOL'])
def test_a_regex_outside_the_portable_subset_is_refused(tree, pattern):
    _gate_problem(tree, lambda d: _entry(d, 'rd_live_get')['match'].update(pattern=pattern), 'rd_live_get',
                  'the regex is outside the portable subset')


def test_overlapping_policy_ranges_and_ranges_beyond_the_image_are_refused(tree):
    _gate_problem(tree, lambda d: d['image_policy']['preserved'][0].update(length=99), 'channels',
                  'the writable range overlaps the preserved range header')
    _gate_problem(tree, lambda d: d['image_policy']['writable'][1].update(length=37), 'trailer',
                  'the range 1698..1735 leaves the 1734-byte image')


# ---------------------------------------------------------------------------------------- usb settings (0.3.0)

def made_up_usb():
    """A made-up usb object: ids and endpoints are guesses [?] and name no device."""
    return {'match': {'vendor_id': 0x1234, 'product_id': 0x5678}, 'interface': 0, 'endpoint_out': 0x02,
            'endpoint_in': 0x81, 'in_buffer_size': 64, 'send_timeout_ms': 500, 'recv_timeout_ms': 500,
            'zero_length_packets': True, 'reset_on_start': False,
            'reenumeration': {'attempts': 3, 'interval_ms': 200}, 'evidence': '?', 'source': ['capture']}


def with_usb(tree, edit=lambda u: None):
    usb = made_up_usb()
    edit(usb)
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(usb=usb))
    return problems_of(tree)


def test_toyclone_declares_0_3_2_and_has_no_usb_object(tree):
    doc = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert doc['schema_version'] == '0.3.2' and 'usb' not in doc


def test_a_valid_usb_object_passes(tree):
    assert with_usb(tree) == []


@pytest.mark.parametrize('edit, member', [
    (lambda u: u.update(endpoint_in=0x01), 'endpoint_in'),
    (lambda u: u.update(endpoint_out=0x82), 'endpoint_out'),
    (lambda u: u['match'].update(vendor_id=70000), 'vendor_id'),
    (lambda u: u.update(surprise=1), 'surprise'),
    (lambda u: u.update(in_buffer_size=0), 'in_buffer_size'),
])
def test_a_bad_usb_object_names_usb_and_the_member(tree, edit, member):
    found = with_usb(tree, edit)
    assert any('usb' in x and member in x for x in found), found


def test_the_explicit_usb_check_names_each_member():
    found = []
    sc.check_usb({'endpoint_out': 0x82, 'endpoint_in': 0x01, 'in_buffer_size': 0}, 'p', found)
    sc.check_usb({'endpoint_out': 0x80, 'endpoint_in': 0x80}, 'p', found)
    sc.check_usb({'endpoint_out': True}, 'p', found)
    sc.check_usb(None, 'p', found)
    text = '\n'.join(found)
    for part in ('usb.endpoint_out 0x82 must have the direction bit clear',
                 'usb.endpoint_in 0x01 must have the direction bit set',
                 'usb.in_buffer_size must be at least 1', 'usb.endpoint_out 0x80 has an endpoint number outside 1..15'):
        assert part in text, part


def test_a_0_2_0_protocol_dictionary_is_not_supported(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(schema_version='0.2.0'))
    assert any('protocol.json: schema_version 0.2.0 is not supported by protocol.schema.json 0.3.2' in x
               for x in problems_of(tree))


def test_a_protocol_needs_a_serial_transport_or_usb_settings(tree):
    """Schema 0.3.1: `transport` is optional when `usb` is present; with neither the schema refuses the file."""
    toyclone = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert 'transport' in toyclone and 'usb' not in toyclone
    edit_dictionary(tree, 'protocol.json', lambda d: (d.pop('transport'), d.pop('rate_search')))
    found = problems_of(tree)
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in found), found
    # usb alone is enough (without a rate search, which needs a serial transport)
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(usb=load(ROOT / 'packs' / 'toypacket' / 'spec'
                                                                       / 'protocol.json')['usb']))
    assert problems_of(tree) == []


def test_a_packet_sequence_is_a_valid_kind_and_an_unknown_kind_is_not(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d['sequences'][0].update(kind='packet'))
    assert problems_of(tree) == []
    edit_dictionary(tree, 'protocol.json', lambda d: d['sequences'][0].update(kind='stream'))
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(tree))


# ------------------------------------------------------------------------ rate search and rate change (0.3.2)

def test_the_0_3_0_and_0_3_1_dictionaries_still_pass(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(schema_version='0.3.0'))
    assert problems_of(tree) == []
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(schema_version='0.3.1'))
    assert problems_of(tree) == []


def rate_problems(tree, fn):
    edit_dictionary(tree, 'protocol.json', fn)
    return [x for x in problems_of(tree) if 'protocol.json' in x]


def test_a_probe_that_names_no_sequence_is_refused(tree):
    found = rate_problems(tree, lambda d: d['rate_search'].update(probe='nope'))
    assert found == ['toyclone/protocol.json: rate_search: probe nope names no sequence'], found


def test_a_probe_sequence_must_start_with_the_ident(tree):
    found = rate_problems(tree, lambda d: d['rate_search'].update(probe='live_get'))
    assert found == ['toyclone/protocol.json: rate_search: the probe sequence live_get does not start with the step '
                     'ident'], found


def test_a_rate_search_needs_a_serial_transport(tree):
    usb = load(ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json')['usb']
    found = rate_problems(tree, lambda d: (d.pop('transport'), d.update(usb=usb)))
    assert found == ['toyclone/protocol.json: rate_search: a rate search needs a serial transport'], found


def test_a_rate_search_has_at_most_sixteen_candidates(tree):
    found = rate_problems(tree, lambda d: d['rate_search'].update(rates=[1200 * n for n in range(1, 18)]))
    assert found == ['toyclone/protocol.json: rate_search: rates has 17 candidates, at most 16 are allowed'], found
    assert rate_problems(tree, lambda d: d['rate_search'].update(rates=[1200 * n for n in range(1, 17)])) == []


def test_a_sequence_with_the_rate_change_step_needs_the_rate_change_object(tree):
    found = rate_problems(tree, lambda d: d.pop('rate_change'))
    assert found == ['toyclone/protocol.json: sequence clone_read_rate uses the step rate_change, but the file has '
                     'no rate_change object',
                     'toyclone/protocol.json: sequence clone_write_rate uses the step rate_change, but the file has '
                     'no rate_change object'], found


def test_a_rate_change_that_names_no_step_is_refused(tree):
    found = rate_problems(tree, lambda d: d['rate_change'].update(step='nope'))
    assert found == ['toyclone/protocol.json: rate_change: step nope names no step'], found


@pytest.mark.parametrize('edit', [
    lambda d: d['rate_search'].update(rates=[]),
    lambda d: d['rate_search'].update(rates=[19200, 19200]),
    lambda d: d['rate_search'].update(attempts=11),
    lambda d: d['rate_search'].update(attempts=0),
    lambda d: d['rate_search'].update(pause_ms=-1),
    lambda d: d['rate_change'].update(rate=0),
    lambda d: d['rate_change'].update(surprise=1),
])
def test_the_schema_bounds_of_the_rate_objects(tree, edit):
    found = rate_problems(tree, edit)
    assert any('does not follow protocol.schema.json' in x for x in found), found


def test_the_explicit_rate_check_skips_what_the_schema_refuses():
    found = []
    sc.check_rates({'rate_search': 'x', 'rate_change': 'y', 'sequences': [{'key': 'a', 'steps': ['ident']}]}, 'p',
                   found)
    assert found == []
