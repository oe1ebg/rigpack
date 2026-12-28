#!/usr/bin/env python3
"""Reference twin of the rigpack gate (SPEC R9, ADR 0012), driven only by a pack's protocol.json.

It holds no command string and no byte pattern of its own: every rule comes from the dictionary. It implements the kit
match kinds (literal, the portable regex subset, structured with frame layouts, framing and checksum checks and the
predicates), deny with except, opt-ins with their paths, and the run-time narrowing inputs (target identity, session
bounds). It also decides USB vendor control requests against the `vendor_control` table (schema 0.3.3, ADR 0015):
`Gate.check_vendor`. It does not implement pack refinements: an entry that names one is decided by its kit matcher alone, so the
twin admits at least what the Rust gate admits.

The padded request form (schema 0.3.22, capability P38, ADR 0033 approval (a)): an allow entry with a `request_framing`
(the key of a `fixed_padded` framing) decides only a frame that passes the strict check of that framing (`strict_valid`),
on its valid bytes, and never matches any other frame. Deny entries see the whole frame and the valid bytes under every
framing an allow entry names whose strict check the frame passes.

Credential frames (schema 0.3.33, P60, ADR 0040 WP-A2): the `credential_allowlist` entries admit only the unlock and
re-lock frames of a declared unlock entry, on the paths of that entry, and only in a gate built with the secret marker
(`Gate(..., marked=True)`, `--secret-marker`). Without it no credential entry decides and a credential frame gets the
default refusal (`not_admitted`). They are tried after the write set and the read allowlist; deny wins unless it lists
the entry in `except`. The marker carries no secret. The loader refuses the credential rule sets the Rust unlock loader
refuses, with the same entry id, before every other problem.

The check of gate rules is the Rust loader in crates/rigpack-proto/src/gate/. The loader part here (`problems`, `load`)
is its reference twin and refuses the same rule sets with the same messages. tools/spec_check.py does not call it.

Usage: protocol_gate.py PROTOCOL_JSON --path read|write [--opt-in ID]... [--target T] [--bound NAME=N]...
       [--secret-marker] HEX...
prints one decision per frame as JSON.
"""
import argparse
import json
import pathlib
import re
import sys

PATHS = ('read', 'write')
ALLOW_LISTS = ('read_allowlist', 'write_set')
FIELD_PREDICATES = ('equals', 'one_of', 'range')
OTHER_PREDICATES = ('address_range', 'frame_length', 'payload_length', 'payload')
MATCH_KEYS = {'literal': {'kind', 'bytes'}, 'regex': {'kind', 'pattern'}, 'structured': {'kind', 'layout', 'where'}}
ADDRESS_KEYS = {'address', 'length', 'lo', 'hi', 'bound'}
HEX = re.compile(r'^(?:[0-9a-f]{2})+$')
OUTSIDE = 'outside writable ranges'


class RuleError(ValueError):
    """A rule set the gate refuses; the message names the entry id."""


# ---------------------------------------------------------------------------------------------- portable regex

ESCAPABLE = '.^$*+?()[]{}|\\-/'
SIMPLE_ESCAPES = {'n': '\n', 'r': '\r', 't': '\t'}
HEX_DIGITS = '0123456789abcdefABCDEF'
MAX_COUNT = 1000


class _Regex:
    """A recursive-descent check of the portable subset. Accepted: printable ASCII literals, `.`, groups `( )` and
    `(?: )`, `|`, classes with ranges and `^` negation, the quantifiers `* + ? {n} {n,} {n,m}` (n, m <= 1000), and the
    escapes \\xHH, \\d, \\n, \\r, \\t and an escaped meta character. Everything else (anchors, lookaround,
    backreferences, flags, named groups, lazy or possessive quantifiers, \\w \\s \\b and the like) is refused, because
    Python's re and Rust's regex do not agree on it."""

    def __init__(self, pattern):
        self.p = pattern
        self.i = 0

    def peek(self):
        return self.p[self.i] if self.i < len(self.p) else ''

    def take(self):
        c = self.peek()
        self.i += 1
        return c

    def fail(self, message):
        raise ValueError('%s at offset %d' % (message, self.i))

    def parse(self):
        for ch in self.p:
            if not ' ' <= ch <= '~':
                self.fail('only printable ASCII (write other bytes as \\xHH)')
        self.alternation()
        if self.i < len(self.p):
            self.fail('unbalanced )')

    def alternation(self):
        self.sequence()
        while self.peek() == '|':
            self.take()
            self.sequence()

    def sequence(self):
        while self.peek() not in ('', '|', ')'):
            self.atom()
            self.quantifier()

    def atom(self):
        c = self.take()
        if c == '(':
            if self.peek() == '?':
                self.take()
                if self.take() != ':':
                    self.fail('only (?: groups (no lookaround, flags or named groups)')
            self.alternation()
            if self.take() != ')':
                self.fail('missing )')
        elif c == '[':
            self.char_class()
        elif c == '\\':
            self.escape()
        elif c in '^$':
            self.fail('anchors are not portable (the match is always the whole frame)')
        elif c in '*+?{':
            self.fail('a quantifier without an atom')
        elif c in ']}':
            self.fail('unescaped %s' % c)

    def escape(self):
        c = self.take()
        if c == 'x':
            h = self.p[self.i:self.i + 2]
            if len(h) != 2 or any(x not in HEX_DIGITS for x in h):
                self.fail('\\x needs two hex digits')
            self.i += 2
            return chr(int(h, 16))
        if c in SIMPLE_ESCAPES:
            return SIMPLE_ESCAPES[c]
        if c == 'd':
            return None
        if c != '' and c in ESCAPABLE:
            return c
        self.fail('the escape \\%s is not portable' % c)

    def quantifier(self):
        c = self.peek()
        if c in ('*', '+', '?'):
            self.take()
        elif c == '{':
            self.take()
            n = self.count()
            m = n
            if self.peek() == ',':
                self.take()
                m = None if self.peek() == '}' else self.count()
            if self.take() != '}':
                self.fail('a bad {n,m}')
            if m is not None and m < n:
                self.fail('{n,m} with m < n')
        else:
            return
        if self.peek() in ('*', '+', '?', '{'):
            self.fail('a repeated quantifier (lazy and possessive forms are not portable)')

    def count(self):
        start = self.i
        while self.peek() != '' and self.peek() in '0123456789':
            self.i += 1
        if self.i == start or self.i - start > 4 or int(self.p[start:self.i]) > MAX_COUNT:
            self.fail('a count of 0 to %d' % MAX_COUNT)
        return int(self.p[start:self.i])

    def char_class(self):
        if self.peek() == '^':
            self.take()
        first = True
        while self.peek() != ']' or first:
            lo = self.class_char()
            first = False
            if self.peek() == '-':
                self.take()
                hi = self.class_char()
                if lo is None or hi is None or lo > hi:
                    self.fail('a bad class range')
        self.take()

    def class_char(self):
        c = self.take()
        if c == '':
            self.fail('missing ]')
        if c == '\\':
            return self.escape()
        if c in '[]^-&~':
            self.fail('%s in a class must be escaped' % c)
        return c


def regex_problem(pattern):
    """None when `pattern` is in the portable subset, else what is wrong."""
    try:
        _Regex(pattern).parse()
    except ValueError as e:
        return str(e)
    return None


# ---------------------------------------------------------------------------------------------- layouts

def _at(v, n):
    return v + n if v < 0 else v


def parse_frame(layout, frame):
    """(fields, payload) of `frame` under `layout`, or None when the frame does not parse (fields out of the frame,
    wrong length, wrong checksum, bad text form)."""
    if layout['kind'] == 'text':
        return _parse_text(layout, frame)
    n = len(frame)
    fields = {}
    for f in layout['fields']:
        end = f['offset'] + f['width']
        if end > n:
            return None
        fields[f['name']] = int.from_bytes(frame[f['offset']:end], 'little' if f.get('byte_order') == 'le' else 'big')
    ln = layout.get('length')
    if ln and fields[ln['field']] + ln['adjust'] != n:
        return None
    ck = layout.get('checksum')
    if ck:
        s, e, a = _at(ck['start'], n), _at(ck['end'], n), _at(ck['at'], n)
        if not (0 <= s <= e <= n and 0 <= a < n) or not _checksum_ok(ck, frame, s, e, a):
            return None
    payload = None
    pl = layout.get('payload')
    if pl:
        s, e = _at(pl['start'], n), _at(pl['end'], n)
        if not 0 <= s <= e <= n:
            return None
        payload = frame[s:e]
    return fields, payload


def _checksum_ok(ck, frame, s, e, a):
    """True when the stored checksum at `a` holds for the span frame[s:e] under the layout's kind: sum8, inv_sum8_plus
    (the 8-bit sum inverted, then the constant added, modulo 256) or ones16 (16-bit words in byte_order, an odd span
    padded with one zero byte, the stored bytes inside the span counted as zero, carries folded, the sum inverted). The
    loader refuses every other kind; such a kind never holds here."""
    kind = ck['kind']
    if kind == 'sum8':
        return sum(frame[s:e]) & 0xFF == frame[a]
    if kind == 'inv_sum8_plus':
        return (255 - (sum(frame[s:e]) & 0xFF) + ck['constant']) & 0xFF == frame[a]
    if kind != 'ones16' or a + 2 > len(frame):
        return False
    order = 'little' if ck['byte_order'] == 'le' else 'big'
    data = bytearray(frame[s:e])
    for i in (a, a + 1):
        if s <= i < e:
            data[i - s] = 0
    if len(data) % 2:
        data.append(0)
    total = sum(int.from_bytes(data[i:i + 2], order) for i in range(0, len(data), 2))
    while total > 0xFFFF:
        total = (total & 0xFFFF) + (total >> 16)
    return ~total & 0xFFFF == int.from_bytes(frame[a:a + 2], order)


def _parse_text(layout, frame):
    term = bytes.fromhex(layout['terminator'])
    if not frame.endswith(term):
        return None
    body = frame[:-len(term)]
    if term in body:
        return None
    key, found, value = body.partition(bytes.fromhex(layout['separator']))
    fields = {'key': key.decode('latin-1')}
    if found:
        if layout['value_type'] == 'decimal':
            if not 0 < len(value) <= 18 or any(not 0x30 <= b <= 0x39 for b in value):
                return None
            fields['value'] = int(value)
        else:
            fields['value'] = value.decode('latin-1')
    return fields, None


def layout_fields(layout):
    if layout['kind'] == 'text':
        return {'key', 'value'}
    return {f['name'] for f in layout['fields']}


# ---------------------------------------------------------------------------------------------- the padded form

def strict_valid(framing, frame):
    """The valid bytes of `frame` under the fixed_padded `framing` when the frame has exactly its size, a length field
    that gives a valid length from the end of the field to size - 1, only the pad byte from the valid length up to the
    checksum, and the sum8 of the declared coverage (never the other one) as its last byte; else None."""
    size, o, w = framing['size'], framing['length_offset'], framing['length_width']
    if len(frame) != size:
        return None
    order = 'little' if framing['byte_order'] == 'le' else 'big'
    valid = int.from_bytes(frame[o:o + w], order) + framing['adjust']
    if not o + w <= valid <= size - 1:
        return None
    if any(b != int(framing['pad_byte'], 16) for b in frame[valid:size - 1]):
        return None
    ck = framing['checksum']
    end = size - 1 if ck['coverage'] == 'padded' else valid
    if sum(frame[ck['start']:end]) & 0xFF != frame[size - 1]:
        return None
    return frame[:valid]


# the checksum kinds that schema 1.2.0 added to a binary frame layout
NEW_KINDS = ('ones16', 'inv_sum8_plus')


def _version(proto):
    return tuple(int(x) for x in proto['schema_version'].split('.'))


def _versioned(proto):
    """True when the dictionary's schema_version admits request_framing (0.3.22 or above)."""
    return _version(proto) >= (0, 3, 22)


# ---------------------------------------------------------------------------------------------- the loader

def _pair(v):
    return (isinstance(v, list) and len(v) == 2 and all(type(x) is int for x in v) and 0 <= v[0] <= v[1])


def _scalar(v):
    return type(v) in (int, str)


class _Loader:
    def __init__(self, proto):
        self.proto = proto
        self.out = []
        self.layouts = {}

    def bad(self, who, message):
        self.out.append('%s: %s' % (who, message))

    def run(self):
        p = self.proto
        self.check_layouts(p.get('frame_layouts', []))
        opt_ins = {o['id']: o for o in p.get('opt_ins', [])}
        vendor = p.get('vendor_control', {})
        seen = set()
        allow = set()
        lists = [p.get(name, []) for name in ALLOW_LISTS + ('deny', 'opt_ins')]
        lists += [vendor.get('requests', []), vendor.get('deny', [])]
        lists += [p.get('credential_allowlist', [])]
        for n, entries in enumerate(lists):
            for e in entries:
                if e['id'] in seen:
                    self.bad(e['id'], 'the id is used twice (ids are unique across the gate lists)')
                seen.add(e['id'])
                if n < len(ALLOW_LISTS) or n == len(lists) - 1:
                    allow.add(e['id'])
        framings = {f['key']: f for f in p.get('framings', [])}
        for name in ALLOW_LISTS:
            for e in p.get(name, []):
                self.check_request_framing(e, framings)
                if 'except' in e:
                    self.bad(e['id'], 'except is only for deny entries')
                if 'opt_in' in e and e['opt_in'] not in opt_ins:
                    self.bad(e['id'], 'names the undeclared opt-in %s' % e['opt_in'])
                self.check_match(e['id'], e['match'])
        for e in p.get('deny', []):
            for k in ('refinement', 'opt_in', 'targets', 'request_framing'):
                if k in e:
                    self.bad(e['id'], 'a deny entry cannot carry %s' % k)
            for x in e.get('except', []):
                if x not in allow:
                    self.bad(e['id'], 'except names %s, which is not an allow entry' % x)
            self.check_match(e['id'], e['match'])
        for e in vendor.get('requests', []) + vendor.get('deny', []):
            self.check_vendor_entry(e, opt_ins)
        for e in p.get('credential_allowlist', []):
            self.check_match(e['id'], e['match'])
        usb = p.get('usb')
        if usb is not None and usb.get('in_header_bytes', 0) >= usb['in_buffer_size']:
            self.bad('usb', 'in_header_bytes %d must be below in_buffer_size %d'
                     % (usb['in_header_bytes'], usb['in_buffer_size']))
        self.check_policy(p.get('image_policy'), p.get('block_plan'))
        return self.out

    def check_request_framing(self, e, framings):
        if 'request_framing' not in e:
            return
        key = e['request_framing']
        if not _versioned(self.proto):
            self.bad(e['id'], 'request_framing needs a schema_version of 0.3.22 or above')
        elif key not in framings:
            self.bad(e['id'], 'request_framing names the undeclared framing %s' % key)
        elif framings[key]['kind'] != 'fixed_padded':
            self.bad(e['id'], 'request_framing names %s, which is not a fixed_padded framing' % key)

    def check_vendor_entry(self, e, opt_ins):
        who = e['id']
        for name in ('value', 'index'):
            m = e[name]
            if isinstance(m, dict) and m['lo'] > m['hi']:
                self.bad(who, 'the %s range has lo %d above hi %d' % (name, m['lo'], m['hi']))
        if e['length']['min'] > e['length']['max']:
            self.bad(who, 'the length bounds have min %d above max %d' % (e['length']['min'], e['length']['max']))
        paths = e.get('paths')
        if paths == []:
            self.bad(who, 'paths must name at least one path')
        for i, path in enumerate(paths or []):
            if path in paths[:i]:
                self.bad(who, 'paths names %s twice' % path)
        if 'opt_in' in e and e['opt_in'] not in opt_ins:
            self.bad(who, 'names the undeclared opt-in %s' % e['opt_in'])

    def check_layouts(self, layouts):
        for lay in layouts:
            if lay['key'] in self.layouts:
                self.bad(lay['key'], 'the layout is defined twice')
            self.layouts[lay['key']] = lay
        for lay in layouts:
            if lay['kind'] == 'text':
                continue
            names = [f['name'] for f in lay['fields']]
            if len(set(names)) != len(names):
                self.bad(lay['key'], 'a field name is used twice')
            ck = lay.get('checksum')
            kind = ck['kind'] if ck else 'sum8'
            if kind in NEW_KINDS and _version(self.proto) < (1, 2, 0):
                self.bad(lay['key'], 'the checksum kind %s needs a schema_version of 1.2.0 or above' % kind)
            elif kind not in NEW_KINDS + ('sum8',):
                self.bad(lay['key'], 'the checksum kind %s is not a known kind' % kind)
            ln = lay.get('length')
            if ln and ln['field'] not in names:
                self.bad(lay['key'], 'the length field %s is not a field of the layout' % ln['field'])
            inner = lay.get('payload', {}).get('layout')
            if inner is not None and inner not in self.layouts:
                self.bad(lay['key'], 'the payload names the undeclared layout %s' % inner)
        for lay in layouts:
            chain, cur = [lay['key']], lay
            while cur.get('payload', {}).get('layout') in self.layouts:
                cur = self.layouts[cur['payload']['layout']]
                if cur['key'] in chain:
                    self.bad(lay['key'], 'the payload layouts form a cycle')
                    break
                chain.append(cur['key'])

    def check_match(self, who, m):
        kind = m['kind']
        if kind not in MATCH_KEYS:
            self.bad(who, 'unknown match kind %s' % kind)
            return
        if set(m) != MATCH_KEYS[kind]:
            self.bad(who, 'a %s match has exactly the keys %s' % (kind, ', '.join(sorted(MATCH_KEYS[kind]))))
            return
        if kind == 'literal':
            if not isinstance(m['bytes'], str) or not HEX.match(m['bytes']):
                self.bad(who, 'literal bytes must be lower-case hex of at least one byte')
        elif kind == 'regex':
            problem = regex_problem(m['pattern']) if isinstance(m['pattern'], str) else 'the pattern is not a text'
            if problem:
                self.bad(who, 'the regex is outside the portable subset: %s' % problem)
        else:
            lay = self.layouts.get(m['layout'])
            if lay is None:
                self.bad(who, 'names the undeclared layout %s' % m['layout'])
                return
            self.check_where(who, lay, m['where'])

    def check_where(self, who, lay, preds):
        if not isinstance(preds, list):
            self.bad(who, 'where must be a list of predicates')
            return
        for p in preds:
            self.check_predicate(who, lay, p)

    def check_predicate(self, who, lay, p):
        if not isinstance(p, dict):
            self.bad(who, 'a predicate must be an object')
            return
        names = layout_fields(lay)
        if 'field' in p:
            kinds = [k for k in p if k != 'field']
            if len(kinds) != 1 or kinds[0] not in FIELD_PREDICATES:
                self.bad(who, 'unknown predicate %s' % ', '.join(sorted(kinds)))
                return
            if p['field'] not in names:
                self.bad(who, 'the layout %s has no field %s' % (lay['key'], p['field']))
            v = p[kinds[0]]
            ok = {'equals': lambda: _scalar(v),
                  'one_of': lambda: isinstance(v, list) and len(v) > 0 and all(_scalar(x) for x in v),
                  'range': lambda: _pair(v)}[kinds[0]]()
            if not ok:
                self.bad(who, 'a bad %s value' % kinds[0])
            return
        if len(p) != 1 or next(iter(p)) not in OTHER_PREDICATES:
            self.bad(who, 'unknown predicate %s' % ', '.join(sorted(p)))
            return
        kind, v = next(iter(p.items()))
        if kind == 'address_range':
            if not isinstance(v, dict) or not {'address', 'length', 'lo', 'hi'} <= set(v) <= ADDRESS_KEYS:
                self.bad(who, 'address_range needs address, length, lo, hi and an optional bound')
                return
            for f in (v['address'], v['length']):
                if f not in names:
                    self.bad(who, 'the layout %s has no field %s' % (lay['key'], f))
            if not _pair([v['lo'], v['hi']]) or not isinstance(v.get('bound', ''), str):
                self.bad(who, 'a bad address_range value')
        elif kind == 'frame_length':
            if not _pair(v):
                self.bad(who, 'a bad frame_length value')
        else:
            pl = lay.get('payload')
            if pl is None:
                self.bad(who, '%s on the layout %s, which has no payload' % (kind, lay['key']))
            elif kind == 'payload_length':
                if not _pair(v):
                    self.bad(who, 'a bad payload_length value')
            elif pl.get('layout') not in self.layouts:
                self.bad(who, 'payload on the layout %s, whose payload has no layout' % lay['key'])
            else:
                self.check_where(who, self.layouts[pl['layout']], v)

    def check_policy(self, policy, plan):
        if policy is None:
            return
        if plan is None:
            self.bad('image_policy', 'needs a block_plan (the image size)')
            return
        size = plan['image_size']
        ids = set()
        spans = []
        for kind in ('writable', 'preserved'):
            for part in policy.get(kind, []):
                if part['id'] in ids:
                    self.bad(part['id'], 'the policy part id is used twice')
                ids.add(part['id'])
                if 'start' in part:
                    end = part['start'] + part['length']
                    if end > size:
                        self.bad(part['id'], 'the range %d..%d leaves the %d-byte image' % (part['start'], end, size))
                    spans.append((part['start'], end, kind, part['id']))
        spans.sort()
        for i, (s1, e1, k1, id1) in enumerate(spans):
            for s2, e2, k2, id2 in spans[i + 1:]:
                if s2 < e1 and 'writable' in (k1, k2):
                    self.bad(id2, 'the %s range overlaps the %s range %s' % (k2, k1, id1))


def _split(reference):
    """The field name of a field reference `name` or `layout.name`."""
    return reference.rsplit('.', 1)[-1]


def _names_field(v, reference):
    """Whether a `where` value holds a predicate on the field `reference` at any depth (a `field` member, or an
    address range that names it as its address or length)."""
    name = _split(reference)
    hit = lambda f: isinstance(f, str) and (f == reference or _split(f) == name)
    if isinstance(v, dict):
        a = v.get('address_range')
        return (hit(v.get('field'))
                or (isinstance(a, dict) and (hit(a.get('address')) or hit(a.get('length'))))
                or any(_names_field(x, reference) for x in v.values()))
    if isinstance(v, list):
        return any(_names_field(x, reference) for x in v)
    return False


def _credential_problem(proto):
    """The first problem of the credential rules (schema 0.3.33), as the Rust unlock loader finds it: the section's
    schema version, an ordinary rule on an unlock or re-lock layout, then the checks of each credential entry. None
    when there is none."""
    creds = proto.get('credential_allowlist', [])
    if creds and _version(proto) < (0, 3, 33):
        return 'credential_allowlist: the section credential_allowlist needs a schema_version of 0.3.33 or above'
    items = proto.get('unlock', [])
    for section in ALLOW_LISTS:
        for r in proto.get(section, []):
            layout = r['match'].get('layout')
            if layout is None:
                continue
            hit = [e for e in items if layout in (e['unlock']['layout'], e.get('relock', {}).get('layout'))]
            if hit:
                return ('%s: the entry in %s matches the layout %s, which the unlock entry "%s" uses for a credential '
                        'frame: no ordinary rule may admit it' % (r['id'], section, layout, hit[0]['key']))
    used = {r['id'] for s in ALLOW_LISTS + ('deny',) for r in proto.get(s, [])}
    vendor = proto.get('vendor_control', {})
    used |= {r['id'] for s in ('requests', 'deny') for r in vendor.get(s, [])}
    slots = {o['key']: o for o in proto.get('operator_values', [])}
    for d in creds:
        who = d['id']
        if who in used:
            return '%s: the id is already used in a gate section' % who
        used.add(who)
        entry = next((e for e in items if e['key'] == d['unlock']), None)
        if entry is None:
            return '%s: "%s" is not a declared unlock entry' % (who, d['unlock'])
        if d['frame'] not in ('unlock', 'relock'):
            return '%s: the frame "%s" is not unlock or relock' % (who, d['frame'])
        step = entry['unlock'] if d['frame'] == 'unlock' else entry.get('relock')
        if step is None:
            return '%s: the unlock entry "%s" declares no re-lock' % (who, entry['key'])
        m = d['match']
        if m.get('kind') != 'structured':
            return '%s: a credential entry needs a structured match of the layout of its frame' % who
        layout = m.get('layout') or ''
        if layout != step['layout']:
            return ('%s: the match layout "%s" is not the %s layout "%s" of the unlock entry "%s"'
                    % (who, layout, d['frame'], step['layout'], entry['key']))
        field = slots.get(entry['secret'], {}).get('field', '')
        if _names_field(m.get('where'), field):
            return '%s: a where predicate names the secret field "%s"' % (who, field)
    return None


def unlock_paths(proto):
    """The paths of each declared unlock entry, by key."""
    return {e['key']: list(e['paths']) for e in proto.get('unlock', [])}


def problems(proto):
    """Every problem of the gate rules and the image policy of a protocol dictionary (already schema-valid). A problem
    of the credential rules comes first: the Rust loader refuses it before it checks anything else."""
    first = _credential_problem(proto)
    return ([first] if first else []) + _Loader(proto).run()


def load(proto):
    """The rules of `proto`; raises RuleError naming the entry id of the first problem."""
    found = problems(proto)
    if found:
        raise RuleError(found[0])
    return proto


# ---------------------------------------------------------------------------------------------- the gate

def vendor_matches(e, direction, request, value, index, length):
    """Every field of the request is inside the vendor entry `e`."""
    def within(m, v):
        return m['lo'] <= v <= m['hi'] if isinstance(m, dict) else m == v
    return (e['direction'] == direction and e['request'] == request and within(e['value'], value)
            and within(e['index'], index) and e['length']['min'] <= length <= e['length']['max'])


class Gate:
    """The gate of one path. `opt_ins`, `target` and `bounds` only narrow it. With `marked` (the per-run secret marker,
    which carries no secret) the credential entries of the path's unlock entries decide as well."""

    def __init__(self, proto, path, opt_ins=(), target=None, bounds=None, marked=False):
        load(proto)
        if path not in PATHS:
            raise RuleError('gate: unknown path %s' % path)
        declared = {o['id']: o['paths'] for o in proto.get('opt_ins', [])}
        for o in opt_ins:
            if o not in declared:
                raise RuleError('%s: enabling an undeclared opt-in' % o)
        self.path = path
        self.layouts = {lay['key']: lay for lay in proto.get('frame_layouts', [])}
        self.open = {o for o in opt_ins if path in declared[o]}
        self.target = target
        self.bounds = dict(bounds or {})
        lists = ('write_set', 'read_allowlist') if path == 'write' else ('read_allowlist',)
        self.entries = [e for name in lists for e in proto.get(name, [])]
        self.deny = proto.get('deny', [])
        self.framings = {f['key']: f for f in proto.get('framings', [])}
        named = [e['request_framing'] for name in ALLOW_LISTS for e in proto.get(name, []) if 'request_framing' in e]
        self.padded = [self.framings[k] for k in dict.fromkeys(named)]
        vendor = proto.get('vendor_control', {})
        self.vendor = [e for e in vendor.get('requests', []) if path in e['paths']]
        self.vendor_deny = vendor.get('deny', [])
        paths = unlock_paths(proto)
        self.credentials = [e for e in proto.get('credential_allowlist', [])
                            if marked and path in paths[e['unlock']]]

    def verdict(self, m, frame):
        """False (no match), True (match) or the name of the session bound that fails."""
        if m['kind'] == 'literal':
            return frame == bytes.fromhex(m['bytes'])
        if m['kind'] == 'regex':
            return re.fullmatch(m['pattern'], frame.decode('latin-1'), re.DOTALL | re.ASCII) is not None
        return self.where(self.layouts[m['layout']], m['where'], frame)

    def where(self, layout, preds, frame):
        parsed = parse_frame(layout, frame)
        if parsed is None:
            return False
        fields, payload = parsed
        bound = True
        for p in preds:
            r = self.predicate(layout, p, fields, payload, len(frame))
            if r is False:
                return False
            if bound is True:
                bound = r
        return bound

    def predicate(self, layout, p, fields, payload, n):
        if 'field' in p:
            v = fields.get(p['field'])
            if 'equals' in p:
                return v is not None and type(v) is type(p['equals']) and v == p['equals']
            if 'one_of' in p:
                return any(v is not None and type(v) is type(x) and v == x for x in p['one_of'])
            return type(v) is int and p['range'][0] <= v <= p['range'][1]
        if 'address_range' in p:
            a = p['address_range']
            start, length = fields.get(a['address']), fields.get(a['length'])
            if type(start) is not int or type(length) is not int:
                return False
            if not (start >= a['lo'] and start + length <= a['hi']):
                return False
            if 'bound' in a:
                cap = self.bounds.get(a['bound'])
                if cap is None or start + length > cap:
                    return a['bound']
            return True
        if 'frame_length' in p:
            return p['frame_length'][0] <= n <= p['frame_length'][1]
        if 'payload_length' in p:
            return p['payload_length'][0] <= len(payload) <= p['payload_length'][1]
        return self.where(self.layouts[layout['payload']['layout']], p['payload'], payload)

    def check(self, frame):
        """The decision for `frame`: {'decision': 'admit', 'entry', 'path', 'refinement'} or {'decision': 'refuse',
        'refusal': denied | not_admitted | opt_in_disabled | bound_exceeded, ...}."""
        admitters = []
        soft = None
        for e in self.entries:
            if self.target is not None and 'targets' in e and self.target not in e['targets']:
                continue
            subject = frame
            if 'request_framing' in e:
                subject = strict_valid(self.framings[e['request_framing']], frame)
                if subject is None:
                    continue
            v = self.verdict(e['match'], subject)
            if v is False:
                continue
            if 'opt_in' in e and e['opt_in'] not in self.open:
                soft = soft or {'refusal': 'opt_in_disabled', 'entry': e['id'], 'opt_in': e['opt_in']}
            elif v is not True:
                soft = soft or {'refusal': 'bound_exceeded', 'entry': e['id'], 'bound': v}
            else:
                admitters.append(e)
        admitters += [e for e in self.credentials if self.verdict(e['match'], frame) is True]
        ids = [e['id'] for e in admitters]
        subjects = [frame] + [v for v in (strict_valid(f, frame) for f in self.padded) if v is not None]
        for d in self.deny:
            matched = any(self.verdict(d['match'], s) is not False for s in subjects)
            if matched and not (ids and set(ids) <= set(d.get('except', []))):
                return dict(decision='refuse', refusal='denied', deny=d['id'])
        if admitters:
            return dict(decision='admit', entry=ids[0], path=self.path, refinement='refinement' in admitters[0])
        return dict(decision='refuse', **(soft or {'refusal': 'not_admitted', 'path': self.path}))

    def check_vendor(self, direction, request, value, index, length):
        """The decision for a vendor control request (`length`: the OUT data length or the IN wLength), in the form of
        `check` without the refinement flag. Deny wins always; a request entry admits on exactly its own paths."""
        args = (direction, request, value, index, length)
        for d in self.vendor_deny:
            if vendor_matches(d, *args):
                return dict(decision='refuse', refusal='denied', deny=d['id'])
        soft = None
        for e in self.vendor:
            if not vendor_matches(e, *args):
                continue
            if 'opt_in' not in e or e['opt_in'] in self.open:
                return dict(decision='admit', entry=e['id'], path=self.path)
            soft = soft or {'refusal': 'opt_in_disabled', 'entry': e['id'], 'opt_in': e['opt_in']}
        return dict(decision='refuse', **(soft or {'refusal': 'not_admitted', 'path': self.path}))


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('protocol')
    ap.add_argument('--path', choices=PATHS, required=True)
    ap.add_argument('--opt-in', action='append', default=[])
    ap.add_argument('--target')
    ap.add_argument('--bound', action='append', default=[], help='NAME=N')
    ap.add_argument('--secret-marker', action='store_true', help='the per-run secret marker (no secret)')
    ap.add_argument('frames', nargs='*', help='frames in hex')
    args = ap.parse_args(argv)
    proto = json.loads(pathlib.Path(args.protocol).read_text(encoding='utf-8'))
    bounds = {k: int(v) for k, v in (b.split('=', 1) for b in args.bound)}
    try:
        gate = Gate(proto, args.path, args.opt_in, args.target, bounds, args.secret_marker)
    except RuleError as e:
        print('error: %s' % e, file=sys.stderr)
        return 1
    for f in args.frames:
        print(json.dumps(gate.check(bytes.fromhex(f)), sort_keys=True))
    return 0


if __name__ == '__main__':
    sys.exit(main())
