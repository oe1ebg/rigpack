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
    shutil.copytree(ROOT / 'spec' / 'dictionary', tmp_path / 'spec' / 'dictionary')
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


def test_the_toypacket_dictionaries_pass_and_declare_the_usb_protocol_with_ports(tmp_path):
    shutil.copytree(ROOT / 'spec' / 'schema', tmp_path / 'spec' / 'schema')
    shutil.copytree(ROOT / 'spec' / 'dictionary', tmp_path / 'spec' / 'dictionary')
    shutil.copytree(ROOT / 'packs' / 'toypacket', tmp_path / 'packs' / 'toypacket',
                    ignore=shutil.ignore_patterns('target', 'tests'))
    assert problems_of(tmp_path) == []
    proto = load(tmp_path / 'packs' / 'toypacket' / 'spec' / 'protocol.json')
    assert proto['schema_version'] == '1.2.0' and 'usb' in proto and 'transport' not in proto
    assert [r['class'] for r in proto['ports']] == ['excluded']


def test_main_returns_the_exit_code(tree, capsys):
    assert sc.main(['--root', str(tree)]) == 0
    assert 'spec check: ok' in capsys.readouterr().out
    edit_dictionary(tree, 'enums.json', lambda d: d['enums'][0].pop('values'))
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
    doc['x-schema-version'] = '1.0.1'
    doc['description'] = 'changed'
    save(p, doc)
    problems = problems_of(tree)
    assert any('enums.schema.json: x-schema-version is 1.0.1, versions.json says' in x for x in problems), problems
    # the version is recorded in versions.json, but the sha256 is the old one
    table_path = tree / 'spec' / 'schema' / 'versions.json'
    table = load(table_path)
    table['schemas']['enums.schema.json']['version'] = '1.0.1'
    save(table_path, table)
    assert any('enums.schema.json: the schema changed without a version bump' in x for x in problems_of(tree))
    # a correct bump passes (and the dictionaries still follow the same minor)
    import hashlib
    table['schemas']['enums.schema.json']['sha256'] = hashlib.sha256(p.read_bytes()).hexdigest()
    save(table_path, table)
    assert problems_of(tree) == []


def test_a_changed_byte_of_a_new_schema_without_a_version_bump_fails(tree):
    p = tree / 'spec' / 'schema' / 'diff.schema.json'
    p.write_text(p.read_text(encoding='utf-8').replace('The result of', 'The Result of', 1), encoding='utf-8')
    problems = problems_of(tree)
    assert any('diff.schema.json: the schema changed without a version bump' in x for x in problems), problems


def test_the_binding_api_dictionary_is_checked(tree):
    path = tree / 'spec' / 'dictionary' / 'binding_api.json'
    assert problems_of(tree) == []
    doc = load(path)
    doc['unknown_key'] = 1
    save(path, doc)
    assert any('binding_api.json: does not follow binding_api.schema.json' in x for x in problems_of(tree))
    doc = load(ROOT / 'spec' / 'dictionary' / 'binding_api.json')
    doc['schema_version'] = '0.2.0'
    save(path, doc)
    assert any('binding_api.json: schema_version 0.2.0 is not supported' in x for x in problems_of(tree))
    path.write_text('{', encoding='utf-8')
    assert any('binding_api.json: not JSON' in x for x in problems_of(tree))
    path.unlink()
    assert any('spec/dictionary/binding_api.json is missing' in x for x in problems_of(tree))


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
    assert any('version.json: schema_version 0.1.7 is not supported by version.schema.json 1.0.0' in x
               for x in problems_of(tree))  # a 0.x dictionary is refused by the 1.0.0 kit
    edit_dictionary(tree, 'version.json', lambda d: d.update(schema_version='1.0.7'))
    assert problems_of(tree) == []  # a patch version of the same minor is fine
    edit_dictionary(tree, 'version.json', lambda d: d.update(schema_version='1.1.0'))
    assert any('schema_version 1.1.0 is not supported' in x for x in problems_of(tree))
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


def test_api_edit_cases_must_follow_their_schema(tree):
    case = tree / 'conformance' / 'toyclone' / 'api_edits' / 'set_in_place.json'
    assert problems_of(tree) == []
    doc = load(case)
    doc['call']['fn'] = 'channels_move'
    save(case, doc)
    assert any('set_in_place.json: does not follow api_edit_case.schema.json' in x for x in problems_of(tree))
    doc['call']['fn'] = 'channels_set'
    doc['schema_version'] = '0.9.0'
    save(case, doc)
    assert any('set_in_place.json: schema_version 0.9.0 is not supported by api_edit_case.schema.json' in x
               for x in problems_of(tree))


def test_lookup_cases_must_follow_their_schema(tree):
    case = tree / 'conformance' / 'toyclone' / 'lookup' / 'lookup_hit.json'
    assert problems_of(tree) == []
    doc = load(case)
    doc['call']['fn'] = 'dict_find'
    save(case, doc)
    assert any('lookup_hit.json: does not follow lookup_case.schema.json' in x for x in problems_of(tree))
    doc['call']['fn'] = 'dict_lookup'
    doc['schema_version'] = '0.9.0'
    save(case, doc)
    assert any('lookup_hit.json: schema_version 0.9.0 is not supported by lookup_case.schema.json' in x
               for x in problems_of(tree))


def test_ui_e2e_cases_must_follow_their_schema(tree):
    case = tree / 'conformance' / 'toyclone' / 'ui_e2e' / 'channel_and_setting.json'
    assert problems_of(tree) == []
    doc = load(case)
    del doc['edits']
    save(case, doc)
    assert any('channel_and_setting.json: does not follow ui_e2e_case.schema.json' in x for x in problems_of(tree))
    doc['edits'] = [{'fn': 'channels_set', 'list': 'tc.channels', 'slot': 1, 'values': {}}]
    doc['schema_version'] = '0.9.0'
    save(case, doc)
    assert any('channel_and_setting.json: schema_version 0.9.0 is not supported by ui_e2e_case.schema.json' in x
               for x in problems_of(tree))


def test_the_expected_document_of_a_ui_e2e_case_follows_the_document_schema(tree):
    path = tree / 'conformance' / 'toyclone' / 'ui_e2e' / 'channel_and_setting.lossless.json'
    doc = load(path)
    assert problems_of(tree) == []
    doc.pop('source', None)
    doc['unexpected_top_level'] = 1
    save(path, doc)
    problems = problems_of(tree)
    assert any('channel_and_setting.lossless.json: does not follow document.schema.json' in x for x in problems)
    assert not any('ui_e2e_case.schema.json' in x for x in problems)


def test_the_binding_api_shells_must_name_known_shells(tree):
    path = tree / 'spec' / 'dictionary' / 'binding_api.json'
    doc = load(path)
    doc['functions']['channels_get']['shells'] = ['fortran']
    save(path, doc)
    assert any('binding_api.json: does not follow binding_api.schema.json' in x for x in problems_of(tree))


def test_a_repository_without_conformance_or_packs_is_fine(tmp_path):
    shutil.copytree(ROOT / 'spec' / 'schema', tmp_path / 'spec' / 'schema')
    shutil.copytree(ROOT / 'spec' / 'dictionary', tmp_path / 'spec' / 'dictionary')
    problems, notes = sc.check(tmp_path)
    assert problems == [] and '0 packs, 0 conformance documents' in notes[0]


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


def test_toyclone_declares_0_3_9_with_a_usb_object_a_vendor_table_partial_write_ports_and_a_purge_sequence(tree):
    doc = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert doc['schema_version'] == '1.0.0'
    purged = [q for q in doc['sequences'] if 'purge' in q]
    assert [q['key'] for q in purged] == ['clone_read_purge']
    assert purged[0]['purge']['after_open'] is True and purged[0]['purge']['window_ms'] == 20
    assert purged[0]['purge']['reset'] == {'settle_ms': 40} and purged[0]['purge']['evidence'] == '?'
    assert [r['class'] for r in doc['ports']] == ['programming'] and doc['transport']['flow_control'] == 'none'
    assert doc['block_plan']['partial_write'] is True
    assert doc['usb']['in_header_bytes'] > 0 and doc['vendor_control']['requests'] and doc['vendor_control']['deny']
    assert any('opt_in' in e for e in doc['vendor_control']['requests'])


# ------------------------------------------------------------------------ vendor control table (0.3.3)

def test_a_dictionary_without_the_vendor_control_table_still_passes(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: (d.pop('vendor_control'), d['usb'].pop('in_header_bytes')))
    assert problems_of(tree) == []


@pytest.mark.parametrize('edit', [
    lambda v: v['requests'][0].update(direction='both'),
    lambda v: v['requests'][0].update(request=256),
    lambda v: v['requests'][0].update(value={'lo': 0}),
    lambda v: v['requests'][0].update(index=70000),
    lambda v: v['requests'][0].update(length={'min': 0, 'max': 65536}),
    lambda v: v['requests'][0].update(paths=['erase']),
    lambda v: v['requests'][0].pop('paths'),
    lambda v: v['deny'][0].update(paths=['read']),
    lambda v: v['deny'][0].update(opt_in='tc_bridge_diag'),
    lambda v: v.update(requests=[]),
])
def test_a_vendor_table_of_the_wrong_shape_does_not_follow_the_schema(tree, edit):
    edit_dictionary(tree, 'protocol.json', lambda d: edit(d['vendor_control']))
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(tree))


def test_a_negative_in_header_does_not_follow_the_schema(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d['usb'].update(in_header_bytes=-1))
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(tree))


def test_a_valid_usb_object_passes(tree):
    assert with_usb(tree) == []


@pytest.mark.parametrize('edit, member', [
    (lambda u: u.update(endpoint_in=0x100), 'endpoint_in'),
    (lambda u: u.update(endpoint_out=-1), 'endpoint_out'),
    (lambda u: u['match'].update(vendor_id=70000), 'vendor_id'),
    (lambda u: u.update(surprise=1), 'surprise'),
    (lambda u: u.update(in_buffer_size=0), 'in_buffer_size'),
])
def test_a_bad_usb_object_names_usb_and_the_member(tree, edit, member):
    found = with_usb(tree, edit)
    assert any('usb' in x and member in x for x in found), found


def test_toyclone_declares_timing_and_retry_on_its_made_up_sequences_and_the_schema_refuses_unknown_members(tree):
    doc = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    timed = {q['key']: q for q in doc['sequences'] if 'timing' in q or 'retry' in q}
    assert sorted(timed) == ['clone_read_timed', 'clone_write_timed', 'live_set_paced']
    read = timed['clone_read_timed']
    assert read['timing']['first_answer_ms'] == 1500 and read['timing']['scale_timeouts'] is True
    assert read['retry']['block_read'] == {'limit': 2, 'window_ms': 20, 'pause_ms': 50}
    assert read['retry']['repeated_start'] == {'limit': 2}
    assert timed['clone_write_timed']['timing']['before_end_ms'] == 30
    assert timed['live_set_paced']['timing']['between_sets_ms'] == 20
    assert all(q[k]['evidence'] == '?' for q in timed.values() for k in ('timing', 'retry') if k in q)
    assert problems_of(tree) == []

    def add(key, member):
        def edit(d):
            next(q for q in d['sequences'] if q['key'] == 'clone_read_timed')[key]['bogus'] = member
        return edit

    for key in ('timing', 'retry'):
        edit_dictionary(tree, 'protocol.json', add(key, 1))
        assert any('bogus' in x for x in problems_of(tree)), key
        edit_dictionary(tree, 'protocol.json', lambda d, key=key: next(
            q for q in d['sequences'] if q['key'] == 'clone_read_timed')[key].pop('bogus'))
    edit_dictionary(tree, 'protocol.json', lambda d: next(
        q for q in d['sequences'] if q['key'] == 'clone_read_timed')['retry']['block_read'].update(extra=1))
    assert any('extra' in x for x in problems_of(tree))


def test_a_0_2_0_protocol_dictionary_is_not_supported(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(schema_version='0.2.0'))
    assert any('protocol.json: schema_version 0.2.0 is not supported by protocol.schema.json 1.3.0' in x
               for x in problems_of(tree))


def test_a_protocol_needs_a_serial_transport_or_usb_settings(tree):
    """Schema 0.3.1: `transport` is optional when `usb` is present; with neither the schema refuses the file."""
    toyclone = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert 'transport' in toyclone and 'usb' in toyclone
    edit_dictionary(tree, 'protocol.json', lambda d: (d.pop('transport'), d.pop('rate_search'), d.pop('usb')))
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

def test_the_0_3_0_and_0_3_1_dictionaries_are_refused_by_the_1_0_0_kit(tree):
    for declared in ('0.3.0', '0.3.1'):
        edit_dictionary(tree, 'protocol.json', lambda d: d.update(schema_version=declared))
        assert any('schema_version %s is not supported by protocol.schema.json 1.3.0' % declared in x
                   for x in problems_of(tree))


def rate_problems(tree, fn):
    edit_dictionary(tree, 'protocol.json', fn)
    return [x for x in problems_of(tree) if 'protocol.json' in x]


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




# ------------------------------------------------------------------------------------- the bump rule before 1.0

def bump(tree, name, new_version):
    """Edit one schema's x-schema-version and record the new version and sha256 in versions.json (one edit)."""
    import hashlib
    p = tree / 'spec' / 'schema' / name
    doc = load(p)
    doc['x-schema-version'] = new_version
    save(p, doc)
    table_path = tree / 'spec' / 'schema' / 'versions.json'
    table = load(table_path)
    table['schemas'][name]['version'] = new_version
    table['schemas'][name]['sha256'] = hashlib.sha256(p.read_bytes()).hexdigest()
    save(table_path, table)


def test_a_patch_bump_with_a_matching_row_passes(tree):
    kit = sc.semver(load(tree / 'spec' / 'schema' / 'enums.schema.json')['x-schema-version'])
    bump(tree, 'enums.schema.json', '%d.%d.%d' % (kit[0], kit[1], kit[2] + 1))
    assert problems_of(tree) == []


def test_a_minor_bump_after_one_point_zero_keeps_the_dictionaries_at_the_old_minor(tree):
    kit = sc.semver(load(tree / 'spec' / 'schema' / 'enums.schema.json')['x-schema-version'])
    bump(tree, 'enums.schema.json', '%d.%d.0' % (kit[0], kit[1] + 1))
    assert problems_of(tree) == []


def test_a_major_bump_fails_every_dictionary_at_the_old_major(tree):
    kit = sc.semver(load(tree / 'spec' / 'schema' / 'enums.schema.json')['x-schema-version'])
    bump(tree, 'enums.schema.json', '%d.0.0' % (kit[0] + 1))
    found = problems_of(tree)
    assert found and all('is not supported by' in x for x in found), found
    assert any('enums.json' in x for x in found)


# ---------------------------------------------------------------------------------------- F18, F19 (ADR 0018)

def test_the_conversion_dictionary_is_validated_against_its_schema(tree):
    assert problems_of(tree) == []
    assert (tree / 'packs' / 'toyclone' / 'spec' / 'conversion.json').is_file()
    edit_dictionary(tree, 'conversion.json', lambda d: d['rules'][0].pop('target'))
    problems = problems_of(tree)
    assert any('conversion.json' in p and 'conversion.schema.json' in p for p in problems)


def test_the_conversion_schema_is_versioned_and_a_change_needs_a_bump(tree):
    versions = load(tree / 'spec' / 'schema' / 'versions.json')['schemas']
    assert versions['conversion.schema.json']['version'] == '1.1.0'
    assert versions['fields.schema.json']['version'] == '1.5.0'
    p = tree / 'spec' / 'schema' / 'conversion.schema.json'
    schema = load(p)
    schema['description'] += ' (changed)'
    save(p, schema)
    assert any('conversion.schema.json' in x and 'without a version bump' in x for x in problems_of(tree))


def _conversion_problems(tree, edit, version='1.1.0'):
    edit_dictionary(tree, 'conversion.json', lambda d: (d.update(schema_version=version), edit(d['rules'][0])))
    return problems_of(tree)


NUMBER_MAP = {'list': 'channels', 'source_key': 'n', 'target_key': 'n', 'ranges': [{'from': 200, 'count': 20, 'to': 999}]}
TARGET = {'to': 'tc.channel_a.rx', 'to_path': 'channels[].rx_hz'}
SIGNED = {'from': 'channels[].rx_hz', 'plus': 'channels[].offset_khz', 'sign_by': 'channels[].mode', 'sign_map': {'-': 'minus'}}


@pytest.mark.parametrize('members', [
    {'number_map': [NUMBER_MAP, dict(NUMBER_MAP, list='edges', note='number {value} left out')]},
    # the loader refuses a count below 1 and an empty character set, so that the error can name the rule
    {'number_map': [dict(NUMBER_MAP, ranges=[{'from': 0, 'count': 0, 'to': 0}])]},
    {'constants': [dict(TARGET, value=1)]},
    {'fixed_entries': [{'list': 'home', 'entry': {'n': 1}}]},
    {'calculated': [dict(TARGET, sources=[SIGNED, {'from': 'a', 'minus': 600}, {'from': 'a'}], note='no value')]},
    {'filters': [{'path': 'channels[].rx_hz', 'min': 1, 'max': 2}, {'path': 'channels[].rx_hz', 'max': 2},
                 {'path': 'channels[].mode', 'in': ['a'], 'note': 'mode {value}'}, {'path': 'channels[].mode', 'equals': 'a'}]},
    {'fields': [dict(TARGET, **{'from': 'channels[].name', 'text': {'upper': True, 'charset': '', 'note': 'changed'}})]},
    {'fields': [dict(TARGET, **{'from': 'channels[].mode', 'enum_map': {}, 'enum_fallback': 'x', 'enum_note': 'y'})]},
])
def test_a_conversion_rule_takes_the_parts_of_schema_1_1_0(tree, members):
    assert _conversion_problems(tree, lambda r: r.update(members)) == []


@pytest.mark.parametrize('members', [
    {'number_map': NUMBER_MAP}, {'number_map': [dict(NUMBER_MAP, ranges=[])]}, {'number_map': [dict(NUMBER_MAP, list='a[]')]},
    {'constants': [TARGET]}, {'fixed_entries': [{'list': 'home'}]}, {'calculated': [dict(TARGET, sources=[])]},
    {'calculated': [dict(TARGET, sources=[{'from': 'a', 'plus': 1, 'minus': 1}])]},
    {'calculated': [dict(TARGET, sources=[{'from': 'a', 'plus': 1.5}])]},
    {'calculated': [dict(TARGET, sources=[{'from': 'a', 'minus': 1, 'sign_by': 'b', 'sign_map': {}}])]},
    {'calculated': [dict(TARGET, sources=[{'from': 'a', 'plus': 1, 'sign_by': 'b'}])]},
    {'calculated': [dict(TARGET, sources=[dict(SIGNED, sign_map={'-': '-'})])]},
    {'filters': [{'path': 'a[].b'}]}, {'filters': [{'path': 'a[].b', 'equals': 1, 'min': 1}]},
    {'filters': [{'path': 'a[].b', 'in': [1], 'max': 1}]}, {'filters': [{'path': 'a[].b', 'in': []}]},
    {'fields': [dict(TARGET, **{'from': 'a', 'text': {}})]}, {'fields': [dict(TARGET, **{'from': 'a', 'enum_note': 'y'})]},
    {'number_maps': [NUMBER_MAP]},
])
def test_a_conversion_rule_with_a_wrong_part_does_not_follow_the_schema(tree, members):
    assert any('conversion.json: does not follow conversion.schema.json' in x
               for x in _conversion_problems(tree, lambda r: r.update(members)))


def test_a_1_0_0_conversion_dictionary_stays_valid_unchanged(tree):
    def old(d):
        d['schema_version'] = '1.0.0'
        d['rules'] = [r for r in d['rules'] if r['key'] not in ('image_numbered', 'image_fallback')]
    edit_dictionary(tree, 'conversion.json', old)
    assert problems_of(tree) == []


def test_a_field_with_a_default_and_a_default_param_does_not_follow_the_schema(tree):
    def both(d):
        f = next(x for x in d['fields'] if x['key'] == 'tc.header.firmware')
        f['default_param'] = 'firmware'
    edit_dictionary(tree, 'fields.json', both)
    assert any('fields.json' in p and 'fields.schema.json' in p for p in problems_of(tree))


@pytest.mark.parametrize('fill', ['5A', '0x5', '0x5AA', 90])
def test_a_fill_that_is_not_0xnn_does_not_follow_the_schema(tree, fill):
    def bad(d):
        next(r for r in d['regions'] if r['key'] == 'tc_image.spare')['fill'] = fill
    edit_dictionary(tree, 'fields.json', bad)
    assert any('fields.schema.json' in p for p in problems_of(tree))


def test_a_dictionary_that_uses_no_optional_key_passes(tree):
    def old(d):
        for f in d['fields']:
            f.pop('default', None)
            f.pop('default_param', None)
        for r in d['regions']:
            r.pop('fill', None)
        for x in d['formats']:
            x.pop('build_from_defaults', None)
    edit_dictionary(tree, 'fields.json', old)
    assert problems_of(tree) == []


# ------------------------------------------------------------------------ port rules and flow control (0.3.5)

def test_a_dictionary_without_ports_and_flow_control_still_passes(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: (d.pop('ports'), d['transport'].pop('flow_control')))
    assert problems_of(tree) == []


@pytest.mark.parametrize('edit', [
    lambda r: r.update(match={}),
    lambda r: r['match'].update(surprise='x'),
    lambda r: r['match'].update(usb_vendor='12'),
    lambda r: r['match'].update(usb_vendor='zzzz'),
    lambda r: r['match'].update(usb_product='12345'),
    lambda r: r['match'].update(name_pattern=''),
    lambda r: r['match'].update(description_contains=''),
    lambda r: r.update(**{'class': 'maybe'}),
    lambda r: r.pop('reason'),
    lambda r: r.update(reason=''),
    lambda r: r.pop('evidence'),
    lambda r: r.pop('source'),
    lambda r: r.update(surprise=1),
])
def test_a_port_rule_of_the_wrong_shape_does_not_follow_the_schema(tree, edit):
    edit_dictionary(tree, 'protocol.json', lambda d: edit(d['ports'][0]))
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(tree))


def test_an_empty_ports_array_does_not_follow_the_schema(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(ports=[]))
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(tree))


@pytest.mark.parametrize('value, ok', [('none', True), ('software', True), ('hardware', True), ('xon', False)])
def test_flow_control_is_one_of_none_software_and_hardware(tree, value, ok):
    edit_dictionary(tree, 'protocol.json', lambda d: d['transport'].update(flow_control=value))
    assert (problems_of(tree) == []) is ok


# ------------------------------------------------------------------------ padding and read_growth (0.3.6)

@pytest.fixture()
def packet_tree(tmp_path):
    """A copy of the schemas and the toypacket pack (spec only)."""
    shutil.copytree(ROOT / 'spec' / 'schema', tmp_path / 'spec' / 'schema')
    shutil.copytree(ROOT / 'spec' / 'dictionary', tmp_path / 'spec' / 'dictionary')
    shutil.copytree(ROOT / 'packs' / 'toypacket', tmp_path / 'packs' / 'toypacket',
                    ignore=shutil.ignore_patterns('target', 'tests'))
    return tmp_path


def edit_packet(tree, fn):
    p = tree / 'packs' / 'toypacket' / 'spec' / 'protocol.json'
    doc = load(p)
    fn(doc)
    save(p, doc)


def test_toyclone_without_the_0_3_6_members_still_passes(tree):
    doc = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert doc['schema_version'] == '1.0.0' and 'read_growth' not in doc['block_plan']
    assert all('padding' not in f for f in doc['framings'])
    assert problems_of(tree) == []


def test_toypacket_declares_padding_and_read_growth_at_0_3_6(packet_tree):
    doc = load(packet_tree / 'packs' / 'toypacket' / 'spec' / 'protocol.json')
    assert doc['schema_version'] == '1.2.0'
    assert any('padding' in f for f in doc['framings']) and 'read_growth' in doc['block_plan']
    assert problems_of(packet_tree) == []


def test_toypacket_declares_an_observed_endpoint_at_0_3_7(packet_tree):
    doc = load(packet_tree / 'packs' / 'toypacket' / 'spec' / 'protocol.json')
    assert doc['usb']['observed_endpoint_in'] == 131 and doc['usb']['observed_endpoint_in'] != doc['usb']['endpoint_in']


@pytest.mark.parametrize('value', [0, 2, 128, 144, 255, -1, '131'])
def test_an_observed_endpoint_outside_the_in_range_is_refused(packet_tree, value):
    edit_packet(packet_tree, lambda d: d['usb'].update(observed_endpoint_in=value))
    assert problems_of(packet_tree) != []


def _padded(d):
    return next(f for f in d['framings'] if 'padding' in f)


@pytest.mark.parametrize('edit', [
    lambda d: _padded(d)['padding'].update(surprise=1),
    lambda d: _padded(d)['padding'].update(idle_ms=0),
    lambda d: _padded(d)['padding'].update(max_padding=0),
    lambda d: _padded(d)['padding'].pop('idle_ms'),
    lambda d: d['block_plan']['read_growth'].update(size_width=3),
    lambda d: d['block_plan']['read_growth'].update(min_size=-1),
    lambda d: d['block_plan']['read_growth'].update(max_size=0),
    lambda d: d['block_plan']['read_growth'].update(block_size=0),
    lambda d: d['block_plan']['read_growth'].update(byte_order='middle'),
    lambda d: d['block_plan']['read_growth'].update(surprise=1),
    lambda d: d['block_plan']['read_growth'].pop('size_offset'),
])
def test_a_padding_or_read_growth_of_the_wrong_shape_does_not_follow_the_schema(packet_tree, edit):
    edit_packet(packet_tree, edit)
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(packet_tree))


def test_padding_on_a_framing_of_another_kind_does_not_follow_the_schema(packet_tree):
    def add(d):
        f = d['framings'][0]
        for k in ('length_offset', 'length_width', 'byte_order', 'adjust'):
            f.pop(k)
        f.update(kind='terminator', terminator='0d', max_length=8, padding={'idle_ms': 5, 'max_padding': 1})
    edit_packet(packet_tree, add)
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(packet_tree))


# ------------------------------------------------------------------------ foreign capture import (P37)

def test_the_capture_import_schema_is_versioned_and_its_usb_fixtures_are_validated(tree):
    versions = load(tree / 'spec' / 'schema' / 'versions.json')['schemas']
    assert versions['capture_import.schema.json']['version'] == '1.0.0'
    assert versions['cli_results.schema.json']['version'] == '1.3.0'
    assert problems_of(tree) == []
    p = tree / 'spec' / 'schema' / 'capture_import.schema.json'
    schema = load(p)
    assert schema['x-wire-log'] == {'host_token': '>', 'radio_token': '<', 'comment_prefix': '#'}
    schema['description'] += ' (changed)'
    save(p, schema)
    assert any('capture_import.schema.json' in x and 'without a version bump' in x for x in problems_of(tree))


def test_a_damaged_usb_capture_or_expected_result_is_refused(tree):
    d = tree / 'conformance' / 'toyclone' / 'capture_import'
    cap = d / 'full_read.usb.json'
    doc = load(cap)
    doc['records'][0].pop('setup')
    del doc['records'][1]['data']
    save(cap, doc)
    assert any('full_read.usb.json' in x and 'capture_import.schema.json' in x for x in problems_of(tree))
    cap.write_text(json.dumps(dict(load(d / 'missing_answer.usb.json'), schema_version='0.2.0')), encoding='utf-8')
    assert any('full_read.usb.json' in x and 'schema_version 0.2.0' in x for x in problems_of(tree))
    exp = d / 'full_read.wire.expected.json'
    doc = load(exp)
    doc['compare']['rows'][0]['verdict'] = 'maybe'
    save(exp, doc)
    assert any('full_read.wire.expected.json' in x for x in problems_of(tree))


def test_toyclone_declares_generations_a_minimum_and_a_variant_query_and_the_schema_refuses_unknown_members(tree):
    doc = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert doc['minimum_firmware']['version'] == '0.90'
    assert [(g['key'], g['threshold']) for g in doc['generations']] == [('g1', '0.90'), ('g2', '2.00')]
    q = doc['variant_query']
    assert q['entry'] == 'rd_variant' and q['models'] == ['TC1B'] and len(q['error_replies']) == 1
    assert all(x['evidence'] == '?' for x in [doc['minimum_firmware'], q, *doc['generations']])
    assert problems_of(tree) == []
    for key, edit in {
        'minimum_firmware': lambda d: d['minimum_firmware'].update(bogus=1),
        'generations': lambda d: d['generations'][0].update(bogus=1),
        'variant_query': lambda d: d['variant_query'].update(bogus=1),
        'error_replies': lambda d: d['variant_query']['error_replies'][0].update(bogus=1),
    }.items():
        edit_dictionary(tree, 'protocol.json', edit)
        assert any('bogus' in x for x in problems_of(tree)), key
        edit_dictionary(tree, 'protocol.json', lambda d: [
            o.pop('bogus', None) for o in (d['minimum_firmware'], d['generations'][0], d['variant_query'],
                                           d['variant_query']['error_replies'][0])])
    edit_dictionary(tree, 'protocol.json', lambda d: d['variant_query']['error_replies'][0].update(reply='zz'))
    assert any('reply' in x for x in problems_of(tree))


def test_toyclone_declares_the_live_set_options_of_one_model_at_0_3_17(tree):
    doc = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert doc['schema_version'] == '1.0.0'
    assert [(e['models'], [t['item'] for t in e['temporary']], [(l['item'], l['opt_in']) for l in e['link']])
            for e in doc['live_set']] == [(['TC1C', 'TC1F'], ['squelch'], [('backlight', True)])]
    assert problems_of(tree) == []


def test_a_live_set_entry_with_an_unknown_restore_or_an_extra_member_is_refused_by_the_schema(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d['live_set'][0]['temporary'][0].update(restore='reset'))
    assert any('protocol.json' in x and 'live_set' in x for x in problems_of(tree))


def test_a_live_set_entry_without_its_link_opt_in_flag_is_refused_by_the_schema(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d['live_set'][0]['link'][0].pop('opt_in'))
    assert any('protocol.json' in x and 'live_set' in x for x in problems_of(tree))


def test_toyclone_declares_one_restore_entry_for_its_live_set_model(tree):
    doc = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert [(e['models'], e['items'], e['restart']) for e in doc['restore']] == [
        (['TC1C', 'TC1F'], ['squelch', 'backlight'], {'limit_ms': 2000, 'poll_ms': 100})]
    assert problems_of(tree) == []


def test_a_restore_entry_without_its_restart_bounds_is_refused_by_the_schema(tree):
    edit_dictionary(tree, 'protocol.json', lambda d: d['restore'][0].pop('restart'))
    assert any('protocol.json' in x and 'restore' in x for x in problems_of(tree))


def test_the_copy_authority_transform_link_and_text_copy_declarations_follow_the_fields_schema(tmp_path):
    """Schema 0.1.10: toyclone's dictionary uses every new declaration and passes; an unknown authority value, transform
    kind, text-copy kind or links property fails."""
    def make_tree(dest):
        shutil.copytree(ROOT / 'spec' / 'schema', dest / 'spec' / 'schema')
        shutil.copytree(ROOT / 'spec' / 'dictionary', dest / 'spec' / 'dictionary')
        shutil.copytree(ROOT / 'packs' / 'toyclone', dest / 'packs' / 'toyclone',
                        ignore=shutil.ignore_patterns('target', 'tests'))
        shutil.copytree(ROOT / 'conformance', dest / 'conformance')
        return dest

    tree = make_tree(tmp_path / 'ok')
    assert problems_of(tree) == []
    used = load(tree / 'packs' / 'toyclone' / 'spec' / 'fields.json')
    regions = {r['key']: r for r in used['regions']}
    assert regions['tc_linked.words_copy']['authority'] == 'copy'
    assert {regions[k]['copy_transform']['kind'] for k in ('tc_linked.words_copy', 'tc_linked.block_head')} == {
        'byte_order', 'prefix'}
    assert regions['tc_linked.slots']['links']['ring'] and regions['tc_linked.slots']['links']['self_index']
    assert any('text_copy' in f for f in used['fields'])

    def region(key, name, value):
        def edit(doc):
            next(r for r in doc['regions'] if r['key'] == key)[name] = value
        return edit

    def text_copy(doc):
        next(f for f in doc['fields'] if 'text_copy' in f)['text_copy']['kind'] = 'last_chars'

    def links(doc):
        next(r for r in doc['regions'] if r['key'] == 'tc_linked.slots')['links']['rings'] = {}

    for edit in (region('tc_linked.words_copy', 'authority', 'both'),
                 region('tc_linked.block_head', 'copy_transform', {'kind': 'suffix', 'length': 4}),
                 region('tc_linked.words_copy', 'copy_transform', {'kind': 'byte_order', 'width': 3}),
                 text_copy, links):
        edited = make_tree(tmp_path / ('t%d' % id(edit)))
        edit_dictionary(edited, 'fields.json', edit)
        assert any('fields.json' in p and 'fields.schema.json' in p for p in problems_of(edited))


def test_the_attribute_and_name_field_declarations_follow_the_fields_schema(tmp_path):
    """Schema 0.1.11: the dictionaries of toyclone and toypacket use both declarations and pass; an unknown property, an
    encoding outside ascii and utf8, a name_field that is not a key and a missing required property fail. The region
    kinds stay five."""
    def make_tree(dest):
        shutil.copytree(ROOT / 'spec' / 'schema', dest / 'spec' / 'schema')
        shutil.copytree(ROOT / 'spec' / 'dictionary', dest / 'spec' / 'dictionary')
        for pack in ('toyclone', 'toypacket'):
            shutil.copytree(ROOT / 'packs' / pack, dest / 'packs' / pack, ignore=shutil.ignore_patterns('target', 'tests'))
        shutil.copytree(ROOT / 'conformance', dest / 'conformance')
        return dest

    tree = make_tree(tmp_path / 'ok')
    assert problems_of(tree) == []
    clone = load(tree / 'packs' / 'toyclone' / 'spec' / 'fields.json')
    packet = load(tree / 'packs' / 'toypacket' / 'spec' / 'fields.json')
    assert clone['schema_version'] == '1.4.0' and packet['schema_version'] == '1.5.0'
    assert clone['attributes'][0]['encoding'] == 'utf8'
    assert any('name_field' in r for r in packet['references'])
    schema = load(tree / 'spec' / 'schema' / 'fields.schema.json')
    assert len(schema['$defs']['region']['properties']['kind']['enum']) == 5

    def attribute(name, value):
        def edit(doc):
            doc['attributes'][0][name] = value
        return edit

    def name_field(doc):
        next(r for r in doc['references'] if 'name_field' in r)['name_field'] = 7

    def without(doc):
        del doc['attributes'][0]['max_bytes']

    cases = [('toyclone', attribute('encoding', 'latin1')), ('toyclone', attribute('bogus', 1)),
             ('toyclone', without), ('toypacket', name_field)]
    for i, (pack, edit) in enumerate(cases):
        edited = make_tree(tmp_path / ('t%d' % i))
        path = edited / 'packs' / pack / 'spec' / 'fields.json'
        doc = load(path)
        edit(doc)
        path.write_text(json.dumps(doc, indent=1) + '\n', encoding='utf-8')
        assert any('fields.json' in p and 'fields.schema.json' in p for p in problems_of(edited)), i


def test_the_dependency_rules_follow_the_fields_schema(tmp_path):
    """Schema 0.1.12: toypacket's rules (a condition, a set effect and a reset effect) pass; an unknown property or an
    unknown comparison fails, and so does an effect that neither sets nor resets."""
    def make_tree(dest):
        shutil.copytree(ROOT / 'spec' / 'schema', dest / 'spec' / 'schema')
        shutil.copytree(ROOT / 'spec' / 'dictionary', dest / 'spec' / 'dictionary')
        for pack in ('toyclone', 'toypacket'):
            shutil.copytree(ROOT / 'packs' / pack, dest / 'packs' / pack, ignore=shutil.ignore_patterns('target', 'tests'))
        shutil.copytree(ROOT / 'conformance', dest / 'conformance')
        return dest

    tree = make_tree(tmp_path / 'ok')
    assert problems_of(tree) == []
    packet = load(tree / 'packs' / 'toypacket' / 'spec' / 'fields.json')
    rules = {r['key']: r for r in packet['dependencies']}
    assert rules['tp.dep_dwell']['condition']['op'] == 'ne'
    effects = [e for r in packet['dependencies'] for e in r.get('effects', [])]
    assert any('set' in e for e in effects) and any(e.get('reset') for e in effects)

    def unknown_property(doc):
        doc['dependencies'][0]['bogus'] = 1

    def unknown_comparison(doc):
        doc['dependencies'][0]['condition']['op'] = 'gt'

    def unknown_when(doc):
        doc['dependencies'][1]['effects'][0]['when']['op'] = 'gt'

    def neither(doc):
        del doc['dependencies'][1]['effects'][0]['set']

    for i, edit in enumerate((unknown_property, unknown_comparison, unknown_when, neither)):
        edited = make_tree(tmp_path / ('t%d' % i))
        path = edited / 'packs' / 'toypacket' / 'spec' / 'fields.json'
        doc = load(path)
        edit(doc)
        path.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + '\n', encoding='utf-8')
        assert any('fields.json' in p and 'fields.schema.json' in p for p in problems_of(edited)), i


def test_the_limits_and_target_rules_follow_the_fields_schema(tmp_path):
    """Schema 1.2.0 (ADR 0046): a capacity, a minimum, a tag and a target condition pass in toypacket's dictionary; a
    malformed one fails. This checks the shape only: the rules have no meaning for the data of toypacket."""
    def make_tree(dest, change):
        shutil.copytree(ROOT / 'spec' / 'schema', dest / 'spec' / 'schema')
        shutil.copytree(ROOT / 'spec' / 'dictionary', dest / 'spec' / 'dictionary')
        for pack in ('toyclone', 'toypacket'):
            shutil.copytree(ROOT / 'packs' / pack, dest / 'packs' / pack, ignore=shutil.ignore_patterns('target', 'tests'))
        shutil.copytree(ROOT / 'conformance', dest / 'conformance')
        path = dest / 'packs' / 'toypacket' / 'spec' / 'fields.json'
        doc = load(path)
        doc['schema_version'] = '1.2.0'
        tables = {t['key']: t for t in doc['tables']}
        references = {r['key']: r for r in doc['references']}
        members = next(f for f in doc['fields'] if f['key'] == 'tp.list.members')
        tables['tp.lists']['capacity'] = 8
        members['min_members'] = {'count': 1, 'below': 'fallback', 'fallback': {'target': 1}}
        references['tp.list_priority']['tag'] = {'field': 'tp.list.id', 'value': 1}
        references['tp.zone_first']['eligible'] = [{'field': 'tp.channel.mode', 'op': 'ne', 'value': 'AM'}]
        change(tables, references, members)
        path.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + '\n', encoding='utf-8')
        return dest

    def per_model(tables, references, members):
        tables['tp.lists']['capacity'] = [
            {'models': ['TP1A'], 'capacity': 8}, {'models': ['TP1B', 'TP1C'], 'capacity': 16}]

    assert problems_of(make_tree(tmp_path / 'ok', lambda tables, references, members: None)) == []
    assert problems_of(make_tree(tmp_path / 'ok_per_model', per_model)) == []

    def no_capacity(tables, references, members):
        tables['tp.lists']['capacity'] = 0

    def empty_capacity_list(tables, references, members):
        tables['tp.lists']['capacity'] = []

    def no_models(tables, references, members):
        per_model(tables, references, members)
        del tables['tp.lists']['capacity'][0]['models']

    def no_capacity_of_a_model(tables, references, members):
        per_model(tables, references, members)
        tables['tp.lists']['capacity'][1]['capacity'] = 0

    def unknown_key(tables, references, members):
        per_model(tables, references, members)
        tables['tp.lists']['capacity'][0]['layouts'] = ['a']

    def two_with_fallback(tables, references, members):
        members['min_members']['count'] = 2

    def no_tag_value(tables, references, members):
        del references['tp.list_priority']['tag']['value']

    def unknown_comparison(tables, references, members):
        references['tp.zone_first']['eligible'][0]['op'] = 'gt'

    malformed = (no_capacity, empty_capacity_list, no_models, no_capacity_of_a_model, unknown_key, two_with_fallback,
                 no_tag_value, unknown_comparison)
    for i, change in enumerate(malformed):
        edited = make_tree(tmp_path / ('t%d' % i), change)
        assert any('fields.json' in p and 'fields.schema.json' in p for p in problems_of(edited)), i


def _id_key_problems(tree, id_key):
    # the shape only: the other rules of an id_key are the loader's
    edit_dictionary(tree, 'fields.json', lambda d: (d.update(schema_version='1.5.0'), d['tables'][0].update(id_key=id_key)))
    return problems_of(tree)


@pytest.mark.parametrize('id_key', [
    {'key': 'slot', 'min': 0, 'max': 98}, {'key': 'slot', 'min': 1, 'max': 99}, {'key': 'n', 'min': 5, 'max': 5},
    # the loader refuses these, so that the error can name the table
    {'key': '', 'min': 1, 'max': 6}, {'key': 'slot', 'min': 6, 'max': 1}, {'key': 'slot', 'min': -1, 'max': 6},
])
def test_a_table_takes_the_id_key_of_schema_1_5_0(tree, id_key):
    assert _id_key_problems(tree, id_key) == []


@pytest.mark.parametrize('id_key', [
    'slot', {'min': 1, 'max': 6}, {'key': 'slot', 'max': 6}, {'key': 'slot', 'min': 1},
    {'key': 'slot', 'min': 1.5, 'max': 6}, {'key': 1, 'min': 1, 'max': 6}, {'key': 'slot', 'min': 1, 'max': 6, 'step': 1},
])
def test_a_table_with_a_wrong_id_key_does_not_follow_the_schema(tree, id_key):
    assert any('fields.json: does not follow fields.schema.json' in x for x in _id_key_problems(tree, id_key))


def test_the_mask_declarations_follow_the_fields_schema(tmp_path):
    """Schema 0.1.13: toypacket's two masks (one per function) pass; an unknown property, a missing property and a
    function outside the enum fail. toyclone is at 0.1.16 without masks."""
    def make_tree(dest):
        shutil.copytree(ROOT / 'spec' / 'schema', dest / 'spec' / 'schema')
        shutil.copytree(ROOT / 'spec' / 'dictionary', dest / 'spec' / 'dictionary')
        for pack in ('toyclone', 'toypacket'):
            shutil.copytree(ROOT / 'packs' / pack, dest / 'packs' / pack, ignore=shutil.ignore_patterns('target', 'tests'))
        shutil.copytree(ROOT / 'conformance', dest / 'conformance')
        return dest

    tree = make_tree(tmp_path / 'ok')
    assert problems_of(tree) == []
    packet = load(tree / 'packs' / 'toypacket' / 'spec' / 'fields.json')
    assert packet['schema_version'] == '1.5.0'
    assert {m['function'] for m in packet['masks']} == {'xor_repeat', 'xor_lcg32'}
    assert 'masks' not in load(tree / 'packs' / 'toyclone' / 'spec' / 'fields.json')

    def unknown_property(doc):
        doc['masks'][0]['bogus'] = 1

    def missing_seed(doc):
        del doc['masks'][0]['seed']

    def missing_field(doc):
        del doc['masks'][1]['field']

    def bad_function(doc):
        doc['masks'][0]['function'] = 'xor_nothing'

    for i, edit in enumerate((unknown_property, missing_seed, missing_field, bad_function)):
        edited = make_tree(tmp_path / ('t%d' % i))
        path = edited / 'packs' / 'toypacket' / 'spec' / 'fields.json'
        doc = load(path)
        edit(doc)
        path.write_text(json.dumps(doc, indent=1, ensure_ascii=False) + '\n', encoding='utf-8')
        assert any('fields.json' in p and 'fields.schema.json' in p for p in problems_of(edited)), i


# ------------------------------------------------------------------------ padded requests in the gate (P38, 0.3.22)

def _padded_members_follow_the_schema(t, pack):
    doc = load(t / 'packs' / pack / 'spec' / 'protocol.json')
    named = [e for k in ('read_allowlist', 'write_set') for e in doc[k] if 'request_framing' in e]
    assert named, pack
    framings = {f['key']: f['kind'] for f in doc['framings']}
    assert all(framings[e['request_framing']] == 'fixed_padded' for e in named), pack
    assert all('request_framing' not in e for e in doc['deny']), pack
    assert problems_of(t) == []


def test_the_padded_request_members_of_toyclone_follow_the_schema(tree):
    _padded_members_follow_the_schema(tree, 'toyclone')


def test_the_padded_request_members_of_toypacket_follow_the_schema(packet_tree):
    _padded_members_follow_the_schema(packet_tree, 'toypacket')


@pytest.mark.parametrize('value', [1, None, ['a'], {'k': 'v'}, '', 'Bad Key'])
def test_a_request_framing_that_is_not_a_key_does_not_follow_the_schema(tree, value):
    edit_dictionary(tree, 'protocol.json', lambda d: d['read_allowlist'][0].update(request_framing=value))
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(tree))


# ------------------------------------------------------------------ the version rule (0.3.30) and the ble section (0.3.28)

def test_the_protocol_schema_is_at_1_3_0_and_has_no_list_of_minors():
    schema = load(ROOT / 'spec' / 'schema' / 'protocol.schema.json')
    assert schema['x-schema-version'] == '1.3.0'
    row = load(ROOT / 'spec' / 'schema' / 'versions.json')['schemas']['protocol.schema.json']
    assert row['version'] == '1.3.0'
    import hashlib
    assert row['sha256'] == hashlib.sha256((ROOT / 'spec' / 'schema' / 'protocol.schema.json').read_bytes()).hexdigest()


@pytest.mark.parametrize('declared', ['1.0.0', '1.0.3', '1.1.0', '1.2.0', '1.3.0'])
def test_a_protocol_dictionary_of_the_same_or_a_lower_minor_passes(tree, declared):
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(schema_version=declared))
    assert problems_of(tree) == []


@pytest.mark.parametrize('declared', ['0.2.0', '0.3.33', '1.4.0', '2.0.0'])
def test_a_protocol_dictionary_of_a_higher_minor_or_another_major_is_refused_naming_the_schema_and_version(tree, declared):
    edit_dictionary(tree, 'protocol.json', lambda d: d.update(schema_version=declared))
    assert any('schema_version %s is not supported by protocol.schema.json 1.3.0' % declared in x
               for x in problems_of(tree))


def test_the_toyclone_protocol_is_at_1_0_0_and_passes(tree):
    doc = load(tree / 'packs' / 'toyclone' / 'spec' / 'protocol.json')
    assert doc['schema_version'] == '1.0.0'
    assert problems_of(tree) == []


def test_the_rule_after_and_before_one_point_zero():
    for declared, kit in [((1, 0, 0), (1, 2, 5)), ((1, 2, 9), (1, 2, 5)), ((0, 1, 7), (0, 1, 0))]:
        assert sc.compatible(declared, kit) is True
    for declared, kit in [((1, 3, 0), (1, 2, 5)), ((2, 0, 0), (1, 2, 5)), ((0, 2, 0), (0, 1, 0)),
                          ((1, 1, 0), (0, 1, 0)), ((0, 3, 0), (0, 4, 0))]:
        assert sc.compatible(declared, kit) is False


def test_a_major_bump_of_a_schema_fails_the_documents_at_the_old_major(tree):
    for name in ('version.schema.json',):
        p = tree / 'spec' / 'schema' / name
        schema = load(p)
        major, minor, patch = schema['x-schema-version'].split('.')
        schema['x-schema-version'] = '%d.0.0' % (int(major) + 1)
        save(p, schema)
    table = load(tree / 'spec' / 'schema' / 'versions.json')
    import hashlib
    p = tree / 'spec' / 'schema' / 'version.schema.json'
    table['schemas']['version.schema.json'] = {
        'version': load(p)['x-schema-version'], 'sha256': hashlib.sha256(p.read_bytes()).hexdigest()}
    save(tree / 'spec' / 'schema' / 'versions.json', table)
    assert any('version.json: schema_version' in x and 'is not supported by version.schema.json' in x
               for x in problems_of(tree))


def test_a_protocol_with_only_ble_validates_and_a_bad_ble_or_event_does_not(packet_tree):
    ble = {'service': '7a1b0000-0000-4000-8000-00000000a001',
           'write_characteristic': '7a1b0001-0000-4000-8000-00000000a001',
           'reply_characteristic': '7a1b0002-0000-4000-8000-00000000a001',
           'write_kind': 'with_response', 'reply_kind': 'indicate', 'min_mtu': 517}

    def only_ble(d):
        d.pop('usb', None)
        d.pop('transport', None)
        d['ble'] = dict(ble)
    edit_packet(packet_tree, only_ble)
    assert problems_of(packet_tree) == []
    for edit in (lambda d: d['ble'].update(min_mtu=22), lambda d: d['ble'].update(min_mtu=518),
                 lambda d: d['ble'].update(write_kind='maybe'), lambda d: d['ble'].update(reply_kind='shout'),
                 lambda d: d['events'][0].update(bytes=''), lambda d: d['events'][0].pop('doc')):
        edit_packet(packet_tree, only_ble)
        edit_packet(packet_tree, lambda d: d.setdefault('events', [
            {'id': 'e', 'framing': 'packet_answer', 'offset': 0, 'bytes': '01', 'doc': 'x'}]))
        edit_packet(packet_tree, edit)
        assert any('does not follow protocol.schema.json' in x for x in problems_of(packet_tree))


def test_the_value_select_declaration_follows_the_fields_schema(tmp_path):
    """Schema 0.1.16: the toyclone dictionary uses value_select with an enum-only, an offset-only and an enum-plus-offset
    case and passes, toypacket (which does not use it) passes unchanged; no cases, an empty case list, a case without a
    value, a case with neither enum nor offset, a non-integer offset and an unknown property fail."""
    def make_tree(dest):
        shutil.copytree(ROOT / 'spec' / 'schema', dest / 'spec' / 'schema')
        shutil.copytree(ROOT / 'spec' / 'dictionary', dest / 'spec' / 'dictionary')
        for pack in ('toyclone', 'toypacket'):
            shutil.copytree(ROOT / 'packs' / pack, dest / 'packs' / pack, ignore=shutil.ignore_patterns('target', 'tests'))
        shutil.copytree(ROOT / 'conformance', dest / 'conformance')
        return dest

    tree = make_tree(tmp_path / 'ok')
    assert problems_of(tree) == []
    used = load(tree / 'packs' / 'toyclone' / 'spec' / 'fields.json')
    selected = [f for f in used['fields'] if 'value_select' in f]
    assert selected and all(f['value_select']['selector'] == 'tc.zn_header.region' for f in selected)
    cases = selected[0]['value_select']['cases']
    assert [('enum' in c, 'offset' in c) for c in cases] == [(True, False), (False, True), (True, True)]
    assert 'value_select' not in json.dumps(load(tree / 'packs' / 'toypacket' / 'spec' / 'fields.json'))
    assert load(tree / 'packs' / 'toypacket' / 'spec' / 'fields.json')['schema_version'] == '1.5.0'

    def select(change):
        def edit(doc):
            f = next(f for f in doc['fields'] if f['key'] == 'tc.zn_zone.band')
            change(f['value_select'])
        return edit

    def case(change):
        return select(lambda vs: change(vs['cases'][0]))

    bad = [
        select(lambda vs: vs.pop('cases')),
        select(lambda vs: vs.update(cases=[])),
        select(lambda vs: vs.pop('selector')),
        select(lambda vs: vs.update(extra=1)),
        case(lambda c: c.pop('value')),
        case(lambda c: c.pop('enum')),
        case(lambda c: c.update(offset=1.5)),
        case(lambda c: c.update(extra=1)),
    ]
    for n, edit in enumerate(bad):
        edited = make_tree(tmp_path / ('t%d' % n))
        edit_dictionary(edited, 'fields.json', edit)
        assert any('fields.json' in p and 'fields.schema.json' in p for p in problems_of(edited)), n


# ------------------------------------------------------------------ the secret slot and the unlock list (0.3.31)

def _def_errors(definition, document):
    from jsonschema import Draft202012Validator
    schemas = {p.name: load(p) for p in (ROOT / 'spec' / 'schema').glob('*.schema.json')}
    registry = sc.make_registry(schemas)
    ref = {'$ref': schemas['protocol.schema.json']['$id'] + '#/$defs/' + definition}
    return list(Draft202012Validator(ref, registry=registry).iter_errors(document))


SECRET_SLOT = {'key': 'k', 'models': ['M1'], 'step': 's', 'layout': 'l', 'field': 'f', 'type': 'secret',
               'min': 1, 'max': 4, 'required': True, 'encoding': 'ascii', 'pad': 0, 'evidence': '?',
               'source': ['capture']}
UINT_SLOT = {'key': 'k', 'models': ['M1'], 'step': 's', 'rule': 'r', 'layout': 'l', 'field': 'f', 'type': 'uint',
             'min': 1, 'max': 4, 'required': True, 'evidence': '?', 'source': ['capture']}
UNLOCK_ENTRY = {'key': 'u', 'models': ['M1'], 'paths': ['read', 'write'], 'secret': 'k',
                'unlock': {'step': 's', 'layout': 'l'}, 'relock': {'step': 't', 'layout': 'm'},
                'evidence': '?', 'source': ['capture']}


def _without(d, *keys):
    return {k: v for k, v in d.items() if k not in keys}


def test_a_secret_slot_and_a_uint_slot_validate():
    assert _def_errors('operator_value', SECRET_SLOT) == []
    assert _def_errors('operator_value', _without(SECRET_SLOT, 'pad')) == []
    assert _def_errors('operator_value', UINT_SLOT) == []


@pytest.mark.parametrize('change', [
    lambda d: d.update(rule='r'), lambda d: d.update(default=1), lambda d: d.pop('encoding'),
    lambda d: d.update(encoding='latin-1'), lambda d: d.update(min=0), lambda d: d.update(pad=256),
])
def test_a_secret_slot_with_a_wrong_shape_does_not_validate(change):
    slot = copy.deepcopy(SECRET_SLOT)
    change(slot)
    assert _def_errors('operator_value', slot) != []


@pytest.mark.parametrize('change', [
    lambda d: d.pop('rule'), lambda d: d.update(encoding='ascii'), lambda d: d.update(pad=0),
])
def test_a_uint_slot_with_a_wrong_shape_does_not_validate(change):
    slot = copy.deepcopy(UINT_SLOT)
    change(slot)
    assert _def_errors('operator_value', slot) != []


def test_an_unlock_entry_validates_with_and_without_relock():
    assert _def_errors('unlock_entry', UNLOCK_ENTRY) == []
    assert _def_errors('unlock_entry', _without(UNLOCK_ENTRY, 'relock')) == []
    assert _def_errors('unlock', [UNLOCK_ENTRY]) == []


@pytest.mark.parametrize('change', [
    lambda d: d.update(paths=[]), lambda d: d.update(paths=['erase']), lambda d: d.update(paths=['read', 'read']),
    lambda d: d.pop('secret'), lambda d: d.pop('unlock'), lambda d: d.update(extra=1),
])
def test_an_unlock_entry_with_a_wrong_shape_does_not_validate(change):
    entry = copy.deepcopy(UNLOCK_ENTRY)
    change(entry)
    assert _def_errors('unlock_entry', entry) != []


# ------------------------------------------------------------------ the event body and the subscriptions (0.3.32)

EVENT = {'id': 'e', 'framing': 'f', 'offset': 0, 'bytes': '21', 'doc': 'd'}
BODY = {'record': 'tc.channel_a', 'offset': 3, 'bit_order': 'lsb0'}
SUBSCRIPTION = {'event': 'e', 'subscribe': {'step': 's', 'layout': 'l'}, 'cancel': {'step': 't', 'layout': 'm'},
                'evidence': '?', 'source': ['capture']}


def test_an_event_with_and_without_a_body_validates():
    assert _def_errors('events', [EVENT]) == []
    assert _def_errors('events', [dict(EVENT, body=BODY)]) == []
    assert _def_errors('events', [dict(EVENT, body=dict(BODY, bit_order='msb0', offset=0))]) == []
    assert _def_errors('event_body', BODY) == []


@pytest.mark.parametrize('change', [
    lambda d: d.pop('record'), lambda d: d.pop('offset'), lambda d: d.pop('bit_order'),
    lambda d: d.update(extra=1), lambda d: d.update(offset=-1), lambda d: d.update(bit_order='big'),
    lambda d: d.update(offset=1.5), lambda d: d.update(record='Not A Key'),
])
def test_a_body_with_a_wrong_shape_does_not_validate(change):
    body = copy.deepcopy(BODY)
    change(body)
    assert _def_errors('event_body', body) != []
    assert _def_errors('events', [dict(EVENT, body=body)]) != []


def test_a_subscriptions_section_validates():
    assert _def_errors('subscriptions', [SUBSCRIPTION]) == []
    assert _def_errors('subscriptions', [dict(SUBSCRIPTION, doc='d')]) == []


@pytest.mark.parametrize('change', [
    lambda d: d.pop('subscribe'), lambda d: d.pop('cancel'), lambda d: d.pop('event'),
    lambda d: d.pop('evidence'), lambda d: d.pop('source'), lambda d: d.update(extra=1),
    lambda d: d['subscribe'].pop('step'), lambda d: d['subscribe'].pop('layout'),
    lambda d: d['cancel'].update(extra=1), lambda d: d['cancel'].update(step=''),
    lambda d: d['cancel'].update(layout=''),
])
def test_a_subscription_with_a_wrong_shape_does_not_validate(change):
    entry = copy.deepcopy(SUBSCRIPTION)
    change(entry)
    assert _def_errors('subscriptions', [entry]) != []


def test_an_empty_subscriptions_array_does_not_validate():
    assert _def_errors('subscriptions', []) != []


def test_the_descriptions_of_the_body_and_the_subscriptions_name_the_schema_and_the_adr():
    defs = load(ROOT / 'spec' / 'schema' / 'protocol.schema.json')['$defs']
    for name in ('event_body', 'subscriptions'):
        text = defs[name]['description']
        assert '0.3.32' in text and 'ADR 0040' in text and 'Information only' in text, name


# ------------------------------------------------------------------ decoded event bodies in the results (0.1.24)

def _result_errors(definition, document):
    from jsonschema import Draft202012Validator
    schemas = {p.name: load(p) for p in (ROOT / 'spec' / 'schema').glob('*.schema.json')}
    registry = sc.make_registry(schemas)
    ref = {'$ref': schemas['machine_results.schema.json']['$id'] + '#/$defs/' + definition}
    return list(Draft202012Validator(ref, registry=registry).iter_errors(document))


RESULT_EVENT = {'session': 'read', 'id': 'e', 'at_ms': 1, 'hex': '0102'}


def test_an_event_result_with_and_without_decoded_fields_validates():
    assert load(ROOT / 'spec' / 'schema' / 'machine_results.schema.json')['x-schema-version'] == '1.1.0'
    assert _result_errors('event', RESULT_EVENT) == []
    decoded = [{'field': 'a.on', 'bits': [3], 'value': True}, {'field': 'a.mode', 'bits': [0, 1], 'value': 2}]
    assert _result_errors('event', dict(RESULT_EVENT, decoded=decoded)) == []


@pytest.mark.parametrize('decoded', [
    [],
    [{'field': 'a', 'bits': [1], 'value': True, 'extra': 1}],
    [{'field': 'a', 'bits': [1]}],
    [{'field': 'a', 'bits': [1], 'value': 'x'}],
    [{'field': 'a', 'bits': [1], 'value': -1}],
])
def test_a_malformed_decoded_member_does_not_validate(decoded):
    assert _result_errors('event', dict(RESULT_EVENT, decoded=decoded)) != []


# ------------------------------------------------------------------ the support report (1.0.0, issue 466)

def _report_errors(document, definition=None):
    from jsonschema import Draft202012Validator
    schemas = {p.name: load(p) for p in (ROOT / 'spec' / 'schema').glob('*.schema.json')}
    registry = sc.make_registry(schemas)
    ref = schemas['support_report.schema.json']['$id'] + ('#/$defs/' + definition if definition else '')
    return list(Draft202012Validator({'$ref': ref}, registry=registry).iter_errors(document))


FILE_REPORT = {
    'schema_version': '1.0.0', 'kit_version': '1.0.0', 'pack': {'id': 'toy', 'spec_version': '1.0.0'},
    'source': 'file', 'failure': None, 'identity': {'model': None, 'firmware': None, 'size': 16},
    'model_status': None, 'device_info': None,
    'findings': [{'code': 'known-undecoded', 'severity': 'warning', 'region': 'toy.tail', 'offset': 8},
                 {'code': 'value', 'severity': 'error', 'region': 'toy', 'offset': None, 'path': '$.settings.x'}],
    'unseen_values': [{'key': 'toy.tail', 'region': 'toy.tail', 'offset': 8, 'size': 2, 'content': '0a0b'},
                      {'key': 'toy.rec', 'field': 'toy.rec.raw', 'region': 'toy.recs', 'offset': 12, 'size': 1,
                       'withheld': True}],
    'unexplained_frames': [], 'exchange': []}
RADIO_REPORT = dict(
    FILE_REPORT, source='radio', identity={'model': 'TOY1', 'firmware': '1.00', 'size': 16}, model_status='unverified',
    device_info=[{'name': 'build', 'type': 'text', 'value': 'toy'}, {'name': 'boots', 'type': 'uint', 'value': 3},
                 {'name': 'flags', 'type': 'bytes', 'value': '00ff'}, {'name': 'unit.serial', 'redacted': True}],
    unexplained_frames=[{'side': 'radio', 'reason': 'extra_answer_bytes', 'at_ms': 5, 'length': 4},
                        {'side': 'radio', 'reason': 'observed_endpoint', 'at_ms': 6, 'length': 8}],
    exchange=[{'at_ms': 0, 'direction': 'control', 'length': 0},
              {'at_ms': 1, 'direction': 'send', 'length': 5, 'gate': {'path': 'read', 'entry': 'rd_ident'}},
              {'at_ms': 5, 'direction': 'recv', 'length': 9, 'step': 'ident'},
              {'at_ms': 5, 'direction': 'recv', 'length': 4, 'step': None},
              {'at_ms': 6, 'direction': 'observe', 'length': 8},
              {'at_ms': 90, 'direction': 'timeout', 'length': 0},
              {'at_ms': 91, 'direction': 'disconnect', 'length': 0}])
# a session that failed before anything was known: the parts it did not obtain are null, not empty
FAILED_REPORT = dict(
    RADIO_REPORT, identity=None, model_status=None, device_info=None, findings=None, unseen_values=None,
    failure={'code': 'machine-failed', 'reason': 'timeout', 'step': 'ident',
             'missing': ['identity', 'model_status', 'device_info', 'findings', 'unseen_values']})


def test_a_support_report_of_a_file_and_of_a_radio_validates():
    assert load(ROOT / 'spec' / 'schema' / 'support_report.schema.json')['x-schema-version'] == '1.0.0'
    assert _report_errors(FILE_REPORT) == []
    assert _report_errors(RADIO_REPORT) == []
    assert _report_errors(dict(RADIO_REPORT, device_info=None)) == []
    assert _report_errors({'source': 'file', 'output': 'report.json'}, 'summary') == []
    assert _report_errors({'source': 'file', 'output': 'report.json', 'extra': 1}, 'summary') != []


def test_a_support_report_of_a_failed_session_validates():
    assert _report_errors(FAILED_REPORT) == []
    no_size = dict(FAILED_REPORT, identity={'model': 'TOY1', 'firmware': None, 'size': None}, model_status='unknown')
    no_size['failure'] = dict(FAILED_REPORT['failure'], missing=['device_info', 'findings', 'unseen_values'])
    assert _report_errors(no_size) == []
    no_port = {'code': 'io', 'reason': None, 'step': None, 'missing': FAILED_REPORT['failure']['missing']}
    assert _report_errors(dict(FAILED_REPORT, failure=no_port, exchange=[], unexplained_frames=[])) == []
    # a failure after the image was read keeps what was obtained
    late = {'code': 'relock-failed', 'reason': None, 'step': None, 'missing': []}
    assert _report_errors(dict(RADIO_REPORT, failure=late)) == []


@pytest.mark.parametrize('report', [FILE_REPORT, RADIO_REPORT])
@pytest.mark.parametrize('part', ['identity', 'findings', 'unseen_values'])
def test_only_a_failed_session_leaves_a_part_out(report, part):
    assert _report_errors(dict(report, **{part: None})) != []


def test_a_file_has_no_failure_and_the_size_is_missing_only_after_one():
    assert _report_errors(dict(FILE_REPORT, failure=FAILED_REPORT['failure'])) != []
    assert _report_errors(dict(RADIO_REPORT, identity=dict(RADIO_REPORT['identity'], size=None))) != []


@pytest.mark.parametrize('change', [
    lambda f: f.update(code='other'), lambda f: f.update(reason='other'), lambda f: f.update(step='Not A Key'),
    lambda f: f.update(message='x'), lambda f: f.update(hex='00'), lambda f: f.update(missing=['exchange']),
    lambda f: f.update(missing=['findings', 'findings']), lambda f: f.pop('code'), lambda f: f.pop('reason'),
    lambda f: f.pop('step'), lambda f: f.pop('missing'),
])
def test_a_failure_with_a_wrong_shape_does_not_validate(change):
    report = copy.deepcopy(FAILED_REPORT)
    change(report['failure'])
    assert _report_errors(report) != []


@pytest.mark.parametrize('key', sorted(FILE_REPORT))
def test_a_support_report_needs_every_section(key):
    assert _report_errors(_without(RADIO_REPORT, key)) != []


@pytest.mark.parametrize('section', ['device_info', 'unexplained_frames', 'exchange'])
def test_a_support_report_of_a_file_has_no_session(section):
    assert _report_errors(dict(FILE_REPORT, **{section: RADIO_REPORT[section]})) != []


@pytest.mark.parametrize('change', [
    lambda d: d.update(document={}),
    lambda d: d.update(source='capture'),
    lambda d: d.update(kit_version=''),
    lambda d: d['pack'].pop('spec_version'),
    lambda d: d['pack'].update(id='Not A Key'),
    lambda d: d['pack'].update(display_name='x'),
    lambda d: d.update(model_status='new'),
    lambda d: d['identity'].update(serial='x'),
    lambda d: d['device_info'][3].update(value='x'),
    lambda d: d['device_info'][3].update(redacted=False),
    lambda d: d['device_info'][0].update(value=1),
    lambda d: d['device_info'][1].update(value='x'),
    lambda d: d['device_info'][2].update(value='0G'),
    lambda d: d['findings'][0].update(message='x'),
    lambda d: d['findings'][0].pop('offset'),
    lambda d: d['unseen_values'][0].pop('content'),
    lambda d: d['unseen_values'][0].update(content=''),
    lambda d: d['unseen_values'][0].update(content='0A0B'),
    lambda d: d['unseen_values'][1].update(content='00'),
    lambda d: d['unseen_values'][1].update(withheld=False),
    lambda d: d['unseen_values'][0].update(value=1),
    lambda d: d['unexplained_frames'][0].update(hex='00'),
    lambda d: d['unexplained_frames'][0].update(reason='other'),
    lambda d: d['exchange'][1].update(hex='00'),
    lambda d: d['exchange'][1].pop('gate'),
    lambda d: d['exchange'][1]['gate'].update(path='write'),
    lambda d: d['exchange'][2].update(hex='00'),
    lambda d: d['exchange'][2].pop('step'),
    lambda d: d['exchange'][4].update(hex='00'),
    lambda d: d['exchange'][4].update(step='ident'),
    lambda d: d['exchange'][5].pop('length'),
    lambda d: d['exchange'][5].update(at_ms=-1),
])
def test_a_support_report_with_a_wrong_shape_does_not_validate(change):
    report = copy.deepcopy(RADIO_REPORT)
    change(report)
    assert _report_errors(report) != []


# ------------------------------------------------------------------ the mode and the block retry of prepared_read (1.1.0)

MODE = {'enter_step': 'ident', 'leave_step': 'end'}
BLOCK_RETRY = {'limit': 2, 'window_ms': 50}


def _prepared_problems(tree, members, version='1.1.0'):
    edit_dictionary(tree, 'protocol.json',
                    lambda d: (d.update(schema_version=version), d['prepared_read'].update(members)))
    return problems_of(tree)


@pytest.mark.parametrize('members', [
    MODE, {'block_retry': BLOCK_RETRY}, {'block_retry': dict(BLOCK_RETRY, pause_ms=10)}, dict(MODE, block_retry=BLOCK_RETRY),
])
def test_a_prepared_read_takes_a_mode_and_a_block_retry(tree, members):
    assert _prepared_problems(tree, members) == []


@pytest.mark.parametrize('members', [
    {'enter_step': 'ident'}, {'leave_step': 'end'}, dict(MODE, enter_step=''), dict(MODE, leave_step=1),
    dict(MODE, leave_step=None), {'block_retry': {}}, {'block_retry': {'limit': 2}}, {'block_retry': {'window_ms': 50}},
    {'block_retry': dict(BLOCK_RETRY, limit=-1)}, {'block_retry': dict(BLOCK_RETRY, limit=1.5)},
    {'block_retry': dict(BLOCK_RETRY, reasons=['nak'])}, {'retry': BLOCK_RETRY},
])
def test_a_prepared_read_with_a_wrong_mode_or_block_retry_is_refused(tree, members):
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in _prepared_problems(tree, members))


def test_the_block_retry_of_a_prepared_read_is_the_form_of_the_sequence_retry():
    schema = load(ROOT / 'spec' / 'schema' / 'protocol.schema.json')
    assert schema['properties']['prepared_read']['properties']['block_retry']['$ref'] == '#/$defs/retry/properties/block_read'


# ------------------------------------------------------------------ the checksum kinds of a binary frame layout (1.2.0)

SPAN = {'start': 0, 'end': -2, 'at': -2}
ONES16 = dict(SPAN, kind='ones16', byte_order='be')
INV_SUM8_PLUS = dict(SPAN, kind='inv_sum8_plus', constant=1)


def _without(d, key):
    return {k: v for k, v in d.items() if k != key}


def _checksum_problems(tree, checksum):
    def edit(d):
        d['schema_version'] = '1.2.0'
        next(x for x in d['frame_layouts'] if x['kind'] == 'binary' and 'checksum' in x)['checksum'] = checksum
    edit_dictionary(tree, 'protocol.json', edit)
    return problems_of(tree)


@pytest.mark.parametrize('checksum', [
    dict(SPAN, kind='sum8'), ONES16, dict(ONES16, byte_order='le'), INV_SUM8_PLUS, dict(INV_SUM8_PLUS, constant=0),
    dict(INV_SUM8_PLUS, constant=255),
])
def test_a_binary_layout_takes_the_three_checksum_kinds(tree, checksum):
    assert _checksum_problems(tree, checksum) == []


@pytest.mark.parametrize('checksum', [
    dict(SPAN, kind='sum16'), SPAN, dict(SPAN, kind='sum8', byte_order='be'), dict(SPAN, kind='sum8', constant=1),
    *(_without(ONES16, k) for k in ('start', 'end', 'at', 'byte_order')),
    dict(ONES16, byte_order='big'), dict(ONES16, constant=1), dict(ONES16, at='-2'),
    *(_without(INV_SUM8_PLUS, k) for k in ('start', 'end', 'at', 'constant')),
    dict(INV_SUM8_PLUS, constant=-1), dict(INV_SUM8_PLUS, constant=256), dict(INV_SUM8_PLUS, constant=1.5),
    dict(INV_SUM8_PLUS, constant='01'), dict(INV_SUM8_PLUS, byte_order='be'),
])
def test_a_wrong_checksum_of_a_binary_layout_is_refused(tree, checksum):
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in _checksum_problems(tree, checksum))


@pytest.mark.parametrize('kind', ['ones16', 'inv_sum8_plus'])
def test_the_padded_framing_keeps_sum8_only(tree, kind):
    def edit(d):
        d['schema_version'] = '1.2.0'
        next(x for x in d['framings'] if x['kind'] == 'fixed_padded')['checksum']['kind'] = kind
    edit_dictionary(tree, 'protocol.json', edit)
    assert any('protocol.json: does not follow protocol.schema.json' in x for x in problems_of(tree))


# ------------------------------------------------------------------ the connect step and the discard window of prepared_read (1.3.0)

@pytest.mark.parametrize('members', [
    {'connect_step': 'ident'}, {'discard_ms': 1}, {'discard_ms': 1000}, {'connect_step': 'ident', 'discard_ms': 250},
    dict(MODE, connect_step='ident', discard_ms=250, block_retry=BLOCK_RETRY),
])
def test_a_prepared_read_takes_a_connect_step_and_a_discard_window(tree, members):
    assert _prepared_problems(tree, members, '1.3.0') == []


@pytest.mark.parametrize('members', [
    {'connect_step': ''}, {'connect_step': 1}, {'connect_step': None}, {'discard_ms': 0}, {'discard_ms': -1},
    {'discard_ms': 1001}, {'discard_ms': 1.5}, {'discard_ms': '250'}, {'discard_ms': None}, {'connect_wait_ms': 250},
])
def test_a_prepared_read_with_a_wrong_connect_step_or_discard_window_is_refused(tree, members):
    assert any('protocol.json: does not follow protocol.schema.json' in x
               for x in _prepared_problems(tree, members, '1.3.0'))


@pytest.mark.parametrize('members', [{}, dict(MODE, block_retry=BLOCK_RETRY)])
def test_a_1_2_0_prepared_read_stays_valid_unchanged(tree, members):
    assert _prepared_problems(tree, members, '1.2.0') == []
