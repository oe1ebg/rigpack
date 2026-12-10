"""Made-up foreign captures of toyclone read sessions (SPEC R11, capability P37): conformance/toyclone/capture_import/.

Every capture is built from the made-up read events of tools/make_fixtures.py (ident, then every block). Each has an
expected result: the JSON that `capture import FILE --radio toyclone --expect <image_a_basic>` prints with --json. The
expected results are computed here from the made-up facts; the Rust import is never called.

Cases:
  full_read.usb.json        USB monitor capture: bridge control requests, requests split over two bulk OUT records,
                            answers split over several bulk IN records, zero-length IN records
  full_read.wire.txt        wire log: comments, blank lines, spaced and unspaced hex, a split request and answers
  unexplained.wire.txt      the wire log with one made-up host frame (and its answer) that the read plan does not hold
  missing_answer.usb.json   USB monitor capture that ends after the request of the last block

The helper functions of make_fixtures (the toyclone protocol frames) are passed in as the module `mf`.
"""
import hashlib
import json

HOST, RADIO = 'host', 'radio'
EP_OUT, EP_IN = 2, 0x81
ANSWER_CHUNK = 100
INSERTED_REQ, INSERTED_ANS = b'TCXYZ\r\n', b'TCNO\r\n'
INSERT_AFTER = 3   # the inserted frame comes after the answer to this request of the plan
# The step of a pair is the step of the last `Progress` action before the planned `Send` (the ident and the first
# block have none).
BLOCK_STEP = 'read_block'

# made-up bridge control requests: (time, direction, (request_type, request, value, index, length), data)
CONTROLS = [
    (0, 'out', (64, 1, 3, 0, 0), b''),
    (1, 'in', (192, 2, 0, 0, 4), bytes.fromhex('a1b2c3d4')),
    (2, 'out', (64, 3, 7, 1, 2), bytes.fromhex('0102')),
]


def put_json(obj):
    return (json.dumps(obj, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')


def plan(mf, image):
    """[(request, answer)] of the made-up read: the ident, then every block in order."""
    out = [(mf.IDENT_REQ, mf.IDENT_ANS)]
    for a, n in mf.p_blocks():
        out.append((mf.p_read_req(a, n), mf.p_read_ans(a, image[a:a + n])))
    return out


class Timeline:
    """The data chunks of a capture, in order: (time, direction, bytes), and the zero-length IN records."""

    def __init__(self):
        self.chunks, self.zero = [], []   # zero: (time, position in the record order = len(chunks) at that time)
        self.requests, self.t = [], 0

    def host(self, parts):
        """One request frame sent in `parts`; the first part is at the current time."""
        first = len(self.chunks)
        for i, part in enumerate(parts):
            self.chunks.append((self.t + i, HOST, part))
        return first, self.t

    def radio(self, data, zero_in=False):
        """One answer in chunks; returns (chunk indexes, time of the completing chunk)."""
        idx, t = [], self.t + 5
        if zero_in:
            self.zero.append((self.t + 2, len(self.chunks)))
        for i in range(0, len(data), ANSWER_CHUNK):
            idx.append(len(self.chunks))
            self.chunks.append((t, RADIO, data[i:i + ANSWER_CHUNK]))
            last, t = t, t + 5
        self.t = last + 10
        return idx, last


def split(data, at):
    return [data[:at], data[at:]] if at else [data]


def build(mf, kind, with_insert=False, missing=False):
    """-> (timeline, request records), where a request record is a dict of its facts for the expected result."""
    image = mf.image_bytes(mf.fixture_images()['image_a_basic'])
    tl = Timeline()
    tl.t = 10
    reqs = []
    steps = plan(mf, image)
    for k, (req, ans) in enumerate(steps):
        parts = split(req, len(req) // 2 if k % 3 == 1 else (2 if k == 2 else 0))
        first, t = tl.host(parts)
        rec = {'req': req, 'time': t, 'step': BLOCK_STEP if k >= 2 else None, 'planned': True, 'chunks': [first]}
        reqs.append(rec)
        if missing and k == len(steps) - 1:
            rec['ans'] = None
            break
        idx, last = tl.radio(ans, zero_in=(kind == 'usb' and k % 2 == 0))
        rec.update(ans=ans, ans_time=last, ans_chunks=idx)
        if with_insert and k == INSERT_AFTER:
            first, t = tl.host([INSERTED_REQ])
            idx, last = tl.radio(INSERTED_ANS)
            reqs.append({'req': INSERTED_REQ, 'time': t, 'step': None, 'planned': False, 'chunks': [first],
                         'ans': INSERTED_ANS, 'ans_time': last, 'ans_chunks': idx})
    return image, tl, reqs, steps


def render_usb(tl):
    records = [{'time': t, 'kind': 'control', 'direction': d, 'endpoint': 0, 'data': data.hex(),
                'setup': dict(zip(('request_type', 'request', 'value', 'index', 'length'), s))}
               for t, d, s, data in CONTROLS]
    rows = [(t, d, data, i) for i, (t, d, data) in enumerate(tl.chunks)]
    zero = {pos: t for t, pos in tl.zero}
    out = []
    for i, (t, d, data, _) in enumerate(rows):
        if i in zero:
            out.append({'time': zero[i], 'kind': 'bulk', 'direction': 'in', 'endpoint': EP_IN, 'data': ''})
        out.append({'time': t, 'kind': 'bulk', 'direction': 'out' if d == HOST else 'in',
                    'endpoint': EP_OUT if d == HOST else EP_IN, 'data': data.hex()})
    # keep the time order of the whole list (the controls come first, the zero-length records sit between chunks)
    return {'schema_version': '1.0.0', 'format': 'usb_monitor', 'records': records + out}


def render_wire(tl):
    lines = ['# made-up wire log of a toyclone read', '# time direction hex', '']
    for i, (t, d, data) in enumerate(tl.chunks):
        h = data.hex()
        if i % 2:
            h = ' '.join(h[j:j + 2] for j in range(0, len(h), 2))
        lines.append('%d %s %s' % (t, '>' if d == HOST else '<', h))
        if i % 7 == 6:
            lines += ['', '# a pause in the log']
    return ('\n'.join(lines) + '\n').encode('utf-8')


def expected(mf, kind, image, tl, reqs, steps, missing=False):
    im = mf.fixture_images()['image_a_basic']
    pairs, rows, unexplained, missing_answers = [], [], [], []
    for i, r in enumerate(reqs):
        has = r['ans'] is not None
        pairs.append({'index': i, 'request_hex': r['req'].hex(), 'request_time': r['time'],
                      'answer_hex': r['ans'].hex() if has else None, 'answer_time': r['ans_time'] if has else None,
                      'step': r['step']})
        if not has:
            missing_answers.append({'index': i, 'time': r['time']})
        if not r['planned']:
            unexplained.append({'direction': HOST, 'time': r['time'], 'hex': r['req'].hex(), 'chunks': r['chunks'],
                                'reason': 'not_planned'})
            unexplained.append({'direction': RADIO, 'time': r['ans_time'], 'hex': r['ans'].hex(),
                                'chunks': r['ans_chunks'], 'reason': 'not_planned'})
    captured_planned = [r for r in reqs if r['planned']]
    n = len(captured_planned)
    for i in range(n):
        rows.append({'index': i, 'planned_hex': steps[i][0].hex(), 'captured_hex': captured_planned[i]['req'].hex(),
                     'verdict': 'equal'})
    chunks = {'host': sum(1 for c in tl.chunks if c[1] == HOST), 'radio': sum(1 for c in tl.chunks if c[1] == RADIO),
              'dropped_zero_length': len(tl.zero)}
    controls = []
    if kind == 'usb':
        controls = [{'time': t, 'direction': d, 'request_type': s[0], 'request': s[1], 'value': s[2], 'index': s[3],
                     'length': s[4], 'data': data.hex()} for t, d, s, data in CONTROLS]
    done = not missing
    return {
        'radio': 'toyclone', 'format': 'usb_monitor' if kind == 'usb' else 'wire_log',
        'identity': {'model': im['model'], 'firmware': im['firmware'], 'size': len(image)},
        'chunks': chunks, 'controls': controls, 'pairs': pairs, 'missing_answers': missing_answers,
        'unexplained': unexplained,
        'image': None if missing else {'size': len(image), 'sha256': hashlib.sha256(image).hexdigest(),
                                       'matches_expected': True},
        'image_failure': 'timeout' if missing else None,
        'compare': {'rows': rows, 'summary': {'planned': len(steps) if done else n, 'captured': len(reqs),
                                              'equal': n, 'first_non_equal': None, 'plan_complete': done}},
    }


def fixtures(mf):
    """-> {relative path under conformance/: bytes}."""
    out = {}
    for name, kind, ins, miss in (('full_read.usb.json', 'usb', False, False),
                                  ('full_read.wire.txt', 'wire', False, False),
                                  ('unexplained.wire.txt', 'wire', True, False),
                                  ('missing_answer.usb.json', 'usb', False, True)):
        image, tl, reqs, steps = build(mf, kind, ins, miss)
        base = 'toyclone/capture_import/'
        out[base + name] = put_json(render_usb(tl)) if kind == 'usb' else render_wire(tl)
        stem = name.rsplit('.', 1)[0]
        out[base + stem + '.expected.json'] = put_json(expected(mf, kind, image, tl, reqs, steps, miss))
    return out
