"""Tests for tools/protocol_gate.py, the reference twin of the gate (SPEC R9, ADR 0012).

Unit tier (data-free): a made-up demo dictionary built here, the same made-up facts as the testkit demo of
crates/rigpack-proto. Integration tier (marked): the gate corpus of conformance/toyclone/gate is replayed against the twin.
"""
import copy
import json
import pathlib
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import protocol_gate as pg  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
M = {'evidence': '?', 'source': ['capture']}


def w(d):
    return dict(d, **M)


def field(name, offset, width, order=None):
    f = {'name': name, 'offset': offset, 'width': width}
    if order:
        f['byte_order'] = order
    return f


OP3 = [field('op', 0, 1), field('addr', 1, 1), field('len', 2, 1)]
SUM = {'kind': 'sum8', 'start': 0, 'end': -1, 'at': -1}


def demo():
    return copy.deepcopy({
        'schema_version': '0.2.0', 'spec_version': '1.0.0',
        'block_plan': w({'image_size': 10, 'block_size': 4, 'read': [{'start': 0, 'length': 10}],
                         'write': [{'start': 0, 'length': 10}]}),
        'frame_layouts': [
            w({'key': 'blk_req', 'kind': 'binary', 'fields': OP3, 'checksum': SUM}),
            w({'key': 'blk_write', 'kind': 'binary', 'fields': OP3, 'length': {'field': 'len', 'adjust': 4},
               'checksum': SUM, 'payload': {'start': 3, 'end': -1}}),
            w({'key': 'env', 'kind': 'binary', 'fields': [field('head', 0, 1), field('size', 1, 2, 'le')],
               'length': {'field': 'size', 'adjust': 4}, 'checksum': {'kind': 'sum8', 'start': 1, 'end': -1, 'at': -1},
               'payload': {'start': 3, 'end': -1, 'layout': 'inner'}}),
            w({'key': 'inner', 'kind': 'binary', 'fields': [
                field('cmd', 0, 2, 'be'), field('sel', 2, 1), field('mode', 3, 1), field('addr', 4, 4, 'le'),
                field('n', 8, 2, 'le')]}),
            w({'key': 'line', 'kind': 'text', 'terminator': '0a', 'separator': '20', 'value_type': 'decimal'}),
            w({'key': 'tline', 'kind': 'text', 'terminator': '0a', 'separator': '3d', 'value_type': 'text'}),
        ],
        'opt_ins': [w({'id': 'diag', 'description': 'A made-up diagnostic read.', 'paths': ['read']}),
                    w({'id': 'expert', 'description': 'A made-up wide mode set.', 'paths': ['read', 'write']})],
        'read_allowlist': [
            w({'id': 'r_ident', 'match': {'kind': 'literal', 'bytes': b'ID\n'.hex()}}),
            w({'id': 'r_block', 'match': {'kind': 'structured', 'layout': 'blk_req', 'where': [
                {'field': 'op', 'equals': 0x52}, {'frame_length': [4, 4]},
                {'address_range': {'address': 'addr', 'length': 'len', 'lo': 0, 'hi': 10, 'bound': 'image_length'}}]}}),
            w({'id': 'r_get', 'match': {'kind': 'regex', 'pattern': '[GM]\\?\\n'}}),
            w({'id': 'r_diag', 'match': {'kind': 'literal', 'bytes': b'DIAG\n'.hex()}, 'opt_in': 'diag'}),
            w({'id': 'r_ctl', 'match': {'kind': 'structured', 'layout': 'env', 'where': [
                {'field': 'head', 'equals': 0xAA}, {'payload_length': [10, 10]},
                {'payload': [{'field': 'cmd', 'equals': 0x0102}, {'field': 'sel', 'one_of': [1, 2]},
                             {'field': 'mode', 'range': [0, 3]},
                             {'address_range': {'address': 'addr', 'length': 'n', 'lo': 16, 'hi': 4096}}]}]}}),
            w({'id': 'r_name', 'match': {'kind': 'structured', 'layout': 'tline', 'where': [
                {'field': 'key', 'equals': 'NAME'}, {'field': 'value', 'one_of': ['A', 'B']}]}}),
        ],
        'write_set': [
            w({'id': 'w_block', 'match': {'kind': 'structured', 'layout': 'blk_write', 'where': [
                {'field': 'op', 'equals': 0x57}, {'payload_length': [1, 4]},
                {'address_range': {'address': 'addr', 'length': 'len', 'lo': 0, 'hi': 10, 'bound': 'image_length'}}]},
               'targets': ['DEMO1']}),
            w({'id': 'w_gain', 'match': {'kind': 'structured', 'layout': 'line', 'where': [
                {'field': 'key', 'equals': 'G'}, {'field': 'value', 'range': [0, 15]}]}}),
            w({'id': 'w_mode', 'match': {'kind': 'structured', 'layout': 'line', 'where': [
                {'field': 'key', 'equals': 'M'}, {'field': 'value', 'range': [0, 9]}]}, 'refinement': 'demo_even'}),
            w({'id': 'w_any_mode', 'match': {'kind': 'structured', 'layout': 'line', 'where': [
                {'field': 'key', 'equals': 'M'}]}, 'opt_in': 'expert'}),
            w({'id': 'w_end', 'match': {'kind': 'literal', 'bytes': b'END\n'.hex()}}),
        ],
        'deny': [
            w({'id': 'd_set', 'match': {'kind': 'regex', 'pattern': '[A-Z] [0-9]+\\n'}, 'except': ['w_gain', 'w_mode']}),
            w({'id': 'd_erase', 'match': {'kind': 'literal', 'bytes': b'ERASE\n'.hex()}}),
            w({'id': 'd_mode_query', 'match': {'kind': 'literal', 'bytes': b'M?\n'.hex()}}),
        ],
        'image_policy': w({'writable': [w({'id': 'body', 'start': 2, 'length': 8})],
                           'preserved': [w({'id': 'head', 'start': 0, 'length': 2}),
                                         w({'id': 'marked', 'resolver': 'demo_marked'})]}),
    })


# ---------------------------------------------------------------------------------------------- frame helpers

def sealed(b):
    b = bytes(b)
    return b + bytes([sum(b) & 0xFF])


def rd(addr, n):
    return sealed([0x52, addr, n])


def wr(addr, data):
    return sealed(bytes([0x57, addr, len(data)]) + bytes(data))


def env(payload):
    body = len(payload).to_bytes(2, 'little') + bytes(payload)
    return b'\xaa' + body + bytes([sum(body) & 0xFF])


def inner(cmd, sel, mode, addr, n):
    return cmd.to_bytes(2, 'big') + bytes([sel, mode]) + addr.to_bytes(4, 'little') + n.to_bytes(2, 'little')


def ctl(sel=1, mode=0, addr=16, n=1):
    return env(inner(0x0102, sel, mode, addr, n))


def gate(path='read', opt_ins=(), target=None, bounds=None, proto=None):
    return pg.Gate(proto or demo(), path, opt_ins, target, {'image_length': 10} if bounds is None else bounds)


def admits(g, frame):
    d = g.check(frame)
    assert d['decision'] == 'admit', (frame, d)
    return d['entry']


def refusal(g, frame):
    d = g.check(frame)
    assert d['decision'] == 'refuse', (frame, d)
    return d


def entry(d, id_):
    for name in ('read_allowlist', 'write_set', 'deny'):
        for e in d.get(name, []):
            if e['id'] == id_:
                return e
    raise KeyError(id_)


def layout(d, key):
    return next(x for x in d['frame_layouts'] if x['key'] == key)


def problems_after(fn):
    d = demo()
    fn(d)
    return pg.problems(d)


def refused(fn, id_, needle):
    found = problems_after(fn)
    assert any(p.startswith(id_ + ': ') and needle in p for p in found), found


# ---------------------------------------------------------------------------------------------- the loader

def test_the_demo_and_the_toyclone_dictionaries_load():
    assert pg.problems(demo()) == []
    assert pg.load(demo())['read_allowlist']
    toy = json.loads((ROOT / 'packs' / 'toyclone' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    assert pg.problems(toy) == []
    assert pg.problems({}) == []


def test_the_loader_raises_naming_the_first_problem():
    d = demo()
    entry(d, 'r_ident')['match'] = {'kind': 'glob'}
    with pytest.raises(pg.RuleError, match='^r_ident: unknown match kind glob'):
        pg.load(d)


@pytest.mark.parametrize('match, needle', [
    ({'kind': 'glob', 'bytes': '00'}, 'unknown match kind glob'),
    ({'kind': 'literal', 'pattern': 'x'}, 'exactly the keys bytes, kind'),
    ({'kind': 'literal', 'bytes': ''}, 'lower-case hex'),
    ({'kind': 'literal', 'bytes': '4A'}, 'lower-case hex'),
    ({'kind': 'literal', 'bytes': 7}, 'lower-case hex'),
    ({'kind': 'regex', 'pattern': 3}, 'the pattern is not a text'),
    ({'kind': 'structured', 'layout': 'nope', 'where': []}, 'names the undeclared layout nope'),
    ({'kind': 'structured', 'layout': 'blk_req', 'where': {}}, 'where must be a list of predicates'),
])
def test_match_shapes_are_checked(match, needle):
    refused(lambda d: entry(d, 'r_ident').update(match=match), 'r_ident', needle)


@pytest.mark.parametrize('pred, needle', [
    ({'field': 'op', 'gt': 1}, 'unknown predicate gt'),
    ({'field': 'op', 'equals': 1, 'range': [0, 1]}, 'unknown predicate'),
    ({'size': [1, 2]}, 'unknown predicate size'),
    ({'frame_length': [1, 2], 'payload_length': [1, 2]}, 'unknown predicate'),
    (7, 'a predicate must be an object'),
    ({'field': 'nope', 'equals': 1}, 'the layout blk_req has no field nope'),
    ({'field': 'op', 'equals': True}, 'a bad equals value'),
    ({'field': 'op', 'equals': 1.5}, 'a bad equals value'),
    ({'field': 'op', 'one_of': []}, 'a bad one_of value'),
    ({'field': 'op', 'one_of': [1, None]}, 'a bad one_of value'),
    ({'field': 'op', 'range': [2, 1]}, 'a bad range value'),
    ({'field': 'op', 'range': [-1, 2]}, 'a bad range value'),
    ({'field': 'op', 'range': 1}, 'a bad range value'),
    ({'frame_length': [5, 4]}, 'a bad frame_length value'),
    ({'address_range': 1}, 'address_range needs'),
    ({'address_range': {'address': 'addr', 'length': 'len', 'lo': 0}}, 'address_range needs'),
    ({'address_range': {'address': 'addr', 'length': 'len', 'lo': 0, 'hi': 1, 'cap': 'x'}}, 'address_range needs'),
    ({'address_range': {'address': 'addr', 'length': 'len', 'lo': 2, 'hi': 1}}, 'a bad address_range value'),
    ({'address_range': {'address': 'addr', 'length': 'len', 'lo': 0, 'hi': 1, 'bound': 3}}, 'a bad address_range value'),
    ({'address_range': {'address': 'nope', 'length': 'len', 'lo': 0, 'hi': 1}}, 'has no field nope'),
    ({'payload_length': [1, 2]}, 'payload_length on the layout blk_req, which has no payload'),
])
def test_predicates_are_checked(pred, needle):
    refused(lambda d: entry(d, 'r_block')['match'].update(where=[pred]), 'r_block', needle)


def test_payload_predicates_need_a_payload_with_a_layout():
    refused(lambda d: entry(d, 'w_block')['match'].update(where=[{'payload': []}]), 'w_block',
            'payload on the layout blk_write, whose payload has no layout')
    refused(lambda d: entry(d, 'w_block')['match'].update(where=[{'payload_length': [3]}]), 'w_block',
            'a bad payload_length value')
    refused(lambda d: entry(d, 'r_ctl')['match'].update(where=[{'payload': [{'field': 'head', 'equals': 1}]}]),
            'r_ctl', 'the layout inner has no field head')
    refused(lambda d: entry(d, 'r_name')['match'].update(where=[{'field': 'size', 'equals': 1}]), 'r_name',
            'the layout tline has no field size')
    # values of the other kind are valid; they just never match
    assert problems_after(lambda d: entry(d, 'r_block')['match'].update(where=[{'field': 'op', 'one_of': ['x', -1]}])) == []


def test_entries_are_checked():
    refused(lambda d: entry(d, 'r_get').update(opt_in='nope'), 'r_get', 'names the undeclared opt-in nope')
    refused(lambda d: entry(d, 'w_gain').update({'except': ['w_mode']}), 'w_gain', 'except is only for deny entries')
    for k, v in (('refinement', 'demo_even'), ('opt_in', 'diag'), ('targets', ['X'])):
        refused(lambda d: entry(d, 'd_erase').update({k: v}), 'd_erase', 'a deny entry cannot carry %s' % k)
    refused(lambda d: entry(d, 'd_set').update({'except': ['w_gain', 'd_erase']}), 'd_set',
            'except names d_erase, which is not an allow entry')
    refused(lambda d: entry(d, 'w_gain').update(id='r_get'), 'r_get', 'the id is used twice')
    refused(lambda d: d['opt_ins'][0].update(id='w_end'), 'w_end', 'the id is used twice')


BAD_REGEX = ['(?=G)G', '(?!x)x', '(?<=a)b', '(G)\\1', '(?P<k>G)', '(?i)g', '^G', 'G$', '\\w+', '\\s', '\\bG', '\\x4',
             '\\xZZ', '\\', '*G', 'G{2', 'G{,3}', 'G{3,1}', 'G{1001}', 'G{99999}', 'G{1,x}', 'G*?', 'G++', 'G{2}{3}',
             '(G', '(*G)', 'G|*', 'G)', 'G]', 'G}', '[G', '[]', '[[]', '[a-]', '[a&&b]', '[a~~b]', '[^^]', '[z-a]',
             '[\\d-z]', '[a-\\d]', '[\\q]', 'é', '\t']
GOOD_REGEX = ['', 'G|M', '(G|)M', '(?:G)+', '[GM]\\?\\n', '[^\\x00-\\x1f]{1,3}',
              '\\d{2,}\\.\\-\\/\\{\\}\\[\\]\\(\\)\\|\\*\\+\\?\\^\\$\\\\', '[\\]\\[\\-\\^\\d]', '\\x7f\\xFF.\\r\\t',
              'a{0}b{3}c{1,1000}']


@pytest.mark.parametrize('pattern', BAD_REGEX)
def test_a_regex_outside_the_portable_subset_is_refused(pattern):
    assert pg.regex_problem(pattern)
    refused(lambda d: entry(d, 'r_get')['match'].update(pattern=pattern), 'r_get',
            'the regex is outside the portable subset')


@pytest.mark.parametrize('pattern', GOOD_REGEX)
def test_portable_patterns_pass(pattern):
    assert pg.regex_problem(pattern) is None


def test_layouts_are_checked():
    refused(lambda d: d['frame_layouts'].append(copy.deepcopy(d['frame_layouts'][0])), 'blk_req',
            'the layout is defined twice')
    refused(lambda d: layout(d, 'blk_req')['fields'][1].update(name='op'), 'blk_req', 'a field name is used twice')
    refused(lambda d: layout(d, 'blk_write')['length'].update(field='size'), 'blk_write',
            'the length field size is not a field of the layout')
    refused(lambda d: layout(d, 'env')['payload'].update(layout='nope'), 'env',
            'the payload names the undeclared layout nope')
    refused(lambda d: layout(d, 'env')['payload'].update(layout='env'), 'env', 'the payload layouts form a cycle')

    def two_cycle(d):
        layout(d, 'inner')['payload'] = {'start': 0, 'end': -1, 'layout': 'env'}
    refused(two_cycle, 'env', 'the payload layouts form a cycle')


def test_the_image_policy_is_checked():
    refused(lambda d: d['image_policy']['writable'][0].update(length=9), 'body',
            'the range 2..11 leaves the 10-byte image')
    refused(lambda d: d['image_policy']['preserved'][0].update(length=3), 'body',
            'the writable range overlaps the preserved range head')
    refused(lambda d: d['image_policy']['writable'].append(w({'id': 'more', 'start': 9, 'length': 1})), 'more',
            'the writable range overlaps the writable range body')
    refused(lambda d: d['image_policy']['preserved'][1].update(id='body'), 'body', 'the policy part id is used twice')
    refused(lambda d: d.pop('block_plan'), 'image_policy', 'needs a block_plan (the image size)')
    assert problems_after(lambda d: d['image_policy']['preserved'].append(w({'id': 'h2', 'start': 1, 'length': 1}))) == []


# ---------------------------------------------------------------------------------------------- deciding

def test_each_kind_admits_and_the_write_path_includes_the_read_path():
    g = gate()
    assert admits(g, b'ID\n') == 'r_ident'
    assert admits(g, b'G?\n') == 'r_get'
    assert admits(g, rd(0, 4)) == 'r_block'
    assert admits(g, ctl()) == 'r_ctl'
    assert admits(g, b'NAME=A\n') == 'r_name'
    x = gate('write')
    assert admits(x, wr(0, [1, 2, 3, 4])) == 'w_block'
    assert admits(x, b'G 5\n') == 'w_gain'
    assert admits(x, b'END\n') == 'w_end'
    assert admits(x, b'ID\n') == 'r_ident'
    assert x.check(b'ID\n') == {'decision': 'admit', 'entry': 'r_ident', 'path': 'write', 'refinement': False}


def test_literal_and_regex_match_the_whole_frame():
    g = gate()
    for f in (b'ID\n\n', b'ID', b'xID\n', b'G?\nG?\n', b'g?\n', b'G?\r'):
        assert refusal(g, f) == {'decision': 'refuse', 'refusal': 'not_admitted', 'path': 'read'}


def test_predicates_at_and_around_their_edges():
    g = gate()
    bad_op = sealed([0x53, 0, 4])
    assert refusal(g, bad_op)['refusal'] == 'not_admitted'
    assert refusal(g, env(inner(0x0201, 1, 0, 16, 1)))['refusal'] == 'not_admitted'
    assert [g.check(ctl(sel=s))['decision'] for s in (0, 1, 2, 3)] == ['refuse', 'admit', 'admit', 'refuse']
    assert [g.check(ctl(mode=m))['decision'] for m in (0, 3, 4)] == ['admit', 'admit', 'refuse']
    assert admits(g, b'NAME=B\n') == 'r_name'
    for f in (b'NAME=C\n', b'NAME\n', b'NAMX=A\n'):
        assert refusal(g, f)['refusal'] == 'not_admitted'
    assert [g.check(rd(a, n))['decision'] for a, n in ((6, 4), (0, 10), (7, 4), (0, 11))] == \
        ['admit', 'admit', 'refuse', 'refuse']
    assert [g.check(ctl(addr=a, n=n))['decision'] for a, n in ((16, 0), (15, 1), (4090, 6), (4090, 7))] == \
        ['admit', 'refuse', 'admit', 'refuse']
    assert refusal(g, sealed([0x52, 0, 4, 0]))['refusal'] == 'not_admitted'   # frame_length
    assert refusal(g, env(inner(0x0102, 1, 0, 16, 1) + b'\x00'))['refusal'] == 'not_admitted'   # payload_length
    x = gate('write')
    assert [admits(x, f) for f in (b'G 0\n', b'G 15\n', b'G 015\n')] == ['w_gain'] * 3
    assert refusal(x, b'G 16\n') == {'decision': 'refuse', 'refusal': 'denied', 'deny': 'd_set'}
    assert admits(x, wr(0, [9])) == 'w_block'
    for f in (wr(0, []), wr(0, [1, 2, 3, 4, 5])):
        assert refusal(x, f)['refusal'] == 'not_admitted'


def test_broken_framing_does_not_match():
    g = gate()
    bad_sum = rd(0, 4)[:-1] + bytes([rd(0, 4)[-1] ^ 1])
    long_env = bytearray(ctl())
    long_env[1] = 11
    bad_env = ctl()[:-1] + bytes([ctl()[-1] ^ 0x80])
    for f in (bad_sum, b'\x52\x00', bytes(long_env), bad_env, b'NAME=A', b'NAME=A\n\n', b'NAME=A\nX\n'):
        assert refusal(g, f)['refusal'] == 'not_admitted', f
    x = gate('write')
    short = sealed([0x57, 0, 3, 1, 2])
    for f in (short, b'G 5', b'G 5x\n', b'G \n', b'G -1\n', b'G 1234567890123456789\n'):
        assert x.check(f)['decision'] == 'refuse', f


@pytest.mark.parametrize('ck, payload', [
    ({'kind': 'sum8', 'start': 3, 'end': 1, 'at': -1}, None),
    ({'kind': 'sum8', 'start': 0, 'end': -1, 'at': 99}, None),
    ({'kind': 'sum8', 'start': 0, 'end': -1, 'at': -99}, None),
    ({'kind': 'sum8', 'start': 0, 'end': 99, 'at': -1}, None),
    (SUM, {'start': 5, 'end': 3}),
])
def test_spans_that_leave_the_frame_do_not_match(ck, payload):
    d = demo()
    layout(d, 'blk_req')['checksum'] = ck
    if payload:
        layout(d, 'blk_req')['payload'] = payload
    assert refusal(gate(proto=d), rd(0, 4))['refusal'] == 'not_admitted'
    d = demo()
    layout(d, 'blk_req')['checksum'] = {'kind': 'sum8', 'start': 0, 'end': 3, 'at': 3}
    assert admits(gate(proto=d), rd(0, 4)) == 'r_block'


# ---- the checksum kinds of schema 1.2.0 (issue 473): the twin computes both and refuses a kind it does not know

def ones16_bytes(span, order):
    """The checksum bytes of a ones16 span, worked out with plain loops, apart from the twin's arithmetic."""
    data = bytes(span) + (b'\x00' if len(span) % 2 else b'')
    total = sum(int.from_bytes(data[i:i + 2], order) for i in range(0, len(data), 2))
    while total > 0xFFFF:
        total = (total & 0xFFFF) + (total >> 16)
    return (0xFFFF - total).to_bytes(2, order)


def kind_gate(ck, length, path='read', version='1.2.0', any_op=False):
    d = demo()
    d['schema_version'] = version
    layout(d, 'blk_req')['checksum'] = ck
    entry(d, 'r_block')['match']['where'][1] = {'frame_length': [length, length]}
    if any_op:
        entry(d, 'r_block')['match']['where'] = [{'frame_length': [length, length]}]
    return gate(path, proto=d)


@pytest.mark.parametrize('order', ['be', 'le'])
@pytest.mark.parametrize('start', [0, 1])
def test_a_ones16_checksum_decides_the_match_in_both_orders_for_odd_and_even_spans(order, start):
    g = kind_gate({'kind': 'ones16', 'start': start, 'end': -2, 'at': -2, 'byte_order': order}, 5)
    span = bytes([0x52, 0, 4])[start:]
    good = bytes([0x52, 0, 4]) + ones16_bytes(span, 'big' if order == 'be' else 'little')
    assert admits(g, good) == 'r_block'
    for at in (2, 3, 4):
        bad = bytearray(good)
        bad[at] ^= 1
        # a changed byte outside the span is no change of the checksum
        if at >= start or at >= 3:
            assert refusal(g, bytes(bad))['refusal'] == 'not_admitted', (order, start, at)
    swapped = good[:3] + good[:2:-1]
    assert swapped != good
    assert refusal(g, swapped)['refusal'] == 'not_admitted'


@pytest.mark.parametrize('order', ['be', 'le'])
def test_a_ones16_checksum_folds_every_carry_and_has_no_special_case_for_zero_or_ffff(order):
    for frame, ok in ((b'\xff\xff\xff\xff\x00\x01\xff\xfe', True), (b'\x00\x00\xff\xff', True),
                      (b'\xff\xff\x00\x00', True), (b'\xff\xff\xff\xff', False)):
        g = kind_gate({'kind': 'ones16', 'start': 0, 'end': -2, 'at': -2, 'byte_order': order}, len(frame),
                      any_op=True)
        assert (g.check(frame)['decision'] == 'admit') is ok, (frame, order)
    # the stored checksum inside the span counts as zero: the span is the first four bytes, the checksum bytes 2 and 3
    g = kind_gate({'kind': 'ones16', 'start': 0, 'end': -1, 'at': 2, 'byte_order': order}, 5,
                  any_op=True)
    assert admits(g, b'\x52\x01\xad\xfe\x04') == 'r_block'
    assert refusal(g, b'\x52\x01\xad\xfd\x04')['refusal'] == 'not_admitted'


def test_an_inv_sum8_plus_checksum_inverts_the_sum_first_and_then_adds_the_constant():
    for constant in (0, 1, 90, 255):
        g = kind_gate({'kind': 'inv_sum8_plus', 'start': 0, 'end': -1, 'at': -1, 'constant': constant}, 4)
        body = bytes([0x52, 0, 4])
        good = body + bytes([((255 - sum(body)) + constant) & 0xFF])
        assert admits(g, good) == 'r_block'
        for bad in (body + bytes([sum(body) & 0xFF]), body + bytes([~(sum(body) + constant) & 0xFF]),
                    bytes([0x52, 0, 5]) + good[3:]):
            if bad != good:
                assert refusal(g, bad)['refusal'] == 'not_admitted', constant
    # a span of the first byte only: 0x52 inverts to 0xad, plus 5 is 0xb2
    g = kind_gate({'kind': 'inv_sum8_plus', 'start': 0, 'end': 1, 'at': -1, 'constant': 5}, 4)
    assert admits(g, bytes([0x52, 0, 0, 0xB2])) == 'r_block'
    assert refusal(g, bytes([0x52, 0, 0, 0xAD]))['refusal'] == 'not_admitted'
    # the stored byte inside the span is summed as it is: x = 255 - (0x52 + x) + 1, so 2x = 0xae and x = 0x57
    g = kind_gate({'kind': 'inv_sum8_plus', 'start': 0, 'end': 4, 'at': 3, 'constant': 1}, 4)
    assert admits(g, bytes([0x52, 0, 0, 0x57])) == 'r_block'
    assert refusal(g, bytes([0x52, 0, 0, 0xB2]))['refusal'] == 'not_admitted'
    # constant 0: 2x = 0xad is odd, no byte matches
    g = kind_gate({'kind': 'inv_sum8_plus', 'start': 0, 'end': 4, 'at': 3, 'constant': 0}, 4)
    assert all(g.check(bytes([0x52, 0, 0, x]))['decision'] == 'refuse' for x in range(256))


@pytest.mark.parametrize('ck', [
    {'kind': 'ones16', 'start': 0, 'end': 99, 'at': -2, 'byte_order': 'be'},
    {'kind': 'ones16', 'start': 0, 'end': -2, 'at': -1, 'byte_order': 'be'},
    {'kind': 'ones16', 'start': 0, 'end': -2, 'at': 99, 'byte_order': 'be'},
    {'kind': 'ones16', 'start': 3, 'end': 1, 'at': -2, 'byte_order': 'be'},
    {'kind': 'inv_sum8_plus', 'start': 0, 'end': 99, 'at': -1, 'constant': 0},
    {'kind': 'inv_sum8_plus', 'start': 0, 'end': -1, 'at': 99, 'constant': 0},
])
def test_a_span_or_a_stored_checksum_outside_the_frame_does_not_match_the_new_kinds(ck):
    for frame in (rd(0, 4) + b'\x00', rd(0, 4)):
        assert refusal(kind_gate(ck, len(frame)), frame)['refusal'] == 'not_admitted'
    ones = kind_gate({'kind': 'ones16', 'start': 0, 'end': -2, 'at': -2, 'byte_order': 'be'}, 5)
    good = bytes([0x52, 0, 4]) + ones16_bytes(bytes([0x52, 0, 4]), 'big')
    assert admits(ones, good) == 'r_block'
    assert all(ones.check(good[:n])['decision'] == 'refuse' for n in range(len(good)))


@pytest.mark.parametrize('order, frame', [('be', b'\xff\x00\xff'), ('le', b'\x00\xff\xff')])
def test_a_ones16_checksum_with_only_one_byte_inside_the_frame_does_not_match(order, frame):
    # the full checksum is 0x00ff, so the one stored byte 0xff read as a number would be equal to it
    g = kind_gate({'kind': 'ones16', 'start': 0, 'end': 2, 'at': -1, 'byte_order': order}, 3, any_op=True)
    assert refusal(g, frame)['refusal'] == 'not_admitted'


def test_the_new_kinds_admit_nothing_that_no_entry_admits_and_deny_still_wins():
    ck = {'kind': 'ones16', 'start': 0, 'end': -2, 'at': -2, 'byte_order': 'be'}
    g = kind_gate(ck, 5)
    other = bytes([0x41, 0, 4])
    assert refusal(g, other + ones16_bytes(other, 'big'))['refusal'] == 'not_admitted'
    d = demo()
    d['schema_version'] = '1.2.0'
    layout(d, 'blk_req')['checksum'] = ck
    entry(d, 'r_block')['match']['where'][1] = {'frame_length': [5, 5]}
    d['deny'].append(w({'id': 'd_new_kind', 'match': {'kind': 'structured', 'layout': 'blk_req',
                                                      'where': [{'field': 'addr', 'equals': 0}]}}))
    g = gate(proto=d)
    zero, one = bytes([0x52, 0, 4]), bytes([0x52, 1, 4])
    denied = refusal(g, zero + ones16_bytes(zero, 'big'))
    assert (denied['refusal'], denied['deny']) == ('denied', 'd_new_kind')
    assert admits(g, one + ones16_bytes(one, 'big')) == 'r_block'
    # a frame of the write set only is refused on the read path
    d = demo()
    d['schema_version'] = '1.2.0'
    layout(d, 'blk_write')['checksum'] = {'kind': 'inv_sum8_plus', 'start': 0, 'end': -1, 'at': -1, 'constant': 3}
    body = bytes([0x57, 0, 2, 1, 2])
    f = body + bytes([((255 - sum(body)) + 3) & 0xFF])
    assert admits(gate('write', proto=d), f) == 'w_block'
    assert refusal(gate('read', proto=d), f)['refusal'] == 'not_admitted'


NEW_KINDS = [{'kind': 'ones16', 'start': 0, 'end': -2, 'at': -2, 'byte_order': 'be'},
             {'kind': 'inv_sum8_plus', 'start': 0, 'end': -1, 'at': -1, 'constant': 1}]


@pytest.mark.parametrize('ck', NEW_KINDS)
def test_the_loader_needs_schema_1_2_0_for_a_new_kind(ck):
    def at(version):
        def edit(d):
            d['schema_version'] = version
            d['frame_layouts'].append(w({'key': 'unused', 'kind': 'binary', 'fields': OP3, 'checksum': ck}))
        return edit
    assert problems_after(at('1.2.0')) == []
    refused(at('1.1.0'), 'unused', ck['kind'])
    refused(at('1.1.0'), 'unused', '1.2.0')
    with pytest.raises(pg.RuleError):
        d = demo()
        at('0.3.31')(d)
        pg.load(d)


@pytest.mark.parametrize('version', ['1.1.0', '1.2.0'])
def test_the_loader_refuses_an_unknown_checksum_kind_and_names_the_layout(version):
    def edit(d):
        d['schema_version'] = version
        d['frame_layouts'].append(w({'key': 'unused', 'kind': 'binary', 'fields': OP3,
                                     'checksum': {'kind': 'crc8', 'start': 0, 'end': -1, 'at': -1}}))
    refused(edit, 'unused', 'crc8')
    d = demo()
    edit(d)
    with pytest.raises(pg.RuleError, match='unused'):
        pg.load(d)


def test_a_nested_payload_that_does_not_parse_does_not_match():
    d = demo()
    entry(d, 'r_ctl')['match']['where'] = [{'payload': [{'field': 'sel', 'equals': 1}]}]
    g = gate(proto=d)
    assert admits(g, ctl(addr=0, n=0)) == 'r_ctl'
    assert refusal(g, env(b'\x01\x02\x01'))['refusal'] == 'not_admitted'


def test_a_predicate_of_the_other_value_kind_never_matches():
    d = demo()
    entry(d, 'w_gain')['match']['where'] = [{'field': 'key', 'equals': 7}]
    entry(d, 'w_end')['match'] = {'kind': 'structured', 'layout': 'blk_write', 'where': [{'field': 'op', 'equals': 'W'}]}
    entry(d, 'w_any_mode')['match']['where'] = [{'field': 'key', 'range': [0, 9]}]
    del entry(d, 'w_any_mode')['opt_in']
    entry(d, 'w_mode')['match']['where'] = [{'address_range': {'address': 'key', 'length': 'value', 'lo': 0, 'hi': 99}}]
    del d['deny']
    x = gate('write', proto=d)
    for f in (b'G 5\n', b'M 3\n'):
        assert refusal(x, f)['refusal'] == 'not_admitted', f
    assert admits(x, wr(0, [1])) == 'w_block'


def test_refinements_are_not_implemented_the_twin_admits_the_kit_match_and_flags_it():
    x = gate('write')
    assert x.check(b'M 3\n') == {'decision': 'admit', 'entry': 'w_mode', 'path': 'write', 'refinement': True}


def test_deny_wins_and_is_lifted_only_when_every_admitter_is_excepted():
    r = gate()
    assert refusal(r, b'M?\n') == {'decision': 'refuse', 'refusal': 'denied', 'deny': 'd_mode_query'}
    assert refusal(r, b'ERASE\n')['deny'] == 'd_erase'
    assert admits(gate('write'), b'M 2\n') == 'w_mode'
    assert refusal(gate('write', ['expert']), b'M 2\n')['deny'] == 'd_set'
    assert refusal(gate('write'), b'Q 1\n')['deny'] == 'd_set'


def test_paths_and_opt_ins():
    r = gate('read', ['expert'])
    assert refusal(r, b'END\n') == {'decision': 'refuse', 'refusal': 'not_admitted', 'path': 'read'}
    assert refusal(r, b'G 5\n')['refusal'] == 'denied'
    off = {'decision': 'refuse', 'refusal': 'opt_in_disabled', 'entry': 'r_diag', 'opt_in': 'diag'}
    assert refusal(gate(), b'DIAG\n') == off
    assert admits(gate('read', ['diag']), b'DIAG\n') == 'r_diag'
    assert refusal(gate('write', ['diag']), b'DIAG\n') == off
    d = demo()
    del d['deny']
    assert refusal(gate('write', proto=d), b'M 77\n') == \
        {'decision': 'refuse', 'refusal': 'opt_in_disabled', 'entry': 'w_any_mode', 'opt_in': 'expert'}
    assert admits(gate('write', ['expert'], proto=d), b'M 77\n') == 'w_any_mode'


def test_construction_errors():
    with pytest.raises(pg.RuleError, match='nope: enabling an undeclared opt-in'):
        gate('read', ['diag', 'nope'])
    with pytest.raises(pg.RuleError, match='unknown path'):
        gate('sideways')
    d = demo()
    entry(d, 'r_get')['match']['pattern'] = '(?=x)'
    with pytest.raises(pg.RuleError, match='^r_get: '):
        gate(proto=d)


def test_session_bounds_and_targets_only_narrow():
    exceeded = {'decision': 'refuse', 'refusal': 'bound_exceeded', 'entry': 'r_block', 'bound': 'image_length'}
    assert refusal(gate(bounds={'image_length': 6}), rd(6, 4)) == exceeded
    assert admits(gate(bounds={'image_length': 6}), rd(2, 4)) == 'r_block'
    assert refusal(gate(bounds={}), rd(0, 1)) == exceeded
    assert admits(gate('write', target='DEMO1'), wr(0, [1])) == 'w_block'
    assert refusal(gate('write', target='OTHER'), wr(0, [1]))['refusal'] == 'not_admitted'
    d = demo()
    entry(d, 'r_block')['match']['where'] = [
        {'address_range': {'address': 'addr', 'length': 'len', 'lo': 0, 'hi': 10, 'bound': 'first'}},
        {'address_range': {'address': 'addr', 'length': 'len', 'lo': 0, 'hi': 10, 'bound': 'second'}},
        {'field': 'op', 'equals': 0x52}]
    assert refusal(gate(proto=d), rd(0, 4))['bound'] == 'first'
    assert refusal(gate(proto=d), sealed([0x51, 0, 4]))['refusal'] == 'not_admitted'
    d = demo()
    entry(d, 'd_erase')['match'] = copy.deepcopy(entry(d, 'r_block')['match'])
    assert refusal(gate(proto=d, bounds={}), rd(0, 4))['deny'] == 'd_erase'
    frames = [b'ID\n', b'G?\n', b'M?\n', b'DIAG\n', b'END\n', b'G 5\n', b'M 4\n', b'M 3\n', b'NAME=A\n', rd(0, 4),
              rd(6, 4), wr(0, [1, 2]), wr(6, [1, 2, 3, 4]), ctl()]
    for path in ('read', 'write'):
        for opt in ((), ('diag',), ('expert',)):
            base = gate(path, opt)
            for target, bounds in (('DEMO1', None), ('OTHER', None), (None, {'image_length': 6}), (None, {})):
                narrow = gate(path, opt, target, bounds)
                for f in frames:
                    a, b = base.check(f), narrow.check(f)
                    if b['decision'] == 'admit':
                        assert a['decision'] == 'admit' and a['entry'] == b['entry'], f


def test_main_prints_one_decision_per_frame(tmp_path, capsys):
    p = tmp_path / 'protocol.json'
    p.write_text(json.dumps(demo()), encoding='utf-8')
    assert pg.main([str(p), '--path', 'read', '--bound', 'image_length=10', b'ID\n'.hex(), rd(0, 4).hex()]) == 0
    out = [json.loads(line) for line in capsys.readouterr().out.splitlines()]
    assert [o['entry'] for o in out] == ['r_ident', 'r_block']
    assert pg.main([str(p), '--path', 'write', '--opt-in', 'nope']) == 1
    assert 'enabling an undeclared opt-in' in capsys.readouterr().err
    assert pg.main([str(p), '--path', 'write', '--target', 'DEMO1', '--opt-in', 'expert']) == 0


def test_the_twin_holds_no_frame_of_the_pack():
    """Every rule comes from the dictionary: no literal, pattern or key of the toyclone pack is in the twin's source."""
    source = (ROOT / 'tools' / 'protocol_gate.py').read_text(encoding='utf-8')
    toy = json.loads((ROOT / 'packs' / 'toyclone' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    needles = set()
    for name in ('read_allowlist', 'write_set', 'deny'):
        for e in toy[name]:
            m = e['match']
            if m['kind'] == 'literal':
                raw = bytes.fromhex(m['bytes'])
                needles |= {m['bytes'], raw.decode('latin-1').strip(), repr(raw)[2:-1]}
            elif m['kind'] == 'regex':
                needles.add(m['pattern'])
            else:
                for p in m['where']:
                    if isinstance(p.get('equals'), str):
                        needles.add(p['equals'])
    for lay in toy['frame_layouts']:
        if lay['kind'] == 'text':
            needles |= {lay['terminator'], lay['separator']}
    for item in toy['items']:
        needles |= {item['get'], item['set'].split(' ')[0]}
    assert len(needles) > 8
    for n in needles:
        # as a string literal anywhere, and as plain text when it is long enough to mean something
        assert "'%s'" % n not in source and '"%s"' % n not in source, n
        assert len(n) < 4 or n not in source, n


@pytest.mark.integration
def test_the_twin_reproduces_the_recorded_corpus():
    corpus = json.loads((ROOT / 'conformance' / 'toyclone' / 'gate' / 'corpus.json').read_text(encoding='utf-8'))
    proto = json.loads((ROOT / corpus['protocol']).read_text(encoding='utf-8'))
    gates = {c['name']: pg.Gate(proto, c['path'], c['opt_ins'], c['target'], c['bounds']) for c in corpus['configs']}
    assert len(corpus['cases']) > 500
    for case in corpus['cases']:
        assert gates[case['config']].check(bytes.fromhex(case['frame'])) == case['twin'], case


def test_the_script_runs_as_a_program(tmp_path, monkeypatch, capsys):
    import runpy
    p = tmp_path / 'protocol.json'
    p.write_text(json.dumps(demo()), encoding='utf-8')
    monkeypatch.setattr(sys, 'argv', ['protocol_gate.py', str(p), '--path', 'read', b'ID\n'.hex()])
    with pytest.raises(SystemExit) as done:
        runpy.run_path(str(ROOT / 'tools' / 'protocol_gate.py'), run_name='__main__')
    assert done.value.code == 0
    assert json.loads(capsys.readouterr().out)['entry'] == 'r_ident'


# ---------------------------------------------------------------------------------------------- vendor requests

def vendor_demo():
    """The demo dictionary with a made-up vendor table (the same as the Rust unit tier's)."""
    p = demo()
    p['vendor_control'] = {
        'requests': [
            w({'id': 'v_rate', 'direction': 'out', 'request': 1, 'value': {'lo': 0, 'hi': 100}, 'index': 0,
               'length': {'min': 0, 'max': 0}, 'paths': ['read', 'write']}),
            w({'id': 'v_rate_wide', 'direction': 'out', 'request': 1, 'value': {'lo': 0, 'hi': 200}, 'index': 0,
               'length': {'min': 0, 'max': 0}, 'paths': ['write']}),
            w({'id': 'v_status', 'direction': 'in', 'request': 2, 'value': 0, 'index': {'lo': 1, 'hi': 3},
               'length': {'min': 1, 'max': 4}, 'paths': ['read'], 'opt_in': 'diag'}),
            w({'id': 'v_expert', 'direction': 'out', 'request': 3, 'value': 7, 'index': 0,
               'length': {'min': 2, 'max': 2}, 'paths': ['read', 'write'], 'opt_in': 'expert'}),
            w({'id': 'v_expert_plain', 'direction': 'out', 'request': 3, 'value': 7, 'index': 0,
               'length': {'min': 2, 'max': 2}, 'paths': ['write']}),
        ],
        'deny': [
            w({'id': 'v_no_zero', 'direction': 'out', 'request': 1, 'value': 0, 'index': 0,
               'length': {'min': 0, 'max': 0}}),
            w({'id': 'v_no_erase', 'direction': 'out', 'request': 9, 'value': {'lo': 0, 'hi': 65535},
               'index': {'lo': 0, 'hi': 65535}, 'length': {'min': 0, 'max': 65535}}),
        ],
    }
    return p


def vendor_entry(p, id_):
    return next(e for k in ('requests', 'deny') for e in p['vendor_control'][k] if e['id'] == id_)


def vendor_problems(edit):
    p = vendor_demo()
    edit(p)
    return pg.problems(p)


def test_the_vendor_table_loads():
    assert pg.problems(vendor_demo()) == []


@pytest.mark.parametrize('target,new_id', [('v_rate', 'r_ident'), ('v_no_zero', 'd_set'), ('v_status', 'diag'),
                                           ('v_no_erase', 'v_rate'), ('v_expert', 'v_rate')])
def test_a_vendor_id_is_unique_across_every_list(target, new_id):
    found = vendor_problems(lambda p: vendor_entry(p, target).update(id=new_id))
    assert found == ['%s: the id is used twice (ids are unique across the gate lists)' % new_id]


def test_the_vendor_entry_refusals_name_the_entry():
    assert vendor_problems(lambda p: vendor_entry(p, 'v_status').update(opt_in='nope')) == [
        'v_status: names the undeclared opt-in nope']
    assert vendor_problems(lambda p: vendor_entry(p, 'v_rate').update(value={'lo': 9, 'hi': 8})) == [
        'v_rate: the value range has lo 9 above hi 8']
    assert vendor_problems(lambda p: vendor_entry(p, 'v_no_erase').update(index={'lo': 2, 'hi': 1})) == [
        'v_no_erase: the index range has lo 2 above hi 1']
    assert vendor_problems(lambda p: vendor_entry(p, 'v_status').update(length={'min': 5, 'max': 4})) == [
        'v_status: the length bounds have min 5 above max 4']
    assert vendor_problems(lambda p: vendor_entry(p, 'v_rate').update(paths=[])) == [
        'v_rate: paths must name at least one path']
    assert vendor_problems(lambda p: vendor_entry(p, 'v_rate').update(paths=['read', 'write', 'read'])) == [
        'v_rate: paths names read twice']


def test_an_in_header_that_fills_the_in_buffer_is_refused():
    def usb(header):
        return lambda p: p.update(usb=w({'match': {'vendor_id': 1, 'product_id': 2}, 'interface': 0, 'endpoint_out': 1,
                                         'endpoint_in': 129, 'in_buffer_size': 8, 'in_header_bytes': header,
                                         'send_timeout_ms': 1, 'recv_timeout_ms': 1}))
    assert vendor_problems(usb(7)) == []
    assert vendor_problems(usb(8)) == ['usb: in_header_bytes 8 must be below in_buffer_size 8']
    no_header = vendor_demo()
    usb(0)(no_header)
    del no_header['usb']['in_header_bytes']
    assert pg.problems(no_header) == []


def vg(path, opt_ins=()):
    return pg.Gate(vendor_demo(), path, opt_ins)


def admit(entry, path):
    return {'decision': 'admit', 'entry': entry, 'path': path}


def refuse(**kw):
    return dict(decision='refuse', **kw)


def test_a_vendor_request_is_admitted_on_exactly_the_paths_of_its_entry():
    assert vg('read').check_vendor('out', 1, 100, 0, 0) == admit('v_rate', 'read')
    assert vg('read').check_vendor('out', 1, 150, 0, 0) == refuse(refusal='not_admitted', path='read')
    assert vg('write').check_vendor('out', 1, 150, 0, 0) == admit('v_rate_wide', 'write')
    assert vg('write').check_vendor('out', 1, 50, 0, 0) == admit('v_rate', 'write')
    assert vg('write', ['diag']).check_vendor('in', 2, 0, 1, 1) == refuse(refusal='not_admitted', path='write')
    assert pg.Gate(demo(), 'read').check_vendor('out', 1, 5, 0, 0) == refuse(refusal='not_admitted', path='read')


def test_every_vendor_field_must_be_inside_the_entry():
    g = vg('read', ['diag'])
    no = refuse(refusal='not_admitted', path='read')
    assert g.check_vendor('in', 2, 0, 1, 1) == admit('v_status', 'read')
    for args in (('out', 1, 101, 0, 0), ('out', 1, 50, 1, 0), ('in', 2, 0, 0, 1), ('in', 2, 0, 4, 1),
                 ('in', 2, 1, 1, 1), ('out', 4, 50, 0, 0), ('in', 1, 50, 0, 0), ('out', 1, 50, 0, 1),
                 ('in', 2, 0, 1, 0), ('in', 2, 0, 1, 5)):
        assert g.check_vendor(*args) == no, args


def test_a_vendor_opt_in_must_be_open_on_the_path_and_deny_always_wins():
    status = ('in', 2, 0, 2, 2)
    off = refuse(refusal='opt_in_disabled', entry='v_status', opt_in='diag')
    assert vg('read').check_vendor(*status) == off
    assert vg('read', ['expert']).check_vendor(*status) == off
    assert vg('read', ['diag']).check_vendor(*status) == admit('v_status', 'read')
    expert = ('out', 3, 7, 0, 2)
    assert vg('read').check_vendor(*expert) == refuse(refusal='opt_in_disabled', entry='v_expert', opt_in='expert')
    assert vg('write').check_vendor(*expert) == admit('v_expert_plain', 'write')
    assert vg('write', ['expert']).check_vendor(*expert) == admit('v_expert', 'write')
    for path in ('read', 'write'):
        assert vg(path).check_vendor('out', 1, 0, 0, 0) == refuse(refusal='denied', deny='v_no_zero')
        assert vg(path).check_vendor('out', 9, 65535, 65535, 3) == refuse(refusal='denied', deny='v_no_erase')
        assert vg(path).check_vendor('in', 9, 0, 0, 0) == refuse(refusal='not_admitted', path=path)


@pytest.mark.integration
def test_the_twin_reproduces_the_recorded_vendor_corpus():
    corpus = json.loads((ROOT / 'conformance' / 'toyclone' / 'gate' / 'vendor_corpus.json').read_text(encoding='utf-8'))
    proto = json.loads((ROOT / corpus['protocol']).read_text(encoding='utf-8'))
    gates = {c['name']: pg.Gate(proto, c['path'], c['opt_ins']) for c in corpus['configs']}
    assert len(corpus['cases']) > 300
    kinds = set()
    for case in corpus['cases']:
        r = case['request']
        length = len(bytes.fromhex(r['data'])) if r['direction'] == 'out' else r['length']
        got = gates[case['config']].check_vendor(r['direction'], r['request'], r['value'], r['index'], length)
        assert got == case['twin'], case
        kinds.add(got.get('refusal'))
    assert kinds == {None, 'denied', 'not_admitted', 'opt_in_disabled'}


def toy_after(fn):
    toy = json.loads((ROOT / 'packs' / 'toyclone' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    fn(toy)
    return pg.problems(toy)


def test_request_framing_is_checked_by_the_loader():
    def old(d):
        d['schema_version'] = '0.3.19'

    def undeclared(d):
        entry(d, 'rd_padded')['request_framing'] = 'no_such_framing'

    def wrong_kind(d):
        d['framings'].append({'key': 'tc_other', 'kind': 'other'})
        entry(d, 'rd_padded')['request_framing'] = 'tc_other'

    assert any(p.startswith('rd_padded: request_framing needs a schema_version') for p in toy_after(old))
    for version in ('0.3.20', '0.3.21'):
        def older(d, version=version):
            d['schema_version'] = version

        assert any(p.startswith('rd_padded: request_framing needs a schema_version of 0.3.22 or above')
                   for p in toy_after(older))
    assert any(p.startswith('rd_padded: request_framing names the undeclared framing no_such_framing')
               for p in toy_after(undeclared))
    assert any(p.startswith('rd_padded: request_framing names tc_other, which is not a fixed_padded framing')
               for p in toy_after(wrong_kind))


def toypacket_after(fn):
    toy = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    fn(toy)
    return pg.problems(toy)


def credential(d, id_):
    return next(e for e in d['credential_allowlist'] if e['id'] == id_)


def test_the_credential_rules_of_the_toypacket_pass():
    assert toypacket_after(lambda d: None) == []


def test_the_credential_section_needs_its_schema_version():
    def old(d):
        d['schema_version'] = '0.3.32'

    assert toypacket_after(old)[0] == ('credential_allowlist: the section credential_allowlist needs a schema_version '
                                       'of 0.3.33 or above')


def test_an_ordinary_rule_may_not_admit_a_credential_layout():
    def on_unlock(d):
        d['read_allowlist'].append({'id': 'zz_rule', 'match': {'kind': 'structured', 'layout': 'tp_unlock'}})

    def on_relock(d):
        d['write_set'].append({'id': 'zz_rule', 'match': {'kind': 'structured', 'layout': 'tp_relock'}})

    def no_relock(d):
        del d['unlock'][0]['relock']
        del d['credential_allowlist'][1]
        d['write_set'].append({'id': 'zz_rule', 'match': {'kind': 'structured', 'layout': 'tp_relock'}})

    got = toypacket_after(on_unlock)[0]
    assert got.startswith('zz_rule: the entry in read_allowlist matches the layout tp_unlock')
    assert 'tp_unlock_rw' in got
    assert toypacket_after(on_relock)[0].startswith('zz_rule: the entry in write_set matches the layout tp_relock')
    assert not any('which the unlock entry' in p for p in toypacket_after(no_relock))


@pytest.mark.parametrize('edit, needle', [
    (lambda d: credential(d, 'cr_relock').update(id='cr_unlock'), 'cr_unlock: the id is already used'),
    (lambda d: credential(d, 'cr_unlock').update(id=d['read_allowlist'][0]['id']), 'is already used in a gate section'),
    (lambda d: credential(d, 'cr_unlock').update(unlock='nope'), 'cr_unlock: "nope" is not a declared unlock entry'),
    (lambda d: credential(d, 'cr_unlock').update(frame='other'), 'cr_unlock: the frame "other" is not unlock or relock'),
    (lambda d: (d['unlock'][0].pop('relock'), d['credential_allowlist'].pop(0)),
     'cr_relock: the unlock entry "tp_unlock_rw" declares no re-lock'),
    (lambda d: credential(d, 'cr_unlock')['match'].update(kind='literal'),
     'cr_unlock: a credential entry needs a structured match'),
    (lambda d: credential(d, 'cr_unlock')['match'].update(layout='tp_relock'),
     'cr_unlock: the match layout "tp_relock" is not the unlock layout "tp_unlock"'),
    (lambda d: credential(d, 'cr_unlock')['match'].pop('layout'),
     'cr_unlock: the match layout "" is not the unlock layout "tp_unlock"'),
    (lambda d: credential(d, 'cr_unlock')['match'].update(where=[{'field': 'phrase', 'equals': 1}]),
     'cr_unlock: a where predicate names the secret field "phrase"'),
])
def test_each_credential_entry_refusal_names_the_entry(edit, needle):
    got = toypacket_after(edit)
    assert got and needle in got[0]
