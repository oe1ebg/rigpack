#!/usr/bin/env python3
"""The conformance fixtures of the second synthetic pack, toypacket (SPEC R11): `conformance/toypacket/`.

Called by tools/make_fixtures.py (`build_fixtures()` returns {path relative to conformance/: bytes}). Everything is
made up: the radio TP-1, its tables, names and codes. The bytes and the expected documents are built from the facts
below, in Python, and NOT by calling the Rust code, so the pack and this generator check each other. The output is
deterministic.

The facts (the same as packs/toypacket/spec/, written down a second time on purpose):

    image: header (32)  directory (8 per entry)  tables, one after the other in the order of the directory
      header:    0 magic TPKT, 4 model code, 8 firmware (8, space padded), 16 u16le entry count, 18 u32le total size,
                 22 reserved (10, zero)
      entry:     0 table id (1 channels, 2 zones, 3 settings), 1 flags, 2 u16le offset, 4 u16le record size,
                 6 u16le record count
      channel:   spec size 16: 0 u32le freq_khz, 4 UTF-16LE name (8 bytes, zero padded), 12 mode (0 FM 1 NFM 2 AM,
                 7 has no name), 13 power (0 to 3), 14 u16le dwell (x10 ms, at most 5000 ms, a multiple of 20 ms)
      zone:      spec size 20: 0 UTF-16LE name (16 bytes, space padded), 16 members, 17 first channel, 18 bit 0
                 locked, 19 depth (0 to 8)
      settings:  size 12: 0 BCD pin (secret), 2 volume (0 to 15), 3 language (0 en 1 de 2 fr), 4 UTF-16LE label
                 (8 bytes, space padded)
      The size of a record in a file may differ from the spec's. A field that does not lie completely inside the
      size is not decoded; the bytes of it that exist, and the bytes behind the spec's record, stay in unknown_hex.
    container (.tpc): header (16): TPKC, u16le version, u32le body length, u32le image length, u16le sum of the body plus a
      constant suffix of 3 bytes that is not stored (declared in the pack's fields dictionary);
      body: the image compressed (control byte c: below 0x80 = c+1 literal bytes follow; 0x80 to 0xFE = c-0x80+3
      copies of the next byte; the canonical encoding is greedy with repeats of 3 to 129 bytes and literals of at most
      128), then XORed with the repeating key 5a c3 17 9e 2d.
    sealed image (.tps): header (8): TPKS, u16be unit, u8 mode, u8 wrapping sum of the first 7 header bytes (declared in
      the pack's fields dictionary: sum8, a fixed range of 7 bytes, stored outside the range); then the image verbatim.

The radio side (conformance/toypacket/proto/ and gate/), the facts of the made-up packet protocol, written down a
second time (the pack has them in spec/protocol.json and packs/toypacket/src/proto.rs):

    packet:    A5 len(2 be) payload chk; len = payload length; chk = sum of all bytes before it, modulo 256
    request:   cmd(2 be) selector(7A) mode address(2 be) length(2 be) data
               read entry: cmd selector mode table(1) entry(2 be);  announce: cmd selector mode transfer(4) image(4)
    commands:  5001 enter (mode 50 programming, 4D maintenance), 5002 leave (mode 00; EE unsafe), 5003 ident,
               5101 read block, 5102 read entry, 5201 announce, 5202 write block, 5301 clock (opt-in tp_clock)
    answer:    (cmd|8000)(2) selector status(00 good, 15 refused) body
               ident body: class(01 normal, 7E maintenance) model(4) firmware(8)
               read body: address(2) length(2) data;  entry body: table entry(2) size(1) data;  write body: address
               length
    write:     enter, ident, backup read, announce (stream length, image length), the compressed stream in blocks of 64
               (address and length address the stream), leave (the radio installs the image)
"""
import hashlib
import json
import pathlib
import struct
import sys

RADIO = 'TP-1'
PACK = 'toypacket'
ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import protocol_gate  # noqa: E402  (the reference twin decides the gate corpus)
SCHEMA_VERSION = '1.0.0'
KEY = bytes.fromhex('5ac3179e2d')
HEAD = 32
ENTRY = 8
TABLE_IDS = {'channels': 1, 'zones': 2, 'settings': 3, 'lists': 4, 'index': 5, 'marks': 6, 'spots': 7,
             'crews': 8, 'teams': 9}
SPEC_SIZE = {'channels': 16, 'zones': 20, 'settings': 12, 'lists': 21, 'index': 27}
SINGLE = ('settings', 'index')   # tables of exactly one record: the document holds the record, not a list
MODES = ['FM', 'NFM', 'AM']
LANGS = ['en', 'de', 'fr']
MODELS = {'TP1A': 'verified', 'TP1B': 'verified', 'TP1C': 'unverified'}
SEVERITY = {
    'structure': 'error', 'unknown-bytes': 'error', 'value': 'error', 'unknown-version': 'error',
    'unverified-model': 'warning', 'unknown-model': 'warning', 'tp-directory': 'error', 'tp-checksum': 'error',
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


# ---------------------------------------------------------------------------------------------- compression

def compress(data):
    """The canonical stream: a run of 3 to 129 equal bytes is a repeat, the rest is literal (at most 128 per token)."""
    out, lit, i = bytearray(), bytearray(), 0

    def flush():
        if lit:
            out.append(len(lit) - 1)
            out.extend(lit)
            lit.clear()

    while i < len(data):
        run = 1
        while i + run < len(data) and data[i + run] == data[i] and run < 129:
            run += 1
        if run >= 3:
            flush()
            out.extend([0x80 + run - 3, data[i]])
            i += run
        else:
            lit.append(data[i])
            i += 1
            if len(lit) == 128:
                flush()
    flush()
    return bytes(out)


def decompress(stream):
    out, i = bytearray(), 0
    while i < len(stream):
        c = stream[i]
        if c < 0x80:
            out.extend(stream[i + 1:i + 2 + c])
            i += 2 + c
        else:
            assert c != 0xFF
            out.extend(bytes([stream[i + 1]]) * (c - 0x80 + 3))
            i += 2
    return bytes(out)


def literal_only(data):
    """A valid stream that is not canonical (no repeat token), for an image that has runs."""
    out = bytearray()
    for i in range(0, len(data), 128):
        chunk = data[i:i + 128]
        out.append(len(chunk) - 1)
        out.extend(chunk)
    return bytes(out)


def xor(data):
    return bytes(b ^ KEY[i % len(KEY)] for i, b in enumerate(data))


def sealed_bytes(image, unit, mode, delta=0):
    """A sealed file: the header with the u8 sum of its first 7 bytes (`delta` spoils it), then the image."""
    head = b'TPKS' + struct.pack('>HB', unit, mode)
    return head + bytes([(sum(head) + delta) & 0xFF]) + image


def container_suffix():
    """The constant bytes the container sum adds after the body: read from the pack's fields dictionary, where the
    format declares them (`checksums`, `suffix_hex`); the file does not store them."""
    fields = json.loads((ROOT / 'packs' / PACK / 'spec' / 'fields.json').read_text(encoding='utf-8'))
    fmt = next(f for f in fields['formats'] if f['key'] == 'tp_container')
    return bytes.fromhex(fmt['checksums'][0]['suffix_hex'])


def container_bytes(image, version, stream=None, checksum_delta=0):
    stream = compress(image) if stream is None else stream
    body = xor(stream)
    total = sum(body) + sum(container_suffix()) + checksum_delta
    head = b'TPKC' + struct.pack('<HIIH', version, len(body), len(image), total & 0xFFFF)
    return head + body


# ---------------------------------------------------------------------------------------------- the image

def utf16(text, size, pad):
    raw = text.encode('utf-16-le')
    assert len(raw) <= size
    return raw + pad * ((size - len(raw)) // 2)


def chan(freq=0, name='', mode=0, power=0, dwell=0, tail=b''):
    return {'freq': freq, 'name': name, 'mode': mode, 'power': power, 'dwell': dwell, 'tail': tail}


def zone(name='', members=0, first=0, locked=False, depth=0, tail=b''):
    return {'name': name, 'members': members, 'first': first, 'locked': locked, 'depth': depth, 'tail': tail}


def bitmap4(positions):
    b = bytearray(4)
    for n in positions:
        b[n // 8] |= 1 << (n % 8)
    return bytes(b)


def new_record_bytes(table, item):
    """The bytes of a record of the two tables of the edit cases (fixed size, no tail)."""
    if table == 'lists':
        members = bytes(item['members']).ljust(6, b'\0')
        flags = int(item['prio_first']) | (int(item['in_use']) << 1)
        return (bytes([item['id']]) + utf16(item['name'], 8, b'\x20\x00') + bytes([len(item['members'])]) + members
                + bytes([item['priority'], item['size'], item['size_copy'], item['first'], flags]))
    return (bytes(item['slots']) + bytes([item['home'], item['home_list']]) + bitmap4(item['low']) + bitmap4(item['mid'])
            + bitmap4(item['high']) + bitmap4(item['any']) + bytes([item['total']]))


def tagged_record_bytes(table, item):
    if table == 'crews':
        return bytes([len(item['crew'])]) + b''.join(bytes(m) for m in item['crew']).ljust(12, b'\0')
    if table == 'teams':
        bits = sum(1 << m for m in item['members'])
        return item['name'].ljust(4).encode('ascii') + bytes([bits, item['lead']])
    return item['name'].ljust(4).encode('ascii')


def record_bytes(table, item, size):
    if table in ('marks', 'spots', 'crews', 'teams'):
        return tagged_record_bytes(table, item)
    """The bytes of one record of `size` bytes: the fields that fit, then the kept tail."""
    if table in ('lists', 'index'):
        assert size == SPEC_SIZE[table]
        return new_record_bytes(table, item)
    if table == 'channels':
        base = struct.pack('<I', item['freq']) + utf16(item['name'], 8, b'\0\0') + bytes([item['mode'], item['power']])
        full = base + struct.pack('<H', item['dwell'])
        fits = 16
    elif table == 'zones':
        full = utf16(item['name'], 16, b'\x20\x00') + bytes([item['members'], item['first'], int(item['locked']),
                                                             item['depth']])
        fits = 20
    else:
        full = (bytes.fromhex('%04d' % item['pin']) + bytes([item['volume'], item['lang']])
                + utf16(item['label'], 8, b'\x20\x00'))
        fits = 12
    full = bytearray(full)
    assert len(full) == SPEC_SIZE[table]
    # the decoded field that is cut: the first field that does not fit keeps only what exists, as the tail
    cut = {'channels': 14, 'zones': 19, 'settings': 12}[table]
    if size >= fits:
        return bytes(full) + item.get('tail', b'').ljust(size - fits, b'\0')[:size - fits]
    rec = bytearray(full[:size])
    if size > cut:
        rec[cut:size] = item.get('tail', b'')[:size - cut].ljust(size - cut, b'\0')
    return bytes(rec)


def image_bytes(im):
    tables = im['tables']
    dir_end = HEAD + ENTRY * len(tables)
    body, entries, offset = bytearray(), bytearray(), dir_end
    for name, size, items in tables:
        entries += bytes([TABLE_IDS[name], 0]) + struct.pack('<HHH', offset, size, len(items))
        for item in items:
            body += record_bytes(name, item, size)
        offset += size * len(items)
    head = (b'TPKT' + im['model'].encode('ascii') + im['firmware'].encode('ascii').ljust(8, b' ')
            + struct.pack('<HI', len(tables), offset) + im.get('resid', bytes(10)))
    assert len(head) == HEAD
    return bytes(head + entries + body)


def doc_item(table, i, item, size):
    if table == 'crews':
        return {'index': i, 'crew': [{'kind': k, 'target': t} for k, t in item['crew']]}
    if table == 'teams':
        return {'index': i, 'name': item['name'], 'members': list(item['members']), 'lead': item['lead']}
    if table in ('marks', 'spots'):
        return {'index': i, 'name': item['name']}
    if table == 'lists':
        return {'index': i, 'id': item['id'], 'name': item['name'], 'members': list(item['members']),
                'priority': item['priority'], 'size': item['size'], 'size_copy': item['size_copy'],
                'first_member': item['first'], 'priority_is_first': item['prio_first'], 'in_use': item['in_use']}
    if table == 'index':
        return {'slots': list(item['slots']), 'home': item['home'], 'home_list': item['home_list'],
                'band_low': list(item['low']), 'band_mid': list(item['mid']), 'band_high': list(item['high']),
                'band_any': list(item['any']), 'channel_total': item['total']}
    if table == 'channels':
        d = {'index': i, 'freq_khz': item['freq'], 'name': item['name'],
             'mode': MODES[item['mode']] if item['mode'] < len(MODES) else item['mode'], 'power': item['power']}
        if size >= 16:
            d['dwell_ms'] = item['dwell'] * 10
    elif table == 'zones':
        d = {'index': i, 'name': item['name'], 'members': item['members'], 'first_channel': item['first'],
             'locked': item['locked']}
        if size >= 20:
            d['depth'] = item['depth']
    else:
        d = {'pin': {'redacted': True}, 'volume': item['volume'], 'language': LANGS[item['lang']], 'label': item['label']}
    return d


def residual(table, item, size):
    """unknown_hex of a record: the bytes that no decoded field covers (the cut field's bytes, the extra bytes)."""
    if table in ('lists', 'index', 'marks', 'spots', 'crews', 'teams'):
        return None
    fits = SPEC_SIZE[table]
    cut = {'channels': 14, 'zones': 19, 'settings': 12}[table]
    tail = item.get('tail', b'')
    res = bytearray(size)
    if size > fits:
        res[fits:] = tail[:size - fits].ljust(size - fits, b'\0')
    elif size > cut:
        res[cut:] = tail[:size - cut].ljust(size - cut, b'\0')
    return bytes(res).hex() if any(res) else None


def image_doc(im, data, fmt, container=None, stream_hex=None):
    """(plain document, lossless document, secrets) of an image carried by the file `data`."""
    doc = {'radio': RADIO, 'pack': PACK, 'layout': 'main',
           'source': {'format': fmt, 'file': {'size': len(data), 'sha256': sha(data)}}}
    if container:
        doc['container'] = container
    doc['header'] = {'magic': 'TPKT', 'model_code': im['model'], 'firmware': im['firmware']}
    doc['directory'] = [{'table': name, 'flags': 0, 'record_size': size} for name, size, _ in im['tables']]
    extras = {}
    resid = im.get('resid', bytes(10))
    if any(resid):
        extras['header.unknown_hex'] = (bytes(22) + resid).hex()
    secrets = {}
    for name, size, items in im['tables']:
        docs = [doc_item(name, i, it, size) for i, it in enumerate(items)]
        for i, it in enumerate(items):
            r = residual(name, it, size)
            if r:
                extras[('%s.%d.unknown_hex' % (name, i)) if name not in SINGLE else name + '.unknown_hex'] = r
        if name in SINGLE:
            doc[name] = docs[0]
            if name == 'settings':
                secrets['settings.pin'] = items[0]['pin']
        else:
            doc[name] = docs
    plain = json.loads(json.dumps(doc))
    lossless = json.loads(json.dumps(doc))
    if stream_hex:
        extras['container.stream_hex'] = stream_hex
    for path, value in extras.items():
        node = lossless
        parts = path.split('.')
        for p in parts[:-1]:
            node = node[int(p)] if isinstance(node, list) else node[p]
        node[parts[-1]] = value
    return plain, lossless, {'radio': RADIO, 'source': doc['source'], 'secrets': secrets}


NAMED_GROUPS = 4
NAMED_MEMBERS = 5
NAMED_NONE = 255   # the member's group value that means "no group"
NAMED_FIXTURES = {   # name -> (model, pin, group names, members as (name, group position))
    'named_a': ('TP1A', 2468, ['Alpha', 'Bravo', 'Chuck', 'Delta'],
                [('Anna', 0), ('Bert', 2), ('Cora', NAMED_NONE), ('Dirk', 1), ('Emil', 3)]),
    'named_dup': ('TP1B', 1357, ['Mike', 'Mike', 'Oscar', 'Papa'],
                  [('Fritz', 0), ('Gerda', 1), ('Hans', 2), ('Inge', NAMED_NONE), ('Jan', 1)]),
}


def text6(text):
    """A 6-byte ASCII name padded with spaces."""
    b = text.encode('ascii')
    assert len(b) <= 6
    return b + b' ' * (6 - len(b))


def named_bytes(model, pin, groups, members):
    """A named file (.tpn): TPNM, the model code, a 4-digit BCD pin, four groups (a name each), five members (a name and
    a group position)."""
    assert len(groups) == NAMED_GROUPS and len(members) == NAMED_MEMBERS
    out = b'TPNM' + model.encode('ascii') + bytes.fromhex('%04d' % pin) + b''.join(text6(g) for g in groups)
    return out + b''.join(text6(n) + bytes([g]) for n, g in members)


def named_docs(data, model, pin, groups, members):
    """(plain, lossless, secrets) of a named file: each member's group is {index, name}; the name is null for no group."""
    doc = {'radio': RADIO, 'pack': PACK, 'layout': 'main',
           'source': {'format': 'tp_named', 'file': {'size': len(data), 'sha256': sha(data)}},
           'header': {'magic': 'TPNM', 'model': model, 'pin': {'redacted': True}},
           'groups': [{'index': i, 'name': g} for i, g in enumerate(groups)],
           'members': [{'index': i, 'name': n,
                        'group': {'index': g, 'name': groups[g] if g != NAMED_NONE else None}}
                       for i, (n, g) in enumerate(members)]}
    return doc, json.loads(json.dumps(doc)), {'radio': RADIO, 'source': doc['source'], 'secrets': {'header.pin': pin}}


MASKED_FIXTURES = {   # name -> (model, callsign, callsign seed, passcode, passcode seed, gain); every seed is fixed
    'masked_a': ('TP1A', 'OE1ABC', bytes([0x01, 0x02, 0x03, 0x04]), 'sesame', bytes([0xA5, 0xC3]), 7),
    'masked_b': ('TP1B', 'DL9XYZ', bytes([0xDE, 0xAD, 0xBE, 0xEF]), 'x1y2z3', bytes([0x7E, 0x01]), 0),
}


def mask_repeat(seed, data):
    """xor_repeat: key[i] = seed[i mod width]; masking twice gives the input back."""
    return bytes(b ^ seed[i % len(seed)] for i, b in enumerate(data))


def mask_lcg32(seed, data):
    """xor_lcg32: the state is the 4 seed bytes (little-endian); before each byte state = state * 1664525 + 1013904223
    (mod 2^32), key = state >> 24."""
    assert len(seed) == 4
    state = int.from_bytes(seed, 'little')
    out = bytearray()
    for b in data:
        state = (state * 1664525 + 1013904223) & 0xFFFFFFFF
        out.append(b ^ (state >> 24))
    return bytes(out)


def text8(text):
    """An 8-byte ASCII text padded with spaces."""
    b = text.encode('ascii')
    assert len(b) <= 8
    return b + b' ' * (8 - len(b))


def masked_bytes(model, callsign, cseed, passcode, pseed, gain):
    """A masked file (.tpk): TPMK, the model code, then the settings: the callsign (8, masked with xor_lcg32 by the next
    4 bytes), its seed, the passcode (6, masked with xor_repeat by the next 2 bytes), its seed, the gain (0 to 9)."""
    assert len(passcode) == 6 and len(cseed) == 4 and len(pseed) == 2 and 0 <= gain <= 9
    return (b'TPMK' + model.encode('ascii') + mask_lcg32(cseed, text8(callsign)) + cseed
            + mask_repeat(pseed, passcode.encode('ascii')) + pseed + bytes([gain]))


def masked_docs(data, model, callsign, cseed, passcode, pseed, gain):
    """(plain, lossless, secrets) of a masked file: the plain document leaves the seeds out, the lossless one keeps them
    as hex; the secrets document holds the unmasked passcode."""
    doc = {'radio': RADIO, 'pack': PACK, 'layout': 'main',
           'source': {'format': 'tp_masked', 'file': {'size': len(data), 'sha256': sha(data)}},
           'header': {'magic': 'TPMK', 'model': model},
           'settings': {'callsign': callsign, 'passcode': {'redacted': True}, 'gain': gain}}
    lossless = json.loads(json.dumps(doc))
    lossless['settings']['callsign_seed'] = cseed.hex()
    lossless['settings']['passcode_seed'] = pseed.hex()
    return doc, lossless, {'radio': RADIO, 'source': doc['source'], 'secrets': {'settings.passcode': passcode}}


# The tagged images (ADR 0046 D4): tables of marks and spots and one crew of member records (kind, target).
# Kind 0 names a mark, kind 1 a spot, any other kind names no table.
TAGGED_FIXTURES = {   # name -> (mark names, spot names, crew as (kind, target))
    'image_d_tagged': (['Ma0', 'Ma1', 'Ma2'], ['Sp0', 'Sp1', 'Sp2'], [(0, 0), (1, 0), (0, 1), (1, 1), (9, 1)]),
    'image_d_tagged_one': (['Ma0', 'Ma1'], ['Sp0', 'Sp1'], [(1, 1)]),
}


def tagged_image(marks, spots, crew):
    return {'model': 'TP1A', 'firmware': '1.01',
            'tables': [('marks', 4, [{'name': n} for n in marks]), ('spots', 4, [{'name': n} for n in spots]),
                       ('crews', 13, [{'crew': crew}]),
                       ('settings', 12, [{'pin': 1357, 'volume': 6, 'lang': 0, 'label': 'Edit'}])]}


def py_tagged_event(state, kind, ev):
    '''An add, delete or move in the table of `kind` (0 marks, 1 spots), applied to a tagged state.'''
    marks, spots, crew = [list(x) for x in state]
    table = (marks, spots)[kind]
    op, at = ev[0], ev[1]
    if op == 'add':
        table.insert(at, ev[2])
    elif op == 'delete':
        del table[at]
    else:
        table.insert(ev[2], table.pop(at))
    out = []
    for k, t in crew:
        if k == kind:
            if op == 'add':
                t += t >= at
            elif op == 'delete':
                if t == at:
                    continue
                t -= t > at
            elif t == at:
                t = ev[2]
            elif at < t <= ev[2]:
                t -= 1
            elif ev[2] <= t < at:
                t += 1
        out.append((k, t))
    # the fallback member: mark 0
    return marks, spots, out or [(0, 0)]


def tagged_edit_cases():
    out = {}

    def case(name, text, covers, base, kind, ev):
        result = py_tagged_event(TAGGED_FIXTURES[base], kind, ev)
        table = ('tp.marks', 'tp.spots')[kind]
        if ev[0] == 'add':
            edit = {'op': 'add', 'table': table, 'at': ev[1], 'entry': {'name': ev[2]}}
        elif ev[0] == 'delete':
            edit = {'op': 'delete', 'table': table, 'index': ev[1]}
        else:
            edit = {'op': 'move', 'table': table, 'from': ev[1], 'to': ev[2]}
        out['toypacket/edits/%s.tpimg' % name] = image_bytes(tagged_image(*result))
        d = {'name': name, 'description': text, 'base': 'files/%s.tpimg' % base, 'edits': [edit], 'covers': covers,
             'schema_version': SCHEMA_VERSION, 'outcome': {'kind': 'bytes', 'file': '%s.tpimg' % name}}
        out['toypacket/edits/%s.json' % name] = (json.dumps(d, indent=1, sort_keys=True) + '\n').encode('utf-8')

    case('tag_mark_add', 'A mark added at the front renumbers only the members of kind 0.',
         ['add', 'position', 'tag'], 'image_d_tagged', 0, ('add', 0, 'New'))
    case('tag_mark_delete', 'Deleting mark 1 drops the member record of kind 0 that names it.',
         ['delete', 'position', 'drop', 'tag'], 'image_d_tagged', 0, ('delete', 1))
    case('tag_mark_move', 'Mark 0 moves to the end: only the members of kind 0 follow.',
         ['move', 'position', 'tag'], 'image_d_tagged', 0, ('move', 0, 2))
    case('tag_spot_add', 'A spot added at position 1 renumbers only the members of kind 1.',
         ['add', 'position', 'tag'], 'image_d_tagged', 1, ('add', 1, 'New'))
    case('tag_spot_delete', 'Deleting spot 0 drops the member record of kind 1 that names it.',
         ['delete', 'position', 'drop', 'tag'], 'image_d_tagged', 1, ('delete', 0))
    case('tag_spot_move', 'Spot 2 moves to the front: only the members of kind 1 follow.',
         ['move', 'position', 'tag'], 'image_d_tagged', 1, ('move', 2, 0))
    case('tag_fallback', 'The only member is dropped: the crew gets the fallback member with its tag.',
         ['delete', 'drop', 'fallback-member', 'tag'], 'image_d_tagged_one', 1, ('delete', 1))
    return out


def tagged_api_cases():
    out = {}
    marks, spots, crew = TAGGED_FIXTURES['image_d_tagged']

    def case(name, text, covers, value, outcome):
        d = {'name': name, 'description': text, 'base': 'files/image_d_tagged.tpimg',
             'call': {'fn': 'channels_set', 'list': 'tp.crews', 'slot': 0,
                      'values': {'crew': [{'kind': k, 'target': t} for k, t in value]}},
             'covers': covers, 'schema_version': SCHEMA_VERSION, 'outcome': outcome}
        out['toypacket/api_edits/%s.json' % name] = (json.dumps(d, indent=1, sort_keys=True) + '\n').encode('utf-8')

    # the first member becomes a spot and names spot 2
    changed = [(1, 2)] + crew[1:]
    out['toypacket/api_edits/tag_set_both.tpimg'] = image_bytes(tagged_image(marks, spots, changed))
    case('tag_set_both', 'A member gets another kind and its target in one call.', ['set-in-place', 'tag'], changed,
         {'kind': 'bytes', 'file': 'tag_set_both.tpimg'})
    # the crew of crew 0: header, three directory entries, three marks, three spots, the member count
    at = HEAD + 4 * ENTRY + 3 * 4 + 3 * 4 + 1
    case('tag_set_dangling', 'A member of kind 1 names spot 3, which does not exist: refused.',
         ['dangling-reference', 'tag'], [(1, 3)] + crew[1:],
         {'kind': 'refused', 'findings': [{'code': 'dangling-reference', 'severity': 'error', 'offset': at,
                                           'region': 'tp_image.crews'}]})
    case('eligible_tag_refused', 'A member of kind 1 names spot 1, which is not eligible: refused.',
         ['ineligible-target', 'tag'], [(1, 1)] + crew[1:],
         {'kind': 'refused', 'findings': [{'code': 'ineligible-target', 'severity': 'error', 'offset': at,
                                           'region': 'tp_image.crews'}]})
    other = [(0, 1)] + crew[1:]
    out['toypacket/api_edits/eligible_tag_other_table.tpimg'] = image_bytes(tagged_image(marks, spots, other))
    case('eligible_tag_other_table', 'A member of kind 0 names mark 1: the condition on the spots does not apply.',
         ['ineligible-target', 'tag'], other, {'kind': 'bytes', 'file': 'eligible_tag_other_table.tpimg'})
    return out


# The team image: marks and two teams (name, member marks as positions, lead). Mark 0 is a member and no lead,
# mark 1 is the lead of the first team, the second team has no lead.
TEAM_MARKS = ['Ma0', 'Ma1', 'Ma2', 'Ma3']
TEAMS = [('Red', (0, 1, 3), 1), ('Blue', (2,), 255)]


def team_image(marks, teams):
    return {'model': 'TP1A', 'firmware': '1.01',
            'tables': [('marks', 4, [{'name': n} for n in marks]),
                       ('teams', 6, [{'name': n, 'members': list(m), 'lead': lead} for n, m, lead in teams]),
                       ('settings', 12, [{'pin': 1357, 'volume': 6, 'lang': 0, 'label': 'Edit'}])]}


def team_api_cases():
    out = {}

    def case(name, text, covers, call, outcome):
        d = {'name': name, 'description': text, 'base': 'files/image_d_teams.tpimg', 'call': call,
             'covers': covers, 'schema_version': SCHEMA_VERSION, 'outcome': outcome}
        out['toypacket/api_edits/%s.json' % name] = (json.dumps(d, indent=1, sort_keys=True) + '\n').encode('utf-8')

    def done(name, marks, teams):
        out['toypacket/api_edits/%s.tpimg' % name] = image_bytes(team_image(marks, teams))
        return {'kind': 'bytes', 'file': '%s.tpimg' % name}

    def set_call(values):
        return {'fn': 'channels_set', 'list': 'tp.teams', 'slot': 0, 'values': values}

    def delete_call(mark):
        return {'fn': 'channels_delete', 'list': 'tp.marks', 'slots': [mark]}

    red, blue = TEAMS
    case('team_members_set', 'The members of a team, a bitmap of mark positions, are set.', ['set-in-place'],
         set_call({'members': [0, 2]}), done('team_members_set', TEAM_MARKS, [(red[0], (0, 2), red[2]), blue]))
    case('team_lead_set', 'Another mark becomes the lead of a team.', ['set-in-place'],
         set_call({'lead': 3}), done('team_lead_set', TEAM_MARKS, [(red[0], red[1], 3), blue]))
    # mark 0 is a member and no lead: it leaves the bitmap, the later positions move down
    case('team_mark_delete', 'A deleted mark leaves the members; the later marks are renumbered.',
         ['delete', 'drop', 'position'], delete_call(0),
         done('team_mark_delete', TEAM_MARKS[1:], [(red[0], (0, 2), 0), (blue[0], (1,), 255)]))
    # the lead of the first team: header, three directory entries, four marks, the name and the bitmap
    at = HEAD + 3 * ENTRY + 4 * 4 + 5
    case('team_lead_refused', 'The mark that a lead names cannot be deleted.', ['dangling-reference', 'delete'],
         delete_call(1), {'kind': 'refused', 'findings': [{'code': 'dangling-reference', 'severity': 'error',
                                                           'offset': at, 'region': 'tp_image.teams'}]})
    return out


def fixture_images():
    basic_channels = [
        chan(446006, 'Home', 1, 2, 30), chan(145500, 'Rel', 0, 1, 0), chan(433500, 'Tür1', 7, 3, 500),
        chan(118250, 'Air', 2, 0, 12)]
    zones = [zone('Local', 3, 0, False, 2), zone('Fernzone', 1, 3, True, 8)]
    settings = {'pin': 7316, 'volume': 11, 'lang': 1, 'label': 'Base'}
    a_basic = {'model': 'TP1A', 'firmware': '1.01',
               'tables': [('channels', 16, basic_channels), ('zones', 20, zones), ('settings', 12, [settings])]}
    edited = list(basic_channels)
    edited[2] = chan(433500, 'Tür2', 7, 3, 500)
    a_edit = dict(a_basic, tables=[('channels', 16, edited), ('zones', 20, zones), ('settings', 12, [settings])])
    a_empty = {'model': 'TP1A', 'firmware': '1.00',
               'tables': [('channels', 16, []), ('zones', 20, []),
                          ('settings', 12, [{'pin': 42, 'volume': 0, 'lang': 0, 'label': ''}])]}
    # wide records: 4 more bytes in every channel and 4 in every zone, kept as they are
    wide_ch = [chan(446006, 'Base', 1, 2, 30, tail=bytes([1, 2, 0, 4])), chan(430200, 'Hill', 0, 3, 250, tail=bytes(4)),
               chan(144800, 'Raw', 7, 0, 500, tail=bytes([0, 0, 9, 0]))]
    wide_z = [zone('Zone one', 2, 0, True, 1, tail=bytes([0, 7, 0, 0]))]
    b_wide = {'model': 'TP1B', 'firmware': '1.10',
              'tables': [('settings', 12, [{'pin': 5902, 'volume': 15, 'lang': 2, 'label': 'Mob2'}]),
                         ('channels', 20, wide_ch), ('zones', 24, wide_z)]}
    # narrow records: the dwell of a channel (bytes 14 and 15) and the depth of a zone are not decoded; the byte 14
    # that exists is kept
    nar_ch = [chan(446006, 'Nar', 1, 1, 0, tail=bytes([0x2A])), chan(145000, 'Row', 2, 2, 0, tail=bytes([0]))]
    nar_z = [zone('Z', 1, 0, False, 0), zone('Zwei', 2, 1, True, 0)]
    c_narrow = {'model': 'TP1C', 'firmware': '1.10',
                'tables': [('channels', 15, nar_ch), ('zones', 19, nar_z),
                           ('settings', 12, [{'pin': 1048, 'volume': 3, 'lang': 0, 'label': 'New'}])]}
    return {'image_a_basic': a_basic, 'image_a_edit': a_edit, 'image_a_empty': a_empty, 'image_b_wide': b_wide,
            'image_c_narrow': c_narrow, **edit_images()}


# ---------------------------------------------------------------------------------------------- table edits (R21)
# Two more tables of made-up facts. `lists` is a table of stable ids, sorted by name: each list has a counted member
# list of 1-based channel positions (0 is none, a delete of a channel drops the member), a 1-based priority channel
# (cleared) and derived values (size, a copy of it, the first member, a flag, a flag for the list the index names).
# `index` is one record: fixed channel slots (1-based, a delete leaves a gap), a home channel (1-based, falls back to
# channel 1, 255 is a kept sentinel), the id of a home list (cleared), the frequency class bitmaps of the channels
# and the number of channels. `zones.first_channel` is a 0-based channel position that refuses a delete.

# The made-up list rules (ADR 0046): the channel table holds 8 channels in a TP1A file and 3 in a TP1B file (nothing
# is declared for TP1C), the list table 6 lists. A member list of a list keeps one member: an edit that would empty it
# sets channel 1 (position value 1) instead. The fixed slots keep one member: emptying them is refused.
CHANNEL_CAPACITY = {'TP1A': 8, 'TP1B': 3}
LIST_CAPACITY = 6
MEMBER_FALLBACK = 1

BANDS = (('low', 0, 200000), ('mid', 200001, 440000), ('high', 440001, 999999))


def py_item(**kw):
    d = {'id': 0, 'name': '', 'members': [], 'priority': 0, 'size': 0, 'size_copy': 0, 'first': 0,
         'prio_first': False, 'in_use': False}
    d.update(kw)
    return d


def py_index(**kw):
    d = {'slots': [0] * 8, 'home': 1, 'home_list': 0, 'low': [], 'mid': [], 'high': [], 'any': [], 'total': 0}
    d.update(kw)
    return d


def tables_of(im):
    return {name: (size, items) for name, size, items in im['tables']}


def py_derive(im):
    """The derived values of the dictionary, computed from their definitions in this file."""
    t = tables_of(im)
    chans = t['channels'][1]
    index = t['index'][1][0]
    for it in t['lists'][1]:
        it['size'] = len(it['members'])
        it['size_copy'] = it['size']
        it['first'] = it['members'][0] if it['members'] else 0
        it['prio_first'] = it['priority'] == it['first']
        it['in_use'] = it['id'] == index['home_list']
    index['total'] = len(chans)
    for name, lo, hi in BANDS:
        index[name] = [i for i, c in enumerate(chans) if lo <= c['freq'] <= hi]
    index['any'] = sorted(set(index['low']) | set(index['mid']) | set(index['high']))
    return im


def d_image(model, chans, zones, lists, index, firmware='1.01', derive=True):
    im = {'model': model, 'firmware': firmware,
          'tables': [('channels', 16, chans), ('zones', 20, zones),
                     ('settings', 12, [{'pin': 1357, 'volume': 6, 'lang': 0, 'label': 'Edit'}]),
                     ('lists', 21, lists), ('index', 27, [index])]}
    return py_derive(im) if derive else im


def edit_images():
    chans = [chan(446006, 'Home', 1, 2, 30), chan(145500, 'Rel', 0, 1, 0), chan(433500, 'Tuer', 2, 3, 500),
             chan(118250, 'Air', 2, 0, 12), chan(462560, 'Mob', 1, 1, 100), chan(170000, 'VHF', 0, 2, 20)]
    zones = [zone('Local', 3, 0, False, 2), zone('Far', 1, 3, True, 8)]
    lists = [py_item(id=7, name='Alfa', members=[1, 3, 5], priority=3), py_item(id=2, name='Beta', members=[2, 4]),
             py_item(id=5, name='Gama', members=[6], priority=6)]
    index = py_index(slots=[2, 4, 0, 0, 6, 0, 0, 0], home=3, home_list=2)
    d_lists = d_image('TP1A', chans, zones, lists, index)
    d_min = d_image('TP1B', [chan(446006, 'One', 1, 1, 0)], [], [], py_index(slots=[1, 0, 0, 0, 0, 0, 0, 0], home=1),
                    firmware='1.10')
    stale_lists = [py_item(id=3, name='Old', members=[1, 2], priority=1, size=9, size_copy=4, first=7, prio_first=False,
                           in_use=True)]
    stale_index = py_index(slots=[1, 2, 0, 0, 0, 0, 0, 0], home=1, home_list=0, low=[5], mid=[], high=[], any=[],
                           total=9)
    d_stale = d_image('TP1A', [chan(446006, 'Home', 1, 2, 30), chan(145500, 'Rel', 0, 1, 0)], [], stale_lists,
                      stale_index, derive=False)
    # a TP1A file with as many channels as it can hold; one list has one member and one fixed slot is used
    full = [chan(446000 + i, 'C%d' % i, 0, 1, 0) for i in range(CHANNEL_CAPACITY['TP1A'])]
    d_full = d_image('TP1A', full, [], [py_item(id=4, name='Solo', members=[1])],
                     py_index(slots=[3, 0, 0, 0, 0, 0, 0, 0], home=1))
    # the `eligible` rules (ADR 0046): channel 0, the fallback target of the member lists and of the home channel, is an
    # AM channel with a name that the member lists do not take; two lists have the same priority channel
    bad = [dict(c) for c in chans]
    bad[0] = chan(446006, 'Air', 2, 1, 0)
    d_eligible = d_image('TP1A', bad, zones, [py_item(id=8, name='Dora', members=[2], priority=6),
                                              py_item(id=5, name='Gama', members=[6], priority=6)],
                         py_index(slots=[2, 4, 0, 0, 0, 0, 0, 0], home=3))
    # 7 channels: the made-up rule locks the home channel of the index (F41, delete that clears a reference)
    d_lock = d_image('TP1A', chans + [chan(433800, 'Sev', 1, 1, 0)], zones, [dict(it) for it in lists], dict(index))
    return {'image_d_lists': d_lists, 'image_d_min': d_min, 'image_d_stale': d_stale, 'image_d_full': d_full,
            'image_d_eligible': d_eligible, 'image_d_lock': d_lock}


def clone(im):
    return {**im, 'tables': [(n, sz, [dict(it) for it in items]) for n, sz, items in im['tables']]}


GONE = None


def py_remap(v, base, ev, none=(), keep=(), follow=True):
    """The new value of a reference to a position of the channel table after an event, or GONE."""
    if v in none or v in keep:
        return v
    k = v - base
    kind = ev[0]
    if kind == 'add':
        return v + 1 if k >= ev[1] else v
    if kind == 'delete':
        return GONE if k == ev[1] else (v - 1 if k > ev[1] else v)
    f, t = ev[1], ev[2]
    if not follow:
        return v
    if k == f:
        return t + base
    if f < t and f < k <= t:
        return v - 1
    if f > t and t <= k < f:
        return v + 1
    return v


def py_channel_event(im, ev, chans_after):
    """Apply an event on the channel positions to every reference; `chans_after` is the channel list afterwards."""
    t = tables_of(im)
    for z in t['zones'][1]:
        v = py_remap(z['first'], 0, ev)
        assert v is not GONE   # the case never deletes a channel that a zone names
        z['first'] = v
    for it in t['lists'][1]:
        out = []
        for v in it['members']:
            n = py_remap(v, 1, ev, none=(0,))
            if n is not GONE:
                out.append(n)
        if it['members'] and not out and ev[0] == 'delete':
            assert ev[1] != MEMBER_FALLBACK - 1   # a deleted fallback target refuses the edit
            out = [MEMBER_FALLBACK - 1 if ev[1] < MEMBER_FALLBACK - 1 else MEMBER_FALLBACK]
        it['members'] = out
        n = py_remap(it['priority'], 1, ev, none=(0,))
        it['priority'] = 0 if n is GONE else n
    ix = t['index'][1][0]
    ix['slots'] = [0 if (n := py_remap(v, 1, ev, none=(0,), follow=False)) is GONE else n for v in ix['slots']]
    n = py_remap(ix['home'], 1, ev, keep=(255,))
    if n is GONE:
        n = 1   # the fallback target, renumbered: position 0 of the new list
    ix['home'] = n
    return im


def edit_cases(images):
    out = {}
    base = images['image_d_lists']

    def case(name, text, covers, edits, result, base_name='image_d_lists', findings=None):
        d = {'name': name, 'description': text, 'base': 'files/%s.tpimg' % base_name, 'edits': edits,
             'covers': covers, 'schema_version': SCHEMA_VERSION}
        if findings is None:
            out['toypacket/edits/%s.tpimg' % name] = image_bytes(result)
            d['outcome'] = {'kind': 'bytes', 'file': '%s.tpimg' % name}
        else:
            d['outcome'] = {'kind': 'refused', 'findings': findings}
        out['toypacket/edits/%s.json' % name] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False)
                                                  + '\n').encode('utf-8')

    def table_at(im, name):
        off = HEAD + ENTRY * len(im['tables'])
        for n, size, items in im['tables']:
            if n == name:
                return off
            off += size * len(items)

    def chan_add(im, at, c):
        im = clone(im)
        chans = tables_of(im)['channels'][1]
        chans.insert(at, c)
        py_channel_event(im, ('add', at), chans)
        return py_derive(im)

    def chan_delete(im, at):
        im = clone(im)
        chans = tables_of(im)['channels'][1]
        del chans[at]
        py_channel_event(im, ('delete', at), chans)
        return py_derive(im)

    def chan_move(im, f, t):
        im = clone(im)
        chans = tables_of(im)['channels'][1]
        chans.insert(t, chans.pop(f))
        py_channel_event(im, ('move', f, t), chans)
        return py_derive(im)

    new = chan(433125, 'New', 1, 2, 40)
    cdoc = lambda i, c: doc_item('channels', i, c, 16)
    case('pos_add_middle', 'A channel added at position 2 renumbers the zone, the list members and priorities, the '
         'slots and the home channel; every derived value is recomputed.',
         ['add', 'position', 'derived-count', 'derived-copy', 'derived-member_at', 'derived-compare',
          'derived-class_bitmap', 'derived-referenced', 'derived-count-table'],
         [{'op': 'add', 'table': 'tp.channels', 'at': 2, 'entry': cdoc(2, new)}], chan_add(base, 2, new))
    case('pos_add_end', 'A channel added at the end renumbers nothing.', ['add', 'position'],
         [{'op': 'add', 'table': 'tp.channels', 'entry': cdoc(6, new)}], chan_add(base, 6, new))
    case('pos_delete_policies', 'Deleting the last channel drops it from the list members (drop), clears the '
         'priority (clear) and leaves a gap in the fixed slots (gap). The list that loses its only member gets the '
         'fallback member, channel position value 1 (min_members).',
         ['delete', 'position', 'drop', 'clear', 'gap', 'fallback-member'],
         [{'op': 'delete', 'table': 'tp.channels', 'index': 5}], chan_delete(base, 5))
    case('pos_delete_fallback', 'Deleting the home channel sets the home channel to its fallback, position 1; '
         'later positions move down.', ['delete', 'position', 'fallback', 'drop', 'clear'],
         [{'op': 'delete', 'table': 'tp.channels', 'index': 2}], chan_delete(base, 2))
    far = table_at(base, 'zones') + 20 + 17
    case('pos_delete_refused', 'Channel 3 is the first channel of a zone: the delete is refused.',
         ['delete', 'position', 'refuse'], [{'op': 'delete', 'table': 'tp.channels', 'index': 3}], None,
         findings=[{'code': 'dangling-reference', 'severity': 'error', 'offset': far, 'region': 'tp_image.zones'}])
    case('pos_move_forward', 'Moving channel 1 to position 4: the references that follow are renumbered, the fixed '
         'slots stay.', ['move', 'position', 'follow', 'stay'],
         [{'op': 'move', 'table': 'tp.channels', 'from': 1, 'to': 4}], chan_move(base, 1, 4))
    case('pos_move_back', 'Moving channel 4 to position 1.', ['move', 'position', 'follow', 'stay'],
         [{'op': 'move', 'table': 'tp.channels', 'from': 4, 'to': 1}], chan_move(base, 4, 1))
    # the id table: sorted by name, references by id do not change
    newl = py_item(name='Aaa', members=[1, 2], priority=2)
    im = clone(base)
    lists = tables_of(im)['lists'][1]
    newl['id'] = 1   # the smallest unused id above the none value 0
    lists.insert(0, newl)
    case('id_add_sorted', 'A list added without an id sorts to the front and gets the smallest unused id; the '
         'reference by id (the home list) keeps its bytes.', ['add', 'id', 'sort', 'derived-count'],
         [{'op': 'add', 'table': 'tp.lists', 'entry': {k: v for k, v in doc_item('lists', 0, newl, 21).items()
                                                          if k != 'id'}}], py_derive(im))
    im = clone(base)
    t = tables_of(im)
    del t['lists'][1][1]       # the list with id 2, which the index names as its home list
    t['index'][1][0]['home_list'] = 0
    case('id_delete_clear', 'Deleting the list that the index names as home list clears that id.',
         ['delete', 'id', 'clear'], [{'op': 'delete', 'table': 'tp.lists', 'index': 1}], py_derive(im))
    # min_live: the table keeps one channel
    mini = images['image_d_min']
    case('pos_delete_min_live', 'The only channel of a table with min_live 1 cannot be deleted.',
         ['delete', 'min_live'], [{'op': 'delete', 'table': 'tp.channels', 'index': 0}], None, base_name='image_d_min',
         findings=[{'code': 'min-live', 'severity': 'error', 'offset': table_at(mini, 'channels'),
                    'region': 'tp_image.channels'}])
    # capacity and member minimum (ADR 0046)
    full = images['image_d_full']
    wide = images['image_b_wide']
    full_at = lambda im: [{'code': 'table-full', 'severity': 'error', 'offset': table_at(im, 'channels'),
                           'region': 'tp_image.channels'}]
    for cname, im, bname, text in (('pos_add_full_a', full, 'image_d_full', 'A TP1A file with 8 channels is full.'),
                                   ('pos_add_full_b', wide, 'image_b_wide', 'A TP1B file with 3 channels is full.')):
        case(cname, text + ' An add is refused.', ['add', 'capacity', 'table-full'],
             [{'op': 'add', 'table': 'tp.channels', 'entry': cdoc(len(tables_of(im)['channels'][1]), new)}], None,
             base_name=bname, findings=full_at(im))
    case('pos_add_several', 'Three adds to a TP1A file with 6 channels: the third would exceed the capacity of 8 and '
         'refuses the whole call.', ['add', 'capacity', 'table-full'],
         [{'op': 'add', 'table': 'tp.channels', 'entry': cdoc(6 + i, new)} for i in range(3)], None,
         findings=full_at(base))
    over = py_item(name='Aaa', members=[1, 2, 3, 4, 5, 6, 1], priority=2)
    case('id_add_members_over', 'A new list with 7 members, more than the count of the field, is refused.',
         ['add', 'id', 'members-over-count', 'table-full'],
         [{'op': 'add', 'table': 'tp.lists', 'entry': {k: v for k, v in doc_item('lists', 0, over, 21).items()
                                                          if k != 'id'}}], None,
         findings=[{'code': 'table-full', 'severity': 'error', 'offset': table_at(base, 'lists') + 10,
                    'region': 'tp_image.lists'}])
    case('pos_delete_fallback_refused', 'The only member of a list is deleted and it is the fallback target: the '
         'delete is refused.', ['delete', 'min-members', 'fallback-member'],
         [{'op': 'delete', 'table': 'tp.channels', 'index': 0}], None, base_name='image_d_full',
         findings=[{'code': 'min-members', 'severity': 'error', 'offset': table_at(full, 'lists') + 10,
                    'region': 'tp_image.lists'}])
    bad = images['image_d_eligible']
    case('eligible_fallback_refused', 'The home channel is deleted and its fallback, channel 0, is an AM channel: '
         'refused.', ['delete', 'fallback', 'ineligible-target'], [{'op': 'delete', 'table': 'tp.channels', 'index': 2}],
         None, base_name='image_d_eligible',
         findings=[{'code': 'ineligible-target', 'severity': 'error', 'offset': table_at(bad, 'index') + 8,
                    'region': 'tp_image.index'}])
    case('eligible_member_fallback_refused', 'The only member of a list is deleted and the fallback member is not '
         'eligible: refused.', ['delete', 'fallback-member', 'ineligible-target', 'min-members'],
         [{'op': 'delete', 'table': 'tp.channels', 'index': 5}], None, base_name='image_d_eligible',
         findings=[{'code': 'min-members', 'severity': 'error', 'offset': table_at(bad, 'lists') + 21 + 10,
                    'region': 'tp_image.lists'}])
    case('pos_delete_min_members', 'Deleting the channel of the only used fixed slot would leave the slots without a '
         'member: refused.', ['delete', 'min-members'], [{'op': 'delete', 'table': 'tp.channels', 'index': 2}], None,
         base_name='image_d_full',
         findings=[{'code': 'min-members', 'severity': 'error', 'offset': table_at(full, 'index'),
                    'region': 'tp_image.index'}])
    # derived values are recomputed only by an edit
    stale = images['image_d_stale']
    after = clone(stale)
    ch = tables_of(after)['channels'][1]
    ch.insert(2, new)
    py_channel_event(after, ('add', 2), ch)
    case('derived_after_stale', 'A file with stale derived values keeps them until an edit recomputes them all.',
         ['add', 'position', 'derived-stale', 'derived-count', 'derived-class_bitmap'],
         [{'op': 'add', 'table': 'tp.channels', 'at': 2, 'entry': cdoc(2, new)}], py_derive(after),
         base_name='image_d_stale')
    return out


def api_edit_cases(images):
    """-> {relative path: bytes} of conformance/toypacket/api_edits/ (api_edit_case.schema.json): the calls of the edit
    API of the shells. The expected files come from the image description above, not from the Rust code."""
    out = {}
    base = images['image_d_lists']

    def case(name, text, covers, call, result, findings=None, base_name='image_d_lists', effects=None, error=None):
        # the cases of the edit API additions (schema 1.1.0, ADR 0043) declare the minor that introduced their words
        version = '1.1.0' if call['fn'] in ('channels_add', 'channels_duplicate', 'channels_move',
                                            'channels_set_many') else SCHEMA_VERSION
        d = {'name': name, 'description': text, 'base': 'files/%s.tpimg' % base_name, 'call': call,
             'covers': covers, 'schema_version': version}
        if error is not None:
            d['outcome'] = {'kind': 'error', 'error': error}
        elif findings is None:
            out['toypacket/api_edits/%s.tpimg' % name] = image_bytes(result)
            d['outcome'] = {'kind': 'bytes', 'file': '%s.tpimg' % name}
            if effects is not None:
                d['outcome']['effects'] = effects
        else:
            d['outcome'] = {'kind': 'refused', 'findings': findings}
        out['toypacket/api_edits/%s.json' % name] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False)
                                                      + '\n').encode('utf-8')

    def table_at(im, name):
        off = HEAD + ENTRY * len(im['tables'])
        for n, size, items in im['tables']:
            if n == name:
                return off
            off += size * len(items)

    # a live channel: the given fields change and the derived values are recomputed (the band bitmaps follow the
    # frequency)
    im = clone(base)
    chans = tables_of(im)['channels'][1]
    chans[1] = dict(chans[1], name='Rel2', dwell=40)
    case('set_in_place', 'The name and the dwell of channel 1 change.', ['set-in-place'],
         {'fn': 'channels_set', 'list': 'tp.channels', 'slot': 1, 'values': {'name': 'Rel2', 'dwell_ms': 400}},
         py_derive(im))
    im = clone(base)
    chans = tables_of(im)['channels'][1]
    chans[0] = dict(chans[0], freq=100000)
    case('set_in_place_derived', 'Channel 0 moves to a lower band: the band bitmaps are recomputed.',
         ['set-in-place', 'derived-class_bitmap'],
         {'fn': 'channels_set', 'list': 'tp.channels', 'slot': 0, 'values': {'freq_khz': 100000}}, py_derive(im))
    # the end of a table sized at run time: an entry is added there
    im = clone(base)
    chans = tables_of(im)['channels'][1]
    chans.append(chan(433125, 'New', 1, 2, 40))
    case('set_create_position', 'Slot 6 is the end of the channel table: a channel is added there.',
         ['set-create', 'position'],
         {'fn': 'channels_set', 'list': 'tp.channels', 'slot': 6,
          'values': {'freq_khz': 433125, 'name': 'New', 'mode': 'NFM', 'power': 2, 'dwell_ms': 400}}, py_derive(im))
    # an id table: the slot names the id of the new list, and the list sorts by name
    newl = py_item(id=1, name='Aaa', members=[1, 2], priority=2)
    im = clone(base)
    tables_of(im)['lists'][1].insert(0, newl)
    case('set_create_id', 'A list with the new id 1 is added; it sorts to the front.', ['set-create', 'id'],
         {'fn': 'channels_set', 'list': 'tp.lists', 'slot': 1,
          'values': {'name': 'Aaa', 'members': [1, 2], 'priority': 2}}, py_derive(im))
    # deletes: from the back, so that the positions stay valid; the policies of the references apply
    im = clone(base)
    chans = tables_of(im)['channels'][1]
    for at in (5, 4):
        del chans[at]
        py_channel_event(im, ('delete', at), chans)
    case('delete_two', 'Deleting channels 4 and 5 drops them from the lists, clears the priority and leaves gaps. '
         'The list that loses its only member gets the fallback member (min_members).',
         ['delete', 'position', 'fallback-member'], {'fn': 'channels_delete', 'list': 'tp.channels', 'slots': [4, 5]}, py_derive(im))
    far = table_at(base, 'zones') + 20 + 17
    case('delete_refused', 'Channel 3 is the first channel of a zone: the delete is refused.',
         ['delete', 'dangling-reference'], {'fn': 'channels_delete', 'list': 'tp.channels', 'slots': [3]}, None,
         findings=[{'code': 'dangling-reference', 'severity': 'error', 'offset': far, 'region': 'tp_image.zones'}])
    case('set_dangling', 'The members of the list with id 7 name channel 9, which does not exist: refused.',
         ['set-in-place', 'dangling-reference'],
         {'fn': 'channels_set', 'list': 'tp.lists', 'slot': 7, 'values': {'members': [1, 3, 9]}}, None,
         findings=[{'code': 'dangling-reference', 'severity': 'error', 'offset': table_at(base, 'lists') + 10,
                    'region': 'tp_image.lists'}])
    # capacity and member minimum (ADR 0046)
    nv_full = {'freq_khz': 433125, 'name': 'New', 'mode': 'NFM', 'power': 2, 'dwell_ms': 400}
    for cname, bname, text in (('add_full_a', 'image_d_full', 'A TP1A file with 8 channels is full.'),
                               ('add_full_b', 'image_b_wide', 'A TP1B file with 3 channels is full.')):
        case(cname, text + ' An add is refused.', ['add', 'capacity', 'table-full'],
             {'fn': 'channels_add', 'list': 'tp.channels', 'values': nv_full}, None, base_name=bname,
             findings=[{'code': 'table-full', 'severity': 'error', 'offset': table_at(images[bname], 'channels'),
                        'region': 'tp_image.channels'}])
    case('set_members_over', 'The list with id 7 gets 7 members, more than the count of the field: refused.',
         ['set-in-place', 'members-over-count', 'table-full'],
         {'fn': 'channels_set', 'list': 'tp.lists', 'slot': 7, 'values': {'members': [1, 2, 3, 4, 5, 6, 1]}}, None,
         findings=[{'code': 'table-full', 'severity': 'error', 'offset': table_at(base, 'lists') + 10,
                    'region': 'tp_image.lists'}])
    im = clone(base)
    tables_of(im)['lists'][1][2]['members'] = [1]
    case('set_members_fallback', 'The members of the list with id 5 are cleared: the list gets the fallback member.',
         ['set-in-place', 'fallback-member'],
         {'fn': 'channels_set', 'list': 'tp.lists', 'slot': 5, 'values': {'members': []}}, py_derive(im))
    im = clone(base)
    chans = tables_of(im)['channels'][1]
    del chans[5]
    py_channel_event(im, ('delete', 5), chans)
    case('delete_fallback', 'Deleting the only member of the list with id 5 sets the fallback member.',
         ['delete', 'fallback-member'], {'fn': 'channels_delete', 'list': 'tp.channels', 'slots': [5]}, py_derive(im))
    full = images['image_d_full']
    case('delete_fallback_refused', 'The only member of a list is deleted and it is the fallback target: refused.',
         ['delete', 'min-members', 'fallback-member'],
         {'fn': 'channels_delete', 'list': 'tp.channels', 'slots': [0]}, None, base_name='image_d_full',
         findings=[{'code': 'min-members', 'severity': 'error', 'offset': table_at(full, 'lists') + 10,
                    'region': 'tp_image.lists'}])
    case('delete_min_members', 'Deleting the channel of the only used fixed slot: refused.', ['delete', 'min-members'],
         {'fn': 'channels_delete', 'list': 'tp.channels', 'slots': [2]}, None, base_name='image_d_full',
         findings=[{'code': 'min-members', 'severity': 'error', 'offset': table_at(full, 'index'),
                    'region': 'tp_image.index'}])
    # a delete that clears a reference fires the dependency effects of the referrer (F41): deleting the list that the
    # index names as home list clears it, and the made-up rule sets the home channel to 255. No cascade.
    im = clone(base)
    t = tables_of(im)
    del t['lists'][1][1]
    t['index'][1][0].update(home_list=0, home=255)
    case('delete_clear_effects', 'Deleting the list with id 2, the home list of the index, clears the home list: its '
         'dependency rule sets the home channel to 255.', ['delete', 'id', 'clear', 'dependency-effects'],
         {'fn': 'channels_delete', 'list': 'tp.lists', 'slots': [2]}, py_derive(im),
         effects=[{'target': 'home', 'action': 'set', 'old': 3, 'new': 255, 'cause': 'home_list'}])
    # a delete of a list that no clearing reference names fires nothing
    im = clone(base)
    del tables_of(im)['lists'][1][0]
    case('delete_no_effects', 'Deleting the list with id 7, which no clearing reference names, fires no effect.',
         ['delete', 'id', 'dependency-effects'], {'fn': 'channels_delete', 'list': 'tp.lists', 'slots': [7]},
         py_derive(im), effects=[])
    # the home channel is locked while the file holds 7 channels: the companion change is refused, nothing is deleted
    case('delete_clear_locked', 'The file holds 7 channels, so the home channel is locked: the delete that would set '
         'it is refused.', ['delete', 'id', 'clear', 'dependency-refused'],
         {'fn': 'channels_delete', 'list': 'tp.lists', 'slots': [2]}, None, base_name='image_d_lock',
         findings=[{'code': 'field-not-editable', 'severity': 'error',
                    'offset': table_at(images['image_d_lock'], 'index') + 8, 'region': 'tp_image.index'}])
    # eligible targets (ADR 0046): a list takes no member named Air and no AM priority channel, the home channel is no
    # AM channel
    def list_set(name, text, covers, slot, values, result=None, findings=None, base_name='image_d_lists'):
        case(name, text, covers + ['ineligible-target'],
             {'fn': 'channels_set', 'list': 'tp.lists', 'slot': slot, 'values': values}, result, findings=findings,
             base_name=base_name)

    def refused(offset, code='ineligible-target', region='tp_image.lists'):
        return {'code': code, 'severity': 'error', 'offset': offset, 'region': region}

    gama = table_at(base, 'lists') + 21 * 2
    for name, value, text in (('eligible_set', 5, 'An NFM channel becomes the priority channel.'),
                              ('eligible_set_none', 0, 'The priority channel is cleared: none is always accepted.')):
        im = clone(base)
        tables_of(im)['lists'][1][2]['priority'] = value
        list_set(name, text, ['set-in-place'], 5, {'priority': value}, py_derive(im))
    list_set('eligible_set_refused', 'An AM channel as priority channel is refused.', ['set-in-place'], 5,
             {'priority': 3}, findings=[refused(gama + 16)])
    list_set('eligible_member_refused', 'A member named Air is refused.', ['set-in-place'], 5, {'members': [6, 4]},
             findings=[refused(gama + 10)])
    im = clone(base)
    tables_of(im)['lists'][1][0]['name'] = 'Alfb'
    list_set('eligible_stored_kept', 'The stored AM priority channel stays when the name of its list changes.',
             ['set-in-place', 'stored-ineligible'], 7, {'name': 'Alfb'}, py_derive(im))
    bad = images['image_d_eligible']
    lists_at = table_at(bad, 'lists')
    case('eligible_made_ineligible', 'Channel 5, the priority channel of two lists, changes to AM: refused, with each '
         'list in the findings.', ['set-in-place', 'ineligible-target', 'referrer'],
         {'fn': 'channels_set', 'list': 'tp.channels', 'slot': 5, 'values': {'mode': 'AM'}}, None,
         base_name='image_d_eligible', findings=[refused(lists_at + 16), refused(lists_at + 21 + 16)])
    list_set('eligible_set_fallback_refused', 'The members are cleared and the fallback member is not eligible: '
             'refused.', ['set-in-place', 'fallback-member', 'min-members'], 5, {'members': []},
             findings=[refused(lists_at + 21 + 10, 'min-members')], base_name='image_d_eligible')
    # settings
    im = clone(base)
    tables_of(im)['settings'][1][0]['lang'] = LANGS.index('fr')
    case('setting_enum', 'The language setting is set to fr.', ['setting-enum'],
         {'fn': 'settings_set', 'setting': 'language', 'value': 'fr'}, py_derive(im))
    im = clone(base)
    tables_of(im)['settings'][1][0]['volume'] = 9
    case('setting_range', 'The volume setting (range 0 to 15) is set to 9.', ['setting-range'],
         {'fn': 'settings_set', 'setting': 'volume', 'value': 9}, py_derive(im))
    # field dependency rules (the made-up rules of fields.json): the dwell of a channel is locked while its mode is AM,
    # a change to AM sets the power to 1 and resets the dwell to 0; the volume is locked unless the language is en, and
    # a change of the language to en sets the volume to 8
    chan_at = table_at(base, 'channels')
    # the edit API additions (ADR 0043 decision 5)
    def chan_edit(f, *a):
        im = clone(base)
        chans = tables_of(im)['channels'][1]
        f(im, chans, *a)
        return im

    def add_at(at, c):
        im = clone(base)
        chans = tables_of(im)['channels'][1]
        chans.insert(at, c)
        py_channel_event(im, ('add', at), chans)
        return py_derive(im)

    def move_to(f, t):
        im = clone(base)
        chans = tables_of(im)['channels'][1]
        chans.insert(t, chans.pop(f))
        py_channel_event(im, ('move', f, t), chans)
        return py_derive(im)

    nv = {'freq_khz': 433125, 'name': 'New', 'mode': 'NFM', 'power': 2, 'dwell_ms': 400}
    newc = chan(433125, 'New', 1, 2, 40)
    case('add_middle', 'A channel added at position 2 renumbers the references to the later channels.', ['add'],
         {'fn': 'channels_add', 'list': 'tp.channels', 'values': nv, 'at': 2}, add_at(2, newc))
    case('add_end', 'A channel added without a place goes to the end of the table.', ['add'],
         {'fn': 'channels_add', 'list': 'tp.channels', 'values': nv}, add_at(6, newc))
    case('add_out_of_range', 'Position 9 is past the end of the channel table: a request error.',
         ['add', 'out-of-range'], {'fn': 'channels_add', 'list': 'tp.channels', 'values': nv, 'at': 9}, None,
         error='request')
    for name, at, ident, text in (('add_id_sorted', None, 1, 'A list added without an id gets the smallest unused id '
                                   'and sorts to the front.'),
                                  ('add_id_at', 4, 4, 'A list added with `at` 4 has the id 4 and sorts to the front.')):
        im = clone(base)
        tables_of(im)['lists'][1].insert(0, py_item(id=ident, name='Aaa', members=[1, 2], priority=2))
        call = {'fn': 'channels_add', 'list': 'tp.lists', 'values': {'name': 'Aaa', 'members': [1, 2], 'priority': 2}}
        if at is not None:
            call['at'] = at
        case(name, text, ['add', 'sort'], call, py_derive(im))
    case('add_dangling', 'A new list whose members name channel 9, which does not exist, is refused.',
         ['add', 'dangling-reference'],
         {'fn': 'channels_add', 'list': 'tp.lists', 'values': {'name': 'Aaa', 'members': [1, 9], 'priority': 2}}, None,
         findings=[{'code': 'dangling-reference', 'severity': 'error', 'offset': table_at(base, 'lists') + 21 * 3 + 10,
                    'region': 'tp_image.lists'}])
    copy1 = dict(tables_of(base)['channels'][1][1])
    case('duplicate_middle', 'A copy of channel 1 goes to position 2; the references to the later channels are '
         'renumbered.', ['duplicate'], {'fn': 'channels_duplicate', 'list': 'tp.channels', 'slot': 1, 'at': 2},
         add_at(2, copy1))
    case('duplicate_end', 'A copy of channel 1 without a place goes to the end.', ['duplicate'],
         {'fn': 'channels_duplicate', 'list': 'tp.channels', 'slot': 1}, add_at(6, copy1))
    case('move_forward', 'Moving channel 1 to position 4: the references that follow are renumbered, the fixed slots '
         'stay.', ['move'], {'fn': 'channels_move', 'list': 'tp.channels', 'slot': 1, 'to': 4}, move_to(1, 4))
    case('move_back', 'Moving channel 4 to position 1.', ['move'],
         {'fn': 'channels_move', 'list': 'tp.channels', 'slot': 4, 'to': 1}, move_to(4, 1))
    case('move_out_of_range', 'Position 6 is past the last channel: a request error.', ['move', 'out-of-range'],
         {'fn': 'channels_move', 'list': 'tp.channels', 'slot': 1, 'to': 6}, None, error='request')
    im = clone(base)
    chans = tables_of(im)['channels'][1]
    chans[0] = dict(chans[0], mode=2, power=1, dwell=0)
    chans[1] = dict(chans[1], name='Rel2')
    case('set_many_effects', 'Channel 0 changes to AM (its power is set and its dwell reset) and channel 1 is '
         'renamed in one step.', ['set-many', 'dependency-effects'],
         {'fn': 'channels_set_many', 'list': 'tp.channels',
          'items': [{'slot': 0, 'values': {'mode': 'AM'}}, {'slot': 1, 'values': {'name': 'Rel2'}}]}, py_derive(im),
         effects=[{'target': 'power', 'action': 'set', 'old': 2, 'new': 1, 'cause': 'mode'},
                  {'target': 'dwell_ms', 'action': 'reset', 'old': 300, 'new': 0, 'cause': 'mode'}])
    case('set_many_atomic', 'The first item is valid, the second changes the locked dwell of channel 2: the whole '
         'call is refused and nothing changes.', ['set-many', 'atomic', 'dependency-refused'],
         {'fn': 'channels_set_many', 'list': 'tp.channels',
          'items': [{'slot': 1, 'values': {'name': 'Rel2'}}, {'slot': 2, 'values': {'dwell_ms': 100}}]}, None,
         findings=[{'code': 'field-not-editable', 'severity': 'error', 'offset': chan_at + 16 * 2 + 14,
                    'region': 'tp_image.channels'}])
    case('dep_refused', 'The dwell of channel 2 (mode AM) is locked: the change is refused.',
         ['set-in-place', 'dependency-refused'],
         {'fn': 'channels_set', 'list': 'tp.channels', 'slot': 2, 'values': {'dwell_ms': 100}}, None,
         findings=[{'code': 'field-not-editable', 'severity': 'error', 'offset': chan_at + 16 * 2 + 14,
                    'region': 'tp_image.channels'}])
    im = clone(base)
    chans = tables_of(im)['channels'][1]
    chans[2] = dict(chans[2], mode=0, dwell=10)
    case('dep_applied', 'Channel 2 changes to FM and its dwell in one call: the condition is judged on the result.',
         ['set-in-place', 'dependency-applied'],
         {'fn': 'channels_set', 'list': 'tp.channels', 'slot': 2, 'values': {'mode': 'FM', 'dwell_ms': 100}},
         py_derive(im), effects=[])
    im = clone(base)
    chans = tables_of(im)['channels'][1]
    chans[0] = dict(chans[0], mode=2, power=1, dwell=0)
    case('dep_effects', 'Channel 0 changes to AM: its power is set to 1 and its dwell is reset.',
         ['set-in-place', 'dependency-effects'],
         {'fn': 'channels_set', 'list': 'tp.channels', 'slot': 0, 'values': {'mode': 'AM'}}, py_derive(im),
         effects=[{'target': 'power', 'action': 'set', 'old': 2, 'new': 1, 'cause': 'mode'},
                  {'target': 'dwell_ms', 'action': 'reset', 'old': 300, 'new': 0, 'cause': 'mode'}])
    # the basic image has the language de: the volume is locked
    basic = fixture_images()['image_a_basic']
    case('dep_setting_refused', 'The volume is locked while the language is not en: the change is refused.',
         ['setting-range', 'dependency-refused'], {'fn': 'settings_set', 'setting': 'volume', 'value': 9}, None,
         findings=[{'code': 'field-not-editable', 'severity': 'error', 'offset': table_at(basic, 'settings') + 2,
                    'region': 'tp_image.settings'}], base_name='image_a_basic')
    im = clone(basic)
    tables_of(im)['settings'][1][0].update(lang=LANGS.index('en'), volume=8)
    case('dep_setting_effect', 'The language changes to en: the volume is set to 8.',
         ['setting-enum', 'dependency-effects'], {'fn': 'settings_set', 'setting': 'language', 'value': 'en'}, im,
         base_name='image_a_basic',
         effects=[{'target': 'volume', 'action': 'set', 'old': 11, 'new': 8, 'cause': 'language'}])
    return out


def ui_e2e_cases(images):
    """-> {relative path: bytes} of conformance/toypacket/ui_e2e/ (ui_e2e_case.schema.json): the end-to-end test of the UI
    shell opens the basic image (language de, so the volume is locked), changes the language to en (the volume is set to
    8 and unlocked) and sets the volume. The expected files come from the image description, not from the Rust code."""
    out = {}
    name = 'dependency_rules'
    im = clone(fixture_images()['image_a_basic'])
    tables_of(im)['settings'][1][0].update(lang=LANGS.index('en'), volume=9)
    data = image_bytes(im)
    _plain, lossless, _secrets = image_doc(im, data, 'tp_image')
    case = {'name': name,
            'description': 'The volume is locked while the language is de. The language changes to en, which sets and '
                           'unlocks the volume; the volume is then set. The saved file and the exported lossless '
                           'document are the expected ones.',
            'base': 'files/image_a_basic.tpimg',
            'edits': [{'fn': 'settings_set', 'setting': 'language', 'value': 'en'},
                      {'fn': 'settings_set', 'setting': 'volume', 'value': 9}],
            'dependencies': {'disabled_before': ['volume'], 'disabled_after': [],
                             'effects_shown': [{'target': 'volume', 'action': 'set', 'cause': 'language'}]},
            'outcome': {'image': '%s.tpimg' % name, 'document': '%s.lossless.json' % name},
            'covers': ['setting-enum', 'setting-range', 'dependency-effects'], 'schema_version': '1.0.0'}
    out['toypacket/ui_e2e/%s.json' % name] = (json.dumps(case, indent=1, sort_keys=True, ensure_ascii=False)
                                              + '\n').encode('utf-8')
    out['toypacket/ui_e2e/%s.tpimg' % name] = data
    out['toypacket/ui_e2e/%s.lossless.json' % name] = (json.dumps(lossless, indent=1, sort_keys=True,
                                                                  ensure_ascii=False) + '\n').encode('utf-8')
    return out


# ---------------------------------------------------------------------------------------------- documents

def detect_doc(data, fmt, model):
    return {'pack': PACK, 'format': fmt, 'layout': 'main', 'radio': RADIO, 'size': len(data), 'model': model,
            'model_status': MODELS[model] if model else None}


def finding(code, rule, offset, region, message, path=None):
    f = {'code': code, 'severity': SEVERITY[code], 'rule': rule, 'offset': offset, 'region': region,
         'message': message}
    if path is not None:
        f['path'] = path
    return f


def findings_doc(case, fmt, base, mutation, findings):
    rows = sorted(findings, key=lambda f: (f['offset'], f['code'], f['rule'], f['region']))
    return {'case': case, 'format': fmt, 'base': base, 'input': 'file', 'mutation': mutation,
            'findings': rows, 'schema_version': SCHEMA_VERSION}


def entry_at(i):
    return HEAD + ENTRY * i


def edit(data, at, value):
    b = bytearray(data)
    b[at:at + len(value)] = value
    return bytes(b)


# The dual files (ADR 0057): a settings record whose doc_keys carry the prefix `settings` and a group, four rows of one
# record and the same record once more in a second region (a home row), so the list of rows has no capacity of its own.
DUAL_ROWS = 4
DUAL_NO_ROW = 255   # the level value that names no row
DUAL_FIXTURES = {   # name -> (model, squelch, level, rows as (name, step), home row)
    'dual_a': ('TP1A', 6, 1, [('Aaa', 10), ('Bbb', 20)], ('Hom', 5)),
}


def dual_bytes(model, squelch, level, rows, home):
    """A dual file (.tpd): TPDL, the model code, the squelch, the level, four places of rows (a name of 3 characters and
    a step; an empty place has the step byte 0xFF) and the home row."""
    assert len(rows) <= DUAL_ROWS and 0 <= squelch <= 15
    out = b'TPDL' + model.encode('ascii') + bytes([squelch, level])
    for i in range(DUAL_ROWS):
        out += (rows[i][0].encode('ascii') + bytes([rows[i][1]])) if i < len(rows) else b'\x00\x00\x00\xff'
    return out + home[0].encode('ascii') + bytes([home[1]])


def dual_docs(data, model, squelch, level, rows, home):
    """(plain, lossless, secrets) of a dual file: the settings are nested by their doc_key."""
    doc = {'radio': RADIO, 'pack': PACK, 'layout': 'main',
           'source': {'format': 'tp_dual', 'file': {'size': len(data), 'sha256': sha(data)}},
           'header': {'magic': 'TPDL', 'model': model},
           'settings': {'squelch': squelch, 'audio': {'level': level}},
           'rows': [{'index': i, 'name': n, 'step': s} for i, (n, s) in enumerate(rows)],
           'home': [{'index': 0, 'name': home[0], 'step': home[1]}]}
    return doc, json.loads(json.dumps(doc)), {'radio': RADIO, 'source': doc['source'], 'secrets': {}}


def dual_cases():
    """-> {relative path: bytes}: the edit case of the add to a list whose record a second region stores too, and the
    cases of the settings set with a prefixed (`squelch`) and a grouped (`audio.level`) doc_key."""
    out = {}
    model, squelch, level, rows, home = DUAL_FIXTURES['dual_a']
    new = ('Ccc', 30)

    def put(path, d):
        out['toypacket/' + path] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')

    def case(folder, name, text, covers, body, result=None, findings=None):
        d = {'name': name, 'description': text, 'base': 'files/dual_a.tpd', 'covers': covers,
             'schema_version': SCHEMA_VERSION, **body}
        if findings is None:
            out['toypacket/%s/%s.tpd' % (folder, name)] = result
            d['outcome'] = {'kind': 'bytes', 'file': '%s.tpd' % name}
        else:
            d['outcome'] = {'kind': 'refused', 'findings': findings}
        put('%s/%s.json' % (folder, name), d)

    case('edits', 'dual_add_second_region', 'An add to the rows, whose record the home region stores too: the list has '
         'no capacity of its own, so the add is applied.', ['add', 'position', 'second-region'],
         {'edits': [{'op': 'add', 'table': 'tp.dual_rows', 'entry': {'name': new[0], 'step': new[1]}}]},
         dual_bytes(model, squelch, level, rows + [new], home))
    case('api_edits', 'dual_setting_prefixed', 'The setting squelch has the doc_key settings.squelch: it is set by the '
         'name squelch.', ['setting-range', 'setting-prefixed'],
         {'call': {'fn': 'settings_set', 'setting': 'squelch', 'value': 9}},
         dual_bytes(model, 9, level, rows, home))
    case('api_edits', 'dual_setting_grouped', 'The setting audio.level has the doc_key settings.audio.level: it is '
         'set by the name audio.level, and the reference to a live row is kept.', ['setting-reference', 'setting-grouped'],
         {'call': {'fn': 'settings_set', 'setting': 'audio.level', 'value': 0}},
         dual_bytes(model, squelch, 0, rows, home))
    case('api_edits', 'dual_setting_grouped_dangling', 'The setting audio.level names row 3, which is not live: '
         'refused.', ['dangling-reference', 'setting-grouped'],
         {'call': {'fn': 'settings_set', 'setting': 'audio.level', 'value': 3}}, findings=[
             {'code': 'dangling-reference', 'severity': 'error', 'offset': 9, 'region': 'tp_dual.settings'}])
    return out



# The numbered files (ADR 0059): six places numbered 1 to 6; the file stores no number, the place gives it. The document
# lists the used places with their number under `slot` (the id_key of the table), and the label of a place is derived
# from its number by the format.
NUMBERED_PLACES = 6
NUMBERED_FIXTURES = {   # name -> (model, pick, {number: freq})
    'numbered_a': ('TP1A', 5, {1: 100, 2: 200, 5: 500}),
}


def numbered_label(number):
    return 'P%03d' % number


def numbered_bytes(model, pick, places):
    """A numbered file (.tpq): TPNQ, the model code, the picked number (0: none) and six places of a label (4
    characters) and a frequency (u16 little endian); an unused place is six zero bytes."""
    assert all(1 <= n <= NUMBERED_PLACES for n in places) and 0 <= pick <= NUMBERED_PLACES
    out = b'TPNQ' + model.encode('ascii') + bytes([pick])
    for n in range(1, NUMBERED_PLACES + 1):
        out += (numbered_label(n).encode('ascii') + struct.pack('<H', places[n])) if n in places else bytes(6)
    return out


def numbered_docs(data, model, pick, places):
    """(plain, lossless, secrets) of a numbered file."""
    doc = {'radio': RADIO, 'pack': PACK, 'layout': 'main',
           'source': {'format': 'tp_numbered', 'file': {'size': len(data), 'sha256': sha(data)}},
           'header': {'magic': 'TPNQ', 'model': model},
           'settings': {'pick': pick},
           'entries': [{'slot': n, 'label': numbered_label(n), 'freq': places[n]} for n in sorted(places)]}
    return doc, json.loads(json.dumps(doc)), {'radio': RADIO, 'source': doc['source'], 'secrets': {}}


def numbered_cases():
    """-> {relative path: bytes}: the edit cases of the lists whose format gives each entry its number."""
    out = {}
    model, pick, places = NUMBERED_FIXTURES['numbered_a']
    table = 'tp.numbered'

    def put(path, d):
        out['toypacket/' + path] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')

    def case(folder, name, text, covers, body, result=None, error=None):
        d = {'name': name, 'description': text, 'base': 'files/numbered_a.tpq', 'covers': covers,
             'schema_version': SCHEMA_VERSION, **body}
        if error is not None:
            d['outcome'] = {'kind': 'error', 'error': error}
        else:
            out['toypacket/%s/%s.tpq' % (folder, name)] = result
            d['outcome'] = {'kind': 'bytes', 'file': '%s.tpq' % name}
        put('%s/%s.json' % (folder, name), d)

    def made(extra, drop=()):
        merged = {n: f for n, f in {**places, **extra}.items() if n not in drop}
        return numbered_bytes(model, pick, merged)

    case('edits', 'numbered_edit_add', 'An add of the entry 4 to the list: the file places it by its number.',
         ['add', 'id-key'], {'edits': [{'op': 'add', 'table': table, 'entry': {'slot': 4, 'freq': 400}}]},
         made({4: 400}))
    case('api_edits', 'numbered_add_at', 'An add at the number 4: the entry is placed by its number and its label '
         'is the one of 4.', ['add', 'id-key'],
         {'call': {'fn': 'channels_add', 'list': table, 'values': {'freq': 400}, 'at': 4}}, made({4: 400}))
    case('api_edits', 'numbered_add_value', 'An add with the number 4 in the values and no place gives the same '
         'file.', ['add', 'id-key'],
         {'call': {'fn': 'channels_add', 'list': table, 'values': {'slot': 4, 'freq': 400}}}, made({4: 400}))
    case('api_edits', 'numbered_add_free', 'An add without a number takes the smallest free number, 3.',
         ['add', 'id-key'], {'call': {'fn': 'channels_add', 'list': table, 'values': {'freq': 300}}},
         made({3: 300}))
    case('api_edits', 'numbered_add_above_range', 'An add at the number 7 is outside the range 1 to 6.',
         ['add', 'id-key', 'range'],
         {'call': {'fn': 'channels_add', 'list': table, 'values': {'freq': 700}, 'at': 7}}, error='request')
    case('api_edits', 'numbered_add_in_use', 'An add at the number 5 is refused: 5 is in use.',
         ['add', 'id-key', 'in-use'],
         {'call': {'fn': 'channels_add', 'list': table, 'values': {'freq': 700}, 'at': 5}}, error='request')
    case('api_edits', 'numbered_add_differs', 'An add at 4 with the number 3 in the values is refused.',
         ['add', 'id-key'],
         {'call': {'fn': 'channels_add', 'list': table, 'values': {'slot': 3, 'freq': 700}, 'at': 4}},
         error='request')
    case('api_edits', 'numbered_duplicate', 'A duplicate of 2 takes the number 6, and the label of 6.',
         ['duplicate', 'id-key'],
         {'call': {'fn': 'channels_duplicate', 'list': table, 'slot': 2, 'at': 6}}, made({6: 200}))
    case('api_edits', 'numbered_delete', 'A delete of 2 keeps the numbers of the others: the setting that names 5 '
         'still holds 5.', ['delete', 'id-key'],
         {'call': {'fn': 'channels_delete', 'list': table, 'slots': [2]}}, made({}, drop=(2,)))
    case('api_edits', 'numbered_move', 'A move is refused: the format places an entry by its number.',
         ['move', 'id-key'], {'call': {'fn': 'channels_move', 'list': table, 'slot': 1, 'to': 2}}, error='request')
    case('api_edits', 'numbered_set_create', 'A set of the free number 3 creates the entry 3.',
         ['set', 'id-key'],
         {'call': {'fn': 'channels_set', 'list': table, 'slot': 3, 'values': {'freq': 300}}}, made({3: 300}))
    case('api_edits', 'numbered_set_other_number', 'A set of the entry 1 with the number 2 in the values is '
         'refused.', ['set', 'id-key'],
         {'call': {'fn': 'channels_set', 'list': table, 'slot': 1, 'values': {'slot': 2}}}, error='request')
    return out


def build_fixtures():
    """-> {path relative to conformance/: bytes}"""
    files = {}

    def put_json(path, obj):
        files[path] = (json.dumps(obj, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')

    def put_fixture(name, ext, data, docs, detect, found):
        base = 'toypacket/files/' + name
        plain, lossless, secrets = docs
        files[base + ext] = data
        put_json(base + '.plain.json', plain)
        put_json(base + '.lossless.json', lossless)
        put_json(base + '.secrets.json', secrets)
        put_json(base + '.detect.json', detect)
        put_json(base + '.findings.json', found)

    images = fixture_images()
    data = {}
    for name, im in images.items():
        data[name] = image_bytes(im)
        found = []
        if im['model'] == 'TP1C':
            found.append(finding('unverified-model', 'model_status', 4, 'tp_image', 'model code is not verified'))
        put_fixture(name, '.tpimg', data[name], image_doc(im, data[name], 'tp_image'),
                    detect_doc(data[name], 'tp_image', im['model']), findings_doc(name, 'tp_image', name, 'none', found))
    conts = {
        'container_a': ('image_a_basic', 1, None),
        'container_b': ('image_b_wide', 2, None),
        'container_noncanonical': ('image_c_narrow', 2, 'literal'),
        'container_d': ('image_d_lists', 1, None),
    }
    cdata = {}
    for name, (img, version, mode) in conts.items():
        im, raw = images[img], data[img]
        stream = literal_only(raw) if mode else compress(raw)
        assert (stream != compress(raw)) == bool(mode) and decompress(stream) == raw
        cdata[name] = container_bytes(raw, version, stream)
        head = {'magic': 'TPKC', 'version': version}
        put_fixture(name, '.tpc', cdata[name],
                    image_doc(im, cdata[name], 'tp_container', head, stream.hex() if mode else None),
                    detect_doc(cdata[name], 'tp_container', None),
                    findings_doc(name, 'tp_container', name, 'none', []))

    sealed = {'sealed_a': ('image_a_basic', 0x1234, 1), 'sealed_b': ('image_b_wide', 0x00FF, 0)}
    for name, (img, unit, mode) in sealed.items():
        im, raw = images[img], data[img]
        blob = sealed_bytes(raw, unit, mode)
        assert blob[7] == sum(blob[:7]) % 256
        head = {'magic': 'TPKS', 'unit': unit, 'mode': mode}
        put_fixture(name, '.tps', blob, image_doc(im, blob, 'tp_sealed', head),
                    detect_doc(blob, 'tp_sealed', None), findings_doc(name, 'tp_sealed', name, 'none', []))

    # the named files (F34): a member's group is a reference by name; two groups of one file share a name
    for name, (model, pin, groups, members) in NAMED_FIXTURES.items():
        blob = named_bytes(model, pin, groups, members)
        put_fixture(name, '.tpn', blob, named_docs(blob, model, pin, groups, members),
                    detect_doc(blob, 'tp_named', model), findings_doc(name, 'tp_named', name, 'none', []))

    # the masked files (F37): keyed masking with a fixed seed per fixture
    for name, args in MASKED_FIXTURES.items():
        blob = masked_bytes(*args)
        put_fixture(name, '.tpk', blob, masked_docs(blob, *args),
                    detect_doc(blob, 'tp_masked', args[0]), findings_doc(name, 'tp_masked', name, 'none', []))

    # the dual files (ADR 0057): prefixed and grouped settings, a list whose record a second region stores too
    for name, args in DUAL_FIXTURES.items():
        blob = dual_bytes(*args)
        put_fixture(name, '.tpd', blob, dual_docs(blob, *args), detect_doc(blob, 'tp_dual', args[0]),
                    findings_doc(name, 'tp_dual', name, 'none', []))
    files.update(dual_cases())

    # the numbered files (ADR 0059): the format gives each entry its number
    for name, args in NUMBERED_FIXTURES.items():
        blob = numbered_bytes(*args)
        put_fixture(name, '.tpq', blob, numbered_docs(blob, *args), detect_doc(blob, 'tp_numbered', args[0]),
                    findings_doc(name, 'tp_numbered', name, 'none', []))
        # the file has no secret, so it has no secrets document (a shell writes none for it)
        del files['toypacket/files/%s.secrets.json' % name]
    files.update(numbered_cases())

    # ---- check mutants
    def mutant(case, ext, fmt, base, blob, mutation, found):
        files['toypacket/check/' + case + ext] = blob
        put_json('toypacket/check/' + case + '.findings.json', findings_doc(case, fmt, base, mutation, found))

    a = data['image_a_basic']
    n = len(a)
    mutant('truncated', '.tpimg', 'tp_image', 'image_a_basic', a[:-10], 'the last 10 bytes are cut off',
           [finding('structure', 'size', n - 10, 'tp_image', 'missing bytes')])
    mutant('trailing_bytes', '.tpimg', 'tp_image', 'image_a_basic', a + bytes(5), 'five bytes appended',
           [finding('structure', 'size', n, 'tp_image', 'trailing bytes')])
    # the third entry (settings) of the directory
    mutant('dir_overlap', '.tpimg', 'tp_image', 'image_a_basic', edit(a, entry_at(2) + 2, struct.pack('<H', HEAD + 3 * ENTRY + 4 * 16 + 2 * 20 - 4)),
           'the settings table starts 4 bytes early, inside the zones',
           [finding('tp-directory', 'tp_directory', entry_at(2) + 2, 'tp_image.directory', 'overlaps')])
    mutant('dir_outside', '.tpimg', 'tp_image', 'image_a_basic', edit(a, entry_at(2) + 2, struct.pack('<H', 0xF000)),
           'the settings table starts far behind the end of the image',
           [finding('tp-directory', 'tp_directory', entry_at(2) + 2, 'tp_image.directory', 'outside')])
    mutant('dir_unknown_table', '.tpimg', 'tp_image', 'image_a_basic', edit(a, entry_at(0), bytes([10])),
           'the first entry names the table id 10',
           [finding('tp-directory', 'tp_directory', entry_at(0), 'tp_image.directory', 'unknown table')])
    ch_at = HEAD + 3 * ENTRY
    st_at = ch_at + 4 * 16 + 2 * 20
    mutant('enum_out_of_range', '.tpimg', 'tp_image', 'image_a_basic', edit(a, ch_at + 16 + 12, bytes([5])),
           'the mode code of channel 1 is 5, outside the table',
           [finding('value', 'field_enum', ch_at + 16 + 12, 'tp_image.channels', 'mode code 5', 'channels.1.mode')])
    mutant('off_grid_dwell', '.tpimg', 'tp_image', 'image_a_basic', edit(a, ch_at + 16 + 14, struct.pack('<H', 7)),
           'the dwell of channel 1 is 70 ms, off the 20 ms grid',
           [finding('value', 'field_range', ch_at + 16 + 14, 'tp_image.channels', 'dwell 70 ms off grid', 'channels.1.dwell_ms')])
    mutant('range_out_of_bounds', '.tpimg', 'tp_image', 'image_a_basic', edit(a, st_at + 2, bytes([99])),
           'the volume is 99, above its range',
           [finding('value', 'field_range', st_at + 2, 'tp_image.settings', 'volume 99', 'settings.volume')])
    mutant('zero_region_nonzero', '.tpimg', 'tp_image', 'image_a_basic', edit(a, 25, b'\x7e'),
           'a non-zero byte in the reserved zero range of the header',
           [finding('unknown-bytes', 'zero_range_nonzero', 25, 'tp_image.header', 'non-zero byte')])
    mutant('unknown_firmware', '.tpimg', 'tp_image', 'image_a_basic', edit(a, 8, b'9.99'.ljust(8, b' ')),
           'the firmware string is 9.99',
           [finding('unknown-version', 'known_version', 8, 'tp_image.header', 'firmware 9.99 not known')])
    mutant('unknown_model', '.tpimg', 'tp_image', 'image_a_basic', edit(a, 4, b'TP9Z'), 'the model code is TP9Z',
           [finding('unknown-model', 'model_unknown', 4, 'tp_image', 'model code not listed')])
    c = cdata['container_a']
    bad = bytearray(c)
    bad[14] ^= 0xFF
    mutant('bad_checksum', '.tpc', 'tp_container', 'container_a', bytes(bad), 'the first byte of the checksum is flipped',
           [finding('tp-checksum', 'tp_checksum', 14, 'tp_container.header', 'sum differs')])
    mutant('container_version', '.tpc', 'tp_container', 'container_a', edit(c, 4, struct.pack('<H', 9)),
           'the container version is 9',
           [finding('unknown-version', 'known_version', 4, 'tp_container.header', 'version 9 not known')])
    broken = bytes([0xFF]) + compress(a)[1:]
    mutant('bad_stream', '.tpc', 'tp_container', 'container_a',
           container_bytes(a, 1, broken), 'the first control byte of the stream is 0xFF (checksum fixed)',
           [finding('structure', 'tp_container', 16, 'tp_container.body', 'bad control byte')])
    mutant('container_truncated', '.tpc', 'tp_container', 'container_a', c[:-3], 'the last 3 bytes are cut off',
           [finding('structure', 'tp_container', len(c) - 3, 'tp_container', 'body shorter than named')])
    mutant('container_image_zero_nonzero', '.tpc', 'tp_container', 'container_a',
           container_bytes(edit(a, 25, b'\x01'), 1),
           'a non-zero byte in the reserved range of the embedded image (offset inside the image)',
           [finding('unknown-bytes', 'zero_range_nonzero', 25, 'tp_image.header', 'non-zero byte')])
    mutant('bad_sealed_sum', '.tps', 'tp_sealed', 'sealed_a', sealed_bytes(a, 0x1234, 1, 1),
           'the stored 8-bit sum is one too high',
           [finding('structure', 'tp_sealed', 7, 'tp_sealed.header', 'sum differs')])
    files.update(edit_cases(images))
    files.update(api_edit_cases(images))
    for name, state in TAGGED_FIXTURES.items():
        im = tagged_image(*state)
        blob = image_bytes(im)
        put_fixture(name, '.tpimg', blob, image_doc(im, blob, 'tp_image'), detect_doc(blob, 'tp_image', 'TP1A'),
                    findings_doc(name, 'tp_image', name, 'none', []))
    files.update(tagged_edit_cases())
    files.update(tagged_api_cases())
    im = team_image(TEAM_MARKS, TEAMS)
    blob = image_bytes(im)
    put_fixture('image_d_teams', '.tpimg', blob, image_doc(im, blob, 'tp_image'), detect_doc(blob, 'tp_image', 'TP1A'),
                findings_doc('image_d_teams', 'tp_image', 'image_d_teams', 'none', []))
    files.update(team_api_cases())
    files.update(ui_e2e_cases(images))
    files.update(lookup_cases('toypacket', {
        'admitted': 'a5000850037a0000a000001a', 'denied': 'a5000e50017aeb0000000674702d70773198',
        'opt_in': 'a5000853017a0002ea000067', 'not_admitted': 'c9'}, 'ident'))
    files.update(port_cases('toypacket'))
    files.update(radio_files())
    files.update(driver_files())
    files.update(live_files())
    files.update(restore_files())
    files.update(leave_files())
    files.update(unlock_files())
    files.update(identify_files())
    files.update(request_write_files())
    files.update(padded_write_files())
    files.update(operator_value_files())
    files.update(diagnostic_files())
    files.update(record_files())
    files.update(files_files())
    files.update(ble_files())
    files.update(ble_driver_files())
    files.update(device_info_files())
    files.update(schema_cases('toypacket', files))
    return files


# ---------------------------------------------------------------------------------------------- schema cases

SCHEMA_CASE_VERSION = '1.0.0'

# Per pack: the fixture export each mutation starts from, the places it changes and the (path, keyword) it must give.
# The expectations follow from the mutation and the JSON Schema keywords alone (ADR 0033 WP6), not from the code under test.
SCHEMA_PLANS = {
    'toyclone': {
        'format': 'tc_image', 'base': 'image_a_basic',
        'scalar': ('settings', 'squelch'), 'enum': ('channels', 0, 'tone'), 'secret': ('settings', 'lock_code'),
        'list': ('settings', 'scan_list'), 'list_item': 0, 'list_max': 8,
    },
    'toypacket': {
        'format': 'tp_image', 'base': 'image_a_basic',
        'scalar': ('settings', 'volume'), 'enum': ('settings', 'language'), 'secret': ('settings', 'pin'),
        'list': None,
        # the image's records have run-time sizes, so no key of theirs is required: a missing key is shown on the named file
        'missing': ('named_a', 'tp_named', ('groups', 0, 'index')),
    },
}


def _walk(doc, path):
    for k in path:
        doc = doc[k]
    return doc


def _pointer(path):
    return ''.join('/%s' % str(k).replace('~', '~0').replace('/', '~1') for k in path)


def schema_cases(pack, files):
    """-> {relative path: bytes} of conformance/<pack>/schema/: invalid exports, each one fixture export with one known
    mutation, and the (path, keyword) violations that the mutation must give. `files` holds the generated files of the pack."""
    import copy
    plan = SCHEMA_PLANS[pack]

    def load(name):
        return json.loads(files['%s/files/%s.plain.json' % (pack, name)].decode('utf-8'))

    out = {}

    def case(name, text, mutate, violations, mutated, base=None, fmt=None, lossless=False):
        doc = copy.deepcopy(load(base or plan['base']))
        mutate(doc)
        d = {'name': name, 'description': text, 'format': fmt or plan['format'], 'lossless': lossless, 'document': doc,
             'mutated': mutated, 'violations': [{'path': p, 'keyword': k} for p, k in violations],
             'schema_version': SCHEMA_CASE_VERSION}
        out['%s/schema/%s.json' % (pack, name)] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False)
                                                   + '\n').encode('utf-8')

    sc, en, sec = plan['scalar'], plan['enum'], plan['secret']

    def put(path, value):
        def f(doc):
            _walk(doc, path[:-1])[path[-1]] = value
        return f

    case('wrong_type', 'A number field holds text.', put(sc, 'mutated-text-1'), [(_pointer(sc), 'type')], 'mutated-text-1')
    case('enum_outside_list', 'An enum field holds a name that is not in the list and no number.',
         put(en, 'mutated-name-2'), [(_pointer(en), 'anyOf')], 'mutated-name-2')
    case('number_outside_range', 'A number field holds a value above its range.', put(sc, 987654),
         [(_pointer(sc), 'maximum')], '987654')

    miss_base, miss_fmt, miss = plan.get('missing', (None, None, sc))

    def drop(doc):
        del _walk(doc, miss[:-1])[miss[-1]]
    case('missing_required_key', 'A required key is missing.', drop, [(_pointer(miss[:-1]), 'required')], '',
         base=miss_base, fmt=miss_fmt)

    def extra(doc):
        _walk(doc, sc[:-1])['extra_key'] = 'mutated-value-4'
    case('unknown_property', 'A key that the dictionaries do not describe.', extra,
         [(_pointer(sc[:-1] + ('extra_key',)), 'additionalProperties')], 'mutated-value-4')

    if plan['list']:
        lst = plan['list']

        def many(doc):
            _walk(doc, lst[:-1])[lst[-1]] = [plan['list_item']] * (plan['list_max'] + 1)
        case('too_many_entries', 'A counted array holds one entry more than the field has room for.', many,
             [(_pointer(lst), 'maxItems')], str(plan['list_max'] + 1) + ' entries')
    else:
        def many(doc):
            doc['groups'].append(copy.deepcopy(doc['groups'][0]))
            doc['groups'][-1]['index'] = len(doc['groups']) - 1
        case('too_many_entries', 'A counted array holds one entry more than the region has room for.', many,
             [('/groups', 'maxItems')], 'a fifth group', base='named_a', fmt='tp_named')

    def lossless_key(doc):
        doc['unknown_hex'] = 'mutated-value-5'
    case('lossless_key_in_plain', 'A key that only a lossless export adds, in a plain document.', lossless_key,
         [('/unknown_hex', 'additionalProperties')], 'mutated-value-5')
    case('secret_wrong_form', 'A secret field holds a value that is neither the marker nor of the field form.',
         put(sec, 'mutated-secret-3'), [(_pointer(sec), 'anyOf')], 'mutated-secret-3')
    return out


# ---------------------------------------------------------------------------------------------- the radio side

SYNC, SEL = 0xA5, 0x7A
ENTER, LEAVE, IDENT, READ, RENTRY, ANNOUNCE, WRITE, CLOCK = 0x5001, 0x5002, 0x5003, 0x5101, 0x5102, 0x5201, 0x5202, 0x5301
REQUEST = 0x5203       # the radio's request for a slice of the image (request-driven write, schema 0.3.15)
LIVE_GET, LIVE_SET = 0x5601, 0x5602   # made up: one live item per frame, the item's command as data
STAMP = 0x5203         # the host's stamp frame of a stamped write (schema 0.3.27, P52): the address field holds the unit number
PROGRAMMING, MAINTENANCE, NORMAL, UNSAFE_LEAVE = 0x50, 0x4D, 0x00, 0xEE
PASSWORD = b'tp-pw1'
IMAGE_SIZE, BLOCK = 172, 64
STEP_TIMEOUT = {'enter': 500, 'ident': 500, 'read_block': 800, 'read_entry': 800, 'announce': 800,
                'write_block': 800, 'leave': 1500, 'read_block_sized': 800}
# the padded answer framing of the sized read (schema 0.3.6): the radio is idle this long before a frame is released
PAD_IDLE_MS, PAD_MAX = 20, 16
SIZE_AT = 18            # the total-size field of the image header: 4 bytes, little endian
SIZE_MIN, SIZE_MAX = 64, 172
PROTO_SCHEMA_VERSION = '1.0.0'


def fixed_padded_framing():
    """The made-up fixed padded answer framing (schema 0.3.18, P38), read from the dictionary of the pack: the one place
    that holds its constants."""
    proto = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    framing = {f['key']: f for f in proto['framings']}['packet_answer_fixed_padded']
    assert framing['kind'] == 'fixed_padded' and framing['checksum'] == {'kind': 'sum8', 'start': 0,
                                                                           'coverage': 'padded'}
    assert (framing['length_offset'], framing['length_width'], framing['byte_order'], framing['adjust']) == (
        1, 2, 'be', 3)
    return framing


FIXED = fixed_padded_framing()
FIXED_SIZE, FIXED_PAD = FIXED['size'], bytes.fromhex(FIXED['pad_byte'])


def seal(payload):
    f = bytes([SYNC]) + struct.pack('>H', len(payload)) + bytes(payload)
    return f + bytes([sum(f) & 0xFF])


def message(cmd, mode, address=0, length=0, data=b'', selector=SEL):
    return seal(struct.pack('>HBBHH', cmd, selector, mode, address, length) + data)


def entry_request(table, entry):
    return seal(struct.pack('>HBBBH', RENTRY, SEL, NORMAL, table, entry))


def announce_request(transfer, image):
    return seal(struct.pack('>HBBII', ANNOUNCE, SEL, NORMAL, transfer, image))


def answer(cmd, body=b'', status=0x00):
    return seal(struct.pack('>HBB', cmd | 0x8000, SEL, status) + body)


def enter_request():
    return message(ENTER, PROGRAMMING, 0, len(PASSWORD), PASSWORD)


def stream_blocks(stream):
    return [(a, stream[a:a + BLOCK]) for a in range(0, len(stream), BLOCK)]


def radio_images():
    """(normal, edited, maintenance, maintenance edited): 172 bytes each, from the facts of the image."""
    images = fixture_images()
    normal = image_bytes(images['image_a_basic'])
    edited = image_bytes(images['image_a_edit'])
    assert len(normal) == len(edited) == IMAGE_SIZE
    maint = edit(normal, 4, b'TPMT')
    maint_edited = edit(edited, 4, b'TPMT')
    return normal, edited, maint, maint_edited


class Recorder:
    """The event list of one sequence; the clock is the recorder's (milliseconds)."""

    def __init__(self):
        self.events, self.now = [], 0

    def send(self, frame):
        self.events.append({'send': bytes(frame).hex()})

    def recv(self, data):
        self.now += 5
        self.events.append({'recv': bytes(data).hex(), 'at': self.now})

    def idle(self):
        """The line stays quiet for the idle gap of a padded answer (no event: the clock moves on)."""
        self.now += PAD_IDLE_MS

    def tick(self, at):
        self.now = at
        self.events.append({'tick': at})

    def disconnect(self):
        self.events.append({'disconnect': True})


def ident_answer(image, maintenance=False):
    return answer(IDENT, bytes([0x7E if maintenance else 0x01]) + image[4:16])


def head_events(rec, image, maintenance=False):
    rec.send(enter_request())
    rec.recv(answer(ENTER))
    rec.send(message(IDENT, NORMAL))
    rec.recv(ident_answer(image, maintenance))


def read_events(rec, image, upto=None):
    """enter, ident, the read blocks; stops after the request of the block with index `upto`."""
    head_events(rec, image)
    for i, a in enumerate(range(0, IMAGE_SIZE, BLOCK)):
        n = min(BLOCK, IMAGE_SIZE - a)
        rec.send(message(READ, NORMAL, a, n))
        if i == upto:
            return a
        rec.recv(answer(READ, struct.pack('>HH', a, n) + image[a:a + n]))
    return None


def sized_events(rec, image, total, pads):
    """enter, ident, then the blocks of a sized read of `total` bytes whose header says `total`. Every answer is
    padded as `pads` says, round-robin: None (no padding), ('with', bytes) (the padding follows the answer in the same
    receive) or ('after', bytes) (the padding is a receive of its own). The line idles after every answer."""
    head_events(rec, image)
    for i, a in enumerate(range(0, total, BLOCK)):
        n = min(BLOCK, total - a)
        rec.send(message(READ, NORMAL, a, n))
        frame = answer(READ, struct.pack('>HH', a, n) + image[a:a + n])
        pad = pads[i % len(pads)]
        if pad is None:
            rec.recv(frame)
        elif pad[0] == 'with':
            assert len(pad[1]) <= PAD_MAX
            rec.recv(frame + pad[1])
        else:
            assert len(pad[1]) <= PAD_MAX
            rec.recv(frame)
            rec.recv(pad[1])
        rec.idle()


def fixed_frame(packet, coverage, wrong=False):
    """The fixed padded frame of the answer packet `packet` (its own checksum is replaced by the frame's): the valid
    bytes, padding of the pad byte up to the last byte, and a sum8 that covers the padding ('padded') or only the valid
    bytes ('unpadded'). `wrong`: a checksum that verifies under neither coverage."""
    valid = bytes(packet[:-1])
    assert len(valid) < FIXED_SIZE
    body = valid + FIXED_PAD * (FIXED_SIZE - 1 - len(valid))
    sums = {'padded': sum(body) & 0xFF, 'unpadded': sum(valid) & 0xFF}
    if wrong:
        return body + bytes([next(b for b in range(256) if b not in sums.values())])
    return body + bytes([sums[coverage]])


def fixed_events(rec, image, coverages):
    """enter, ident, then every block of the image read in the fixed padded framing; the answer of block i is framed
    with the checksum `coverages[i]` ('padded', 'unpadded' or 'neither'). Stops after the first 'neither' answer."""
    head_events(rec, image)
    for i, a in enumerate(range(0, IMAGE_SIZE, BLOCK)):
        n = min(BLOCK, IMAGE_SIZE - a)
        rec.send(message(READ, NORMAL, a, n))
        packet = answer(READ, struct.pack('>HH', a, n) + image[a:a + n])
        c = coverages[i]
        rec.recv(fixed_frame(packet, c, wrong=c == 'neither'))
        if c == 'neither':
            return a
    return None


def seq(name, description, machine, inputs, rec, outcome):
    return {'name': name, 'description': description, 'machine': machine, 'inputs': inputs, 'events': rec.events,
            'outcome': outcome, 'schema_version': PROTO_SCHEMA_VERSION}


def failed(reason, step, address=None, key=None):
    return {'failed': {'reason': reason, 'step': step, 'address': address, 'key': key}}


def radio_sequences(normal, edited, maint, maint_edited):
    out = {}
    f_normal, f_edit = 'proto/radio_normal.tpimg', 'proto/radio_edit.tpimg'
    f_maint, f_maint_edit = 'proto/radio_maint.tpimg', 'proto/radio_maint_edit.tpimg'

    rec = Recorder()
    read_events(rec, normal)
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    out['read_image'] = seq('read_image', 'Read of the whole image: enter, ident, every block, leave.', 'read_image',
                            {'radio_holds': f_normal}, rec, {'done': {'image': f_normal}})

    rec = Recorder()
    head_events(rec, normal)
    wanted = [(1, 0), (1, 3), (2, 1), (3, 0)]
    values = []
    for table, entry in wanted:
        directory = {1: (56, 16), 2: (120, 20), 3: (160, 12)}[table]
        at = directory[0] + entry * directory[1]
        record = normal[at:at + directory[1]]
        rec.send(entry_request(table, entry))
        rec.recv(answer(RENTRY, bytes([table]) + struct.pack('>H', entry) + bytes([len(record)]) + record))
        values.append(['%d/%d' % (table, entry), record.hex()])
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    out['read_entries'] = seq('read_entries', 'Read of four table records by table id and entry id.', 'read_entries',
                              {'radio_holds': f_normal, 'entries': [list(w) for w in wanted]}, rec,
                              {'done': {'values': values}})

    rec = Recorder()
    head_events(rec, normal)
    for a in range(0, IMAGE_SIZE, BLOCK):
        n = min(BLOCK, IMAGE_SIZE - a)
        rec.send(message(READ, NORMAL, a, n))
        rec.recv(answer(READ, struct.pack('>HH', a, n) + normal[a:a + n]))
    stream = compress(edited)
    rec.send(announce_request(len(stream), len(edited)))
    rec.recv(answer(ANNOUNCE))
    for a, chunk in stream_blocks(stream):
        rec.send(message(WRITE, NORMAL, a, len(chunk), chunk))
        rec.recv(answer(WRITE, struct.pack('>HH', a, len(chunk))))
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    out['write_image'] = seq('write_image', 'Write of radio_edit to a radio that holds radio_normal: enter, ident, '
                             'backup read, announce, the compressed stream in blocks, leave.', 'write_image',
                             {'image': f_edit, 'radio_holds': f_normal}, rec,
                             {'save_backup': f_normal, 'done': {'completed': True}})

    # the sized read: the total size comes from the header (offset 18, 4 bytes, little endian); the block answers
    # carry made-up padding of varying length
    pads = [None, ('with', bytes([0xA5, 0x00, 0x7A, 0xFF, 0x01])), ('after', bytes([0x00, 0x00, 0x41]))]
    rec = Recorder()
    sized_events(rec, normal, IMAGE_SIZE, pads)
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    out['read_sized'] = seq('read_sized', 'Sized read: the header declares 172 bytes; the first answer has no padding, '
                            'the second carries padding in the same receive, the third a padding receive of its own.',
                            'read_sized', {'radio_holds': f_normal}, rec, {'done': {'image': f_normal}})
    for name, size, text in (('read_sized_over', 4096, 'above the maximum'), ('read_sized_under', 63, 'below the minimum')):
        bad = edit(normal, SIZE_AT, struct.pack('<I', size))
        rec = Recorder()
        head_events(rec, bad)
        rec.send(message(READ, NORMAL, 0, BLOCK))
        rec.recv(answer(READ, struct.pack('>HH', 0, BLOCK) + bad[:BLOCK]))
        rec.idle()
        out[name] = seq(name, 'Sized read whose first block declares %d bytes, %s: the run fails at the first block, '
                        'nothing more is sent.' % (size, text), 'read_sized', {}, rec,
                        failed('image-size', 'read_block_sized', 0))

    # the fixed padded read (schema 0.3.18): every block answer is a frame of the fixed size; the radio sums the padding
    # in one answer and only the valid bytes in the next, so each answer verifies under one coverage only
    coverages = ['padded', 'unpadded', 'padded']
    rec = Recorder()
    fixed_events(rec, normal, coverages)
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    out['read_fixed'] = seq('read_fixed', 'Fixed padded read: every block answer has the fixed size of %d bytes; the '
                            'checksum of the first and the third covers the padding, that of the second only the valid '
                            'bytes.' % FIXED_SIZE, 'read_fixed', {'radio_holds': f_normal}, rec,
                            {'done': {'image': f_normal}})
    rec = Recorder()
    bad_at = fixed_events(rec, normal, ['padded', 'neither'])
    out['error_fixed_checksum'] = seq('error_fixed_checksum', 'Fixed padded read: the answer at %d verifies under '
                                      'neither coverage, the run fails with checksum.' % bad_at, 'read_fixed',
                                      {'radio_holds': f_normal}, rec,
                                      failed('checksum', 'read_block_fixed', bad_at))

    rec = Recorder()
    head_events(rec, maint, maintenance=True)
    out['maintenance_read'] = seq('maintenance_read', 'A radio with the maintenance identity: the read stops at the '
                                  'ident.', 'read_image', {'radio_holds': f_maint}, rec,
                                  failed('unexpected-answer', 'ident'))
    rec = Recorder()
    head_events(rec, maint, maintenance=True)
    out['maintenance_write'] = seq('maintenance_write', 'A radio with the maintenance identity: the write stops at '
                                   'the ident, nothing after the ident frame is sent.', 'write_image',
                                   {'image': f_maint_edit, 'radio_holds': f_maint}, rec,
                                   failed('unexpected-answer', 'ident'))

    rec = Recorder()
    rec.send(enter_request())
    rec.recv(answer(ENTER, status=0x15))
    out['error_password'] = seq('error_password', 'The radio refuses the password.', 'read_image', {}, rec,
                                failed('nak', 'enter'))
    a1 = BLOCK
    good = answer(READ, struct.pack('>HH', a1, BLOCK) + normal[a1:a1 + BLOCK])
    rec = Recorder()
    read_events(rec, normal, upto=1)
    rec.tick(rec.now + STEP_TIMEOUT['read_block'] + 1)
    out['error_timeout'] = seq('error_timeout', 'No answer to the block read at 64.', 'read_image', {}, rec,
                               failed('timeout', 'read_block', a1))
    rec = Recorder()
    read_events(rec, normal, upto=1)
    rec.recv(good[:len(good) // 2])
    rec.tick(rec.now + STEP_TIMEOUT['read_block'] + 1)
    out['error_short_answer'] = seq('error_short_answer', 'Half of the answer at 64, then silence.', 'read_image', {},
                                    rec, failed('short-answer', 'read_block', a1))
    rec = Recorder()
    read_events(rec, normal, upto=1)
    rec.recv(good[:-1] + bytes([good[-1] ^ 0xFF]))
    out['error_checksum'] = seq('error_checksum', 'A wrong checksum in the answer at 64.', 'read_image', {}, rec,
                                failed('checksum', 'read_block', a1))
    rec = Recorder()
    read_events(rec, normal, upto=1)
    rec.recv(answer(READ, status=0x15))
    out['error_nak'] = seq('error_nak', 'The radio refuses the block read at 64.', 'read_image', {}, rec,
                           failed('nak', 'read_block', a1))
    rec = Recorder()
    read_events(rec, normal, upto=1)
    rec.disconnect()
    out['error_disconnect'] = seq('error_disconnect', 'The radio is gone during the read at 64.', 'read_image', {},
                                  rec, failed('disconnected', 'read_block', a1))
    rec = Recorder()
    rec.send(enter_request())
    rec.recv(answer(ENTER, status=0x1B))
    out['error_password_request'] = seq(
        'error_password_request', 'The radio answers the enter with a made-up request for a password. The pack has no '
        'password mode: the machine ends at the enter step after one frame and sends no second enter or password '
        'frame.', 'read_image', {}, rec, failed('nak', 'enter', None, 'password-requested'))
    return out


# ---- the differential gate corpus (conformance/toypacket/gate/corpus.json, ADR 0012)

GATE_SEED = 0x7A11
GATE_CONFIGS = [
    {'name': 'read', 'path': 'read', 'opt_ins': [], 'target': None, 'bounds': {'image_length': IMAGE_SIZE}},
    {'name': 'read_opt_in', 'path': 'read', 'opt_ins': ['tp_clock'], 'target': None,
     'bounds': {'image_length': IMAGE_SIZE}},
    {'name': 'read_without_bound', 'path': 'read', 'opt_ins': [], 'target': None, 'bounds': {}},
    {'name': 'write', 'path': 'write', 'opt_ins': [], 'target': None,
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 174}},
    {'name': 'write_opt_in', 'path': 'write', 'opt_ins': ['tp_clock'], 'target': None,
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 174}},
    {'name': 'write_target', 'path': 'write', 'opt_ins': [], 'target': 'TP1C',
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 174}},
    {'name': 'write_narrow', 'path': 'write', 'opt_ins': [], 'target': 'TP1A',
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 100}},
    {'name': 'write_without_bound', 'path': 'write', 'opt_ins': [], 'target': None, 'bounds': {}},
    # the per-run secret marker (schema 0.3.33, P58): the credential entries decide as well; no secret is in a corpus
    {'name': 'read_secret', 'path': 'read', 'opt_ins': [], 'target': None, 'bounds': {'image_length': IMAGE_SIZE},
     'secret_marker': True},
    {'name': 'write_secret', 'path': 'write', 'opt_ins': [], 'target': None,
     'bounds': {'image_length': IMAGE_SIZE, 'transfer_length': 174}, 'secret_marker': True},
]
GATE_CLASSES = ('random', 'mutated', 'boundary', 'wrong_mode', 'broken_framing')


class Lcg:
    """A 64-bit linear congruential generator (Knuth's MMIX constants): the same numbers on every Python."""

    def __init__(self, seed):
        self.state = seed

    def next(self, n):
        self.state = (self.state * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (self.state >> 33) % n

    def pick(self, seq_):
        return seq_[self.next(len(seq_))]


def admitted_seeds():
    """Frames the machines send, and the clock set."""
    seeds = [enter_request(), message(IDENT, NORMAL), message(LEAVE, NORMAL), message(CLOCK, NORMAL, 600),
             entry_request(1, 3), entry_request(3, 0), announce_request(90, IMAGE_SIZE)]
    seeds += [live_get_request('gain'), live_get_request('tone'), live_set_request('gain', 12),
              live_set_request('tone', 5)]
    seeds += [message(READ, NORMAL, a, min(BLOCK, IMAGE_SIZE - a)) for a in range(0, IMAGE_SIZE, BLOCK)]
    seeds += [message(WRITE, NORMAL, a, 8, bytes(range(a, a + 8))) for a in (0, 64)]
    return seeds


def reseal(payload):
    return seal(bytes(payload))


def gate_frames():
    """(class, frame) pairs, in a fixed order."""
    rng = Lcg(GATE_SEED)
    out = []
    for _ in range(20):
        out.append(('random', bytes(rng.next(256) for _ in range(1 + rng.next(24)))))
    for _ in range(14):
        out.append(('random', reseal(bytes(rng.next(256) for _ in range(rng.next(20))))))
    seeds = admitted_seeds()
    for _ in range(40):
        f = bytearray(rng.pick(seeds))
        op = rng.next(3)
        at = rng.next(len(f))
        if op == 0:
            f[at] = (f[at] + 1 + rng.next(255)) & 0xFF
        elif op == 1:
            del f[at]
        else:
            f.insert(at, rng.next(256))
        out.append(('mutated', bytes(f)))
    for _ in range(40):
        payload = bytearray(rng.pick(seeds)[3:-1])
        payload[rng.next(len(payload))] = rng.next(256)
        out.append(('mutated', reseal(payload)))
    out += [('mutated', f) for f in seeds]
    # boundary: addresses and lengths at the image, stream and range edges, the id ranges, the length bounds
    for a, n in ((0, 1), (0, 64), (108, 64), (109, 64), (171, 1), (172, 1), (0, 0), (0, 65), (100, 72), (173, 0),
                 (0, 172), (1, 172)):
        out.append(('boundary', message(READ, NORMAL, a, n)))
    for a, n in ((0, 1), (110, 64), (111, 64), (36, 64), (37, 64), (192, 64), (193, 64), (0, 64), (0, 65),
                 (255, 1), (256, 1), (0, 0)):
        out.append(('boundary', message(WRITE, NORMAL, a, n, bytes(n))))
    out.append(('boundary', message(WRITE, NORMAL, 0, 4, bytes(3))))
    out.append(('boundary', message(WRITE, NORMAL, 0, 4, bytes(5))))
    for t, e in ((0, 0), (1, 0), (3, 255), (3, 256), (4, 0), (2, 65535), (1, 255)):
        out.append(('boundary', entry_request(t, e)))
    for tr, im in ((1, 1), (174, 172), (256, 172), (257, 172), (100, 173), (100, 0), (0, 100), (100, 172)):
        out.append(('boundary', announce_request(tr, im)))
    for minute in (0, 1439, 1440, 65535):
        out.append(('boundary', message(CLOCK, NORMAL, minute)))
    # the stamp frame (schema 0.3.27, P52): the unit number is admitted from 1 to 9999
    for unit in (0, 1, 1234, 9999, 10000, 65535):
        out.append(('boundary', message(STAMP, NORMAL, unit)))
    out.append(('boundary', message(ENTER, PROGRAMMING, 0, 24, bytes(24))))
    out.append(('boundary', message(ENTER, PROGRAMMING, 0, 25, bytes(25))))
    out.append(('boundary', message(ENTER, PROGRAMMING, 0, 0)))
    # live items: the data length bounds of a get (3) and of a set (4 or 5)
    for cmd in (LIVE_GET, LIVE_SET):
        for n in (0, 2, 3, 4, 5, 6):
            out.append(('boundary', message(cmd, NORMAL, 0, n, b'GN 150'[:n])))
        out.append(('wrong_mode', message(cmd, PROGRAMMING, 0, 4, b'GN 1')))
    # wrong mode or selector, inside the inner message
    for cmd in (ENTER, LEAVE, IDENT):
        for mode in (0x01, MAINTENANCE, UNSAFE_LEAVE, 0xFF):
            out.append(('wrong_mode', message(cmd, mode)))
    out.append(('wrong_mode', message(ENTER, MAINTENANCE, 0, len(PASSWORD), PASSWORD)))
    out.append(('wrong_mode', message(ENTER, NORMAL, 0, len(PASSWORD), PASSWORD)))
    for cmd in (READ, WRITE, CLOCK):
        for mode in (0x01, PROGRAMMING):
            out.append(('wrong_mode', message(cmd, mode, 0, 4, bytes(4) if cmd == WRITE else b'')))
    for cmd in (READ, IDENT, LEAVE, CLOCK):
        out.append(('wrong_mode', message(cmd, NORMAL, 0, 4, selector=0x7B)))
    for cmd in (0x0000, 0x5000, 0x5004, 0x5103, 0x5203, 0x5302, 0x8001, 0xD001, 0xFFFF):
        out.append(('wrong_mode', message(cmd, NORMAL)))
    # broken framing
    read = message(READ, NORMAL, 0, 16)
    write = message(WRITE, NORMAL, 0, 4, bytes(4))
    bad_len = bytearray(read)
    bad_len[2] += 1
    broken = [read[:-1] + bytes([read[-1] ^ 1]), read + b'\x00', read[:-1], read[1:], b'', bytes([SYNC]),
              bytes([0x5A]) + read[1:], bytes(bad_len), write[:-1] + bytes([write[-1] ^ 0xFF]), write[:-2] + write[-1:],
              seal(bytes(5)), seal(b''), seal(struct.pack('>HBB', READ, SEL, NORMAL)), read[:3] + read[3:6]]
    out += [('broken_framing', f) for f in broken]
    out += credential_frames()
    out += checksum_kind_frames()
    return out


CRED_UNLOCK_SYNC, CRED_RELOCK_SYNC, CRED_SETSECRET_SYNC = 0xB1, 0xB2, 0xB3


def sum8(body):
    """The frame with its sum8 checksum appended (layouts of the credential frames: checksum over all but the last)."""
    return bytes(body) + bytes([sum(body) & 0xFF])


def unlock_frame(phrase=b'ab  ', sync=CRED_UNLOCK_SYNC):
    return sum8(bytes([sync]) + phrase)


def relock_frame(sync=CRED_RELOCK_SYNC):
    return sum8(bytes([sync]))


def setsecret_frame(old=b'ab', new=b'cd', sync=CRED_SETSECRET_SYNC):
    pad = lambda t: bytes([len(t)]) + t.ljust(4, b' ')
    return sum8(bytes([sync]) + pad(old) + pad(new))


def credential_frames():
    """The credential frame class (P58): the unlock and re-lock frames, a wrong checksum, other layouts, and the
    made-up frame that sets the secret (no rule names it, so every gate refuses it)."""
    out = [('boundary', f) for f in (unlock_frame(), unlock_frame(b'wxyz'), unlock_frame(b'    '), relock_frame())]
    wrong = []
    for f in (unlock_frame(), relock_frame()):
        wrong += [f[:-1] + bytes([f[-1] ^ 1]), f[:-1] + bytes([f[-1] ^ 0xFF])]
    out += [('broken_framing', f) for f in wrong]
    other = [unlock_frame(sync=CRED_RELOCK_SYNC), unlock_frame(sync=0x00), relock_frame(sync=CRED_UNLOCK_SYNC),
             relock_frame(sync=0x00), unlock_frame()[:-1], unlock_frame() + b'\x00', sum8(bytes([CRED_UNLOCK_SYNC])),
             sum8(bytes([CRED_RELOCK_SYNC, 0x00]))]
    out += [('wrong_mode', f) for f in other]
    out += [('wrong_mode', f) for f in (setsecret_frame(), setsecret_frame(b'', b'ab'), setsecret_frame(b'abcd', b'wxyz'),
                                        setsecret_frame(sync=CRED_UNLOCK_SYNC), setsecret_frame(sync=CRED_RELOCK_SYNC),
                                        setsecret_frame()[:-1])]
    return out


CK_BE_SYNC, CK_LE_SYNC, CK_INV_SYNC, CK_INV_CONSTANT = 0xC1, 0xC2, 0xC3, 90


def ones16_bytes(span, order):
    """The two checksum bytes of a ones16 span: the 16-bit words in `order`, an odd span ends with one zero byte, the
    carries are folded, the sum is inverted. Written on its own: it shares nothing with the reference twin."""
    data = bytes(span) + (b'\x00' if len(span) % 2 else b'')
    total = sum(int.from_bytes(data[i:i + 2], order) for i in range(0, len(data), 2))
    while total > 0xFFFF:
        total = (total & 0xFFFF) + (total >> 16)
    return (~total & 0xFFFF).to_bytes(2, order)


def ones16_frame(sync, order, body):
    span = bytes([sync]) + bytes(body)
    return span + ones16_bytes(span, 'big' if order == 'be' else 'little')


def inv_sum8_plus_frame(body, sync=CK_INV_SYNC):
    span = bytes([sync]) + bytes(body)
    return span + bytes([((255 - sum(span)) + CK_INV_CONSTANT) & 0xFF])


def checksum_kind_frames():
    """The frames of the two checksum kinds of schema 1.2.0 (issue 473): good frames with spans of odd and of even
    length in both byte orders, frames with one wrong checksum byte, one changed span byte or the checksum in the
    other byte order, the kinds mixed up, and frames too short for the span or the checksum."""
    out = []
    bodies = [b'\x07', b'\x07\x09', b'\xff\xff\xff', b'\x00\x00\x00\x00', b'\xff\xff\xff\xff\x01', b'\x80\x80']
    for sync, order in ((CK_BE_SYNC, 'be'), (CK_LE_SYNC, 'le')):
        for body in bodies:
            good = ones16_frame(sync, order, body)
            out.append(('boundary', good))
            # one wrong checksum byte, each of the two
            out.append(('broken_framing', good[:-1] + bytes([good[-1] ^ 1])))
            out.append(('broken_framing', good[:-2] + bytes([good[-2] ^ 0x80]) + good[-1:]))
            # one changed span byte
            out.append(('broken_framing', good[:2] + bytes([good[2] ^ 1]) + good[3:]))
            # the checksum in the other byte order (the same bytes under the other layout and the swapped bytes)
            if good[-1] != good[-2]:
                out.append(('broken_framing', good[:-2] + good[-1:] + good[-2:-1]))
        # too short: a frame without the span, or without both checksum bytes
        good = ones16_frame(sync, order, b'\x07')
        out += [('boundary', good[:-1]), ('boundary', good[:2]), ('boundary', good[:1]), ('boundary', good[:3])]
        # the other sync: the same bytes under the other layout's sync byte
        out.append(('wrong_mode', ones16_frame(sync ^ 0x03, order, b'\x07')))
    # a ones16 frame of the other order, and an inv_sum8_plus frame under a ones16 sync
    out.append(('wrong_mode', bytes([CK_LE_SYNC]) + ones16_frame(CK_BE_SYNC, 'be', b'\x07')[1:]))
    for body in (b'\x07', b'\x07\x09', b'\x00', b'\xff\xff\xff', b'\x01\x02\x03\x04'):
        good = inv_sum8_plus_frame(body)
        out.append(('boundary', good))
        out.append(('broken_framing', good[:-1] + bytes([good[-1] ^ 1])))
        out.append(('broken_framing', good[:-1] + bytes([(sum(good[:-1])) & 0xFF])))  # the plain sum8 byte
        out.append(('broken_framing', good[:-1] + bytes([(~(sum(good[:-1]) + CK_INV_CONSTANT)) & 0xFF])))
        out.append(('broken_framing', good[:1] + bytes([good[1] ^ 1]) + good[2:]))
    out += [('boundary', inv_sum8_plus_frame(b'')), ('boundary', inv_sum8_plus_frame(b'\x07')[:-1]),
            ('wrong_mode', inv_sum8_plus_frame(b'\x07', sync=0xC4)), ('boundary', b'')]
    return out


def gate_corpus():
    proto = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    gates = [(c['name'], protocol_gate.Gate(proto, c['path'], c['opt_ins'], c['target'], c['bounds'],
                                            c.get('secret_marker', False)))
             for c in GATE_CONFIGS]
    cases = []
    for cls, frame in gate_frames():
        for name, gate in gates:
            cases.append({'class': cls, 'config': name, 'frame': frame.hex(), 'twin': gate.check(frame)})
    return {
        'comment': 'Differential gate corpus of the made-up toypacket protocol (ADR 0012). Made by '
                   'tools/make_fixtures.py with a fixed seed; the decisions are those of the reference twin '
                   'tools/protocol_gate.py, which implements no refinement. The toypacket gate registers none, so '
                   'the Rust gate must decide exactly the same.',
        'protocol': 'packs/toypacket/spec/protocol.json',
        'seed': GATE_SEED,
        'classes': list(GATE_CLASSES),
        'configs': GATE_CONFIGS,
        'cases': cases,
    }


def radio_files():
    """The images, the recorded sequences and the gate corpus of the radio side."""
    files = {}
    normal, edited, maint, maint_edited = radio_images()
    for name, blob in (('radio_normal', normal), ('radio_edit', edited), ('radio_maint', maint),
                       ('radio_maint_edit', maint_edited), ('radio_normal_b', edit(normal, 4, GEN_MODEL.encode('ascii'))),
                       ('radio_edit_b', edit(edited, 4, GEN_MODEL.encode('ascii')))):
        files['toypacket/proto/%s.tpimg' % name] = blob
    for name, doc in radio_sequences(normal, edited, maint, maint_edited).items():
        files['toypacket/proto/%s.json' % name] = (json.dumps(doc, indent=1, sort_keys=True) + '\n').encode('utf-8')
    files['toypacket/gate/corpus.json'] = (json.dumps(gate_corpus(), indent=1, sort_keys=True) + '\n').encode('utf-8')
    return files


# ---- driver transcripts (conformance/toypacket/driver/<scenario>/NN-<session>.json, SPEC R10)
# One directory per scenario, one transcript per link the driver opens, numbered in the order of the opens: the backup
# read (read path), the write session (write path: enter, ident, its own backup read, announce, the stream blocks,
# leave), failed reopen attempts (a transcript that is only a disconnect), the read-back (read path). Each transcript
# also names the image the driver writes and the result the scenario ends with ("ok" or an error code). A packet
# transport has no line settings, so there is no `control` event.
DRIVER_CORRUPT_AT = HEAD + 3 * ENTRY + 16 + 1   # a byte of the freq of channel 1; the pack has no volatile range
DRIVER_FIRMWARE = '1.00'                        # not the firmware of radio_normal ('1.01')


# the made-up read-back declarations of toypacket (packs/toypacket/spec/protocol.json, readback, schema 0.3.13)
RB_MASK_AT, RB_MASK = 100, (0x0F, 0x80)        # tp_status_bits: two bytes
RB_STAMP_AT, RB_STAMP_SIZE = 120, 4            # tp_commit_stamp: rewritten at commit
RB_SPARE_AT, RB_SPARE_SIZE = 124, 2            # tp_commit_spare: declared, never rewritten
RB_OUTSIDE_RANGE_AT = 126                      # the byte just after the last declared range
GEN_HOST_AT = 128                              # tp_gen_host_name (schema 0.3.14)


def rb_tolerance(mask, stamp, spare=0):
    """The tolerance list of a written report: masks first, then the rewritten ranges, in declaration order."""
    return [{'kind': 'mask', 'key': 'tp_status_bits', 'offset': RB_MASK_AT, 'size': len(RB_MASK), 'count': mask},
            {'kind': 'commit-rewritten', 'key': 'tp_commit_stamp', 'offset': RB_STAMP_AT, 'size': RB_STAMP_SIZE,
             'count': stamp},
            {'kind': 'commit-rewritten', 'key': 'tp_commit_spare', 'offset': RB_SPARE_AT, 'size': RB_SPARE_SIZE,
             'count': spare}]


def leave_events(rec, how='answered'):
    """The leave frame the driver sends once after a session that entered the mode ended by an error or an interrupt
    (ADR 0033, WP14): `answered` (the radio's answer follows) or `unanswered` (the leave step's timeout passes)."""
    rec.send(message(LEAVE, NORMAL))
    if how == 'answered':
        rec.recv(answer(LEAVE))
    else:
        rec.tick(rec.now + STEP_TIMEOUT['leave'] + 1)


def d_read(image, maintenance=False):
    """The backup or read-back session: enter, ident, the read blocks, leave (or only enter and ident)."""
    rec = Recorder()
    if maintenance:
        # the machine stops at the ident; the mode was entered, so the driver sends the one leave frame (ADR 0033, WP14)
        head_events(rec, image, maintenance=True)
        leave_events(rec)
        return rec
    read_events(rec, image)
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


# ---- the generated values of toypacket (packs/toypacket/spec/protocol.json, generated, schema 0.3.14, P33)
# An independent twin of the encoding of rigpack-proto: the fixed sources of dry runs, replays and tests, the made-up
# declarations read from the dictionary, the overlay, the counts and the redaction of host values.
FIXED_RANDOM = 0x0123456789ABCDEF
FIXED_CLOCK = 1700000000
FIXED_LOCAL = (2023, 11, 14, 22, 13, 20)
FIXED_HOST = b'fixed-host'
FIXED_ADAPTER = bytes([0x02, 0x00, 0x5E, 0x00, 0x00, 0x01])
PLACEHOLDER = 0x2A
GEN_MODEL = 'TP1B'
MASK64 = (1 << 64) - 1


def splitmix(state):
    state = (state + 0x9E3779B97F4A7C15) & MASK64
    z = state
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK64
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK64
    return state, z ^ (z >> 31)


def bcd(n):
    return ((n // 10 % 10) << 4) | (n % 10)


def generated_decls():
    doc = json.loads((ROOT / 'packs/toypacket/spec/protocol.json').read_text(encoding='utf-8'))
    return [g for g in doc['generated'] if GEN_MODEL in g['models']]


def gen_value(g):
    kind, size = g['kind'], g['size']
    if kind == 'random':
        state = FIXED_RANDOM
        for b in g['key'].encode('ascii'):
            state = (((state << 5) | (state >> 59)) & MASK64) ^ b
        out = bytearray()
        while len(out) < size:
            state, word = splitmix(state)
            out += word.to_bytes(8, 'little')
        return bytes(out[:size])
    if kind == 'clock':
        order = 'little' if g['encoding'].endswith('le') else 'big'
        return FIXED_CLOCK.to_bytes(size, order)
    if kind == 'local_time':
        y, mo, d, h, mi, s = FIXED_LOCAL
        return bytes(bcd(x) for x in (y, mo, d, h, mi, s))
    if kind == 'adapter_address':
        assert len(FIXED_ADAPTER) == size
        return FIXED_ADAPTER
    assert kind == 'host_name' and len(FIXED_HOST) <= size
    return FIXED_HOST.ljust(size, bytes([g['pad']]))


def overlay(image):
    out = bytearray(image)
    for g in generated_decls():
        out[g['offset']:g['offset'] + g['size']] = gen_value(g)
    return bytes(out)


def generated_report(before, approved):
    return [{'key': g['key'], 'kind': g['kind'], 'offset': g['offset'], 'size': g['size'],
             'count': sum(1 for a, b in zip(before[g['offset']:g['offset'] + g['size']],
                                            approved[g['offset']:g['offset'] + g['size']]) if a != b)}
            for g in generated_decls()]


def redact(events):
    """-> (events, redactions): every host value in a sent or received frame replaced with the placeholder."""
    hosts = [(g['key'], g['kind'], gen_value(g)) for g in generated_decls()
             if g['kind'] in ('host_name', 'adapter_address', 'local_time')]
    out, spans = [], []
    for i, ev in enumerate(events):
        name = 'send' if 'send' in ev else 'recv' if 'recv' in ev else None
        if name is None:
            out.append(ev)
            continue
        data = bytearray.fromhex(ev[name])
        found = []
        for key, kind, value in hosts:
            at = bytes(data).find(value)
            while at >= 0:
                found.append((at, key, kind, len(value)))
                data[at:at + len(value)] = bytes([PLACEHOLDER]) * len(value)
                at = bytes(data).find(value, at + len(value))
        spans += [{'key': k, 'kind': kind, 'event': i, 'offset': at, 'size': n} for at, k, kind, n in sorted(found)]
        out.append(dict(ev, **{name: bytes(data).hex()}))
    return out, spans


def d_write(radio, new, drop_at=None):
    rec = Recorder()
    read_events(rec, radio)
    stream = compress(new)
    rec.send(announce_request(len(stream), len(new)))
    rec.recv(answer(ANNOUNCE))
    for i, (a, chunk) in enumerate(stream_blocks(stream)):
        rec.send(message(WRITE, NORMAL, a, len(chunk), chunk))
        if i == drop_at:
            rec.disconnect()
            return rec
        rec.recv(answer(WRITE, struct.pack('>HH', a, len(chunk))))
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


def d_identify(image):
    """The identity read (ADR 0023): enter, ident, leave; no block is read."""
    rec = Recorder()
    head_events(rec, image)
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


def d_gone():
    rec = Recorder()
    rec.disconnect()
    return rec


# the grown reads of the driver (schema 0.3.6, ADR 0032): the header's size field is at offset 18, 4 bytes, little endian
GROWN_TOTAL = 100          # made up: a total inside the limits (64 to 172) and below the plan's 172 bytes
GROWN_OVER_MAX = 4096      # made up: a total above the maximum of the limits


def d_grown(image, total):
    """The grown read of a radio whose header declares `total`: enter, ident, the blocks of the grown plan, leave. A total
    outside the limits stops the run after the first block read: nothing else is sent."""
    rec = Recorder()
    declared = edit(image, 18, struct.pack('<I', total))
    if 64 <= total <= IMAGE_SIZE:
        sized_events(rec, declared, total, [None])
        rec.send(message(LEAVE, NORMAL))
        rec.recv(answer(LEAVE))
    else:
        head_events(rec, declared)
        rec.send(message(READ, NORMAL, 0, 64))
        rec.recv(answer(READ, struct.pack('>HH', 0, 64) + declared[:64]))
        leave_events(rec)
    return rec


def grown_fixtures():
    """-> {'<scenario>/01-read.json': transcript} of the grown read scenarios of the driver."""
    normal = radio_images()[0]
    f_normal = 'toypacket/proto/radio_normal.tpimg'
    out = {}
    for name, text, total, expect in (
            ('grown_read', 'A grown read of a radio whose header declares a made-up total of %d bytes, inside the '
             'limits and below the plan size of %d: the blocks of the grown plan are read, then leave.'
             % (GROWN_TOTAL, IMAGE_SIZE), GROWN_TOTAL, 'ok'),
            ('grown_read_over_max', 'A grown read of a radio whose header declares %d bytes, above the maximum of '
             'the limits: the run ends after the first block read, nothing else is sent and nothing is saved.'
             % GROWN_OVER_MAX, GROWN_OVER_MAX, 'machine-failed')):
        driver = {'scenario': name, 'session': 'read', 'path': 'read', 'image': f_normal, 'expect': expect,
                  'corrupt_at': None, 'mode': 'grown', 'total': total}
        if expect != 'ok':
            driver['leave'] = 'answered'
        out['%s/01-read.json' % name] = {
            'schema_version': SCHEMA_VERSION, 'description': '%s Session 1: read.' % text,
            'events': d_grown(normal, total).events, 'driver': driver}
    return out


# the leave record of the existing scenarios that end after the enter (ADR 0033, WP14); the other scenarios end after
# their machine left, and carry none
LEAVE_OF_EXISTING = {'maintenance_identity': 'answered', 'disconnect_during_write': 'unsent'}


def driver_fixtures():
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the driver scenarios."""
    normal, edited, maint, _ = radio_images()
    f_edit = 'toypacket/proto/radio_edit.tpimg'
    corrupt = edit(edited, DRIVER_CORRUPT_AT, bytes([edited[DRIVER_CORRUPT_AT] ^ 0xFF]))
    old_fw = edit(normal, 8, DRIVER_FIRMWARE.encode('ascii').ljust(8, b' '))
    blocks = len(stream_blocks(compress(edited)))
    ok = [('backup', 'read', d_read(normal)), ('write', 'write', d_write(normal, edited))]
    scenarios = [
        ('success', 'A live write of radio_edit to a radio that holds radio_normal, read back equal.', 'ok',
         ok + [('read-back', 'read', d_read(edited))]),
        ('maintenance_identity', 'The radio answers the ident with the maintenance class: the backup read stops '
         'after the ident, nothing else is sent.', 'machine-failed', [('backup', 'read', d_read(maint, True))]),
        ('firmware_mismatch', 'The radio holds radio_normal with the firmware %s: refused after the backup read.'
         % DRIVER_FIRMWARE, 'firmware-mismatch', [('backup', 'read', d_read(old_fw))]),
        ('disconnect_during_write', 'The radio is gone after a stream block of the write: the write ends, nothing '
         'is retried.', 'write-disconnected',
         [ok[0], ('write', 'write', d_write(normal, edited, drop_at=min(1, blocks - 1)))]),
        ('reconnect_then_read_back', 'After the write the radio is gone for two reopen attempts, then read back '
         'equal.', 'ok', ok + [('reopen', 'read', d_gone()), ('reopen', 'read', d_gone()),
                              ('read-back', 'read', d_read(edited))]),
        ('read_back_mismatch', 'After the write the radio holds byte %d inverted: the read-back names it.'
         % DRIVER_CORRUPT_AT, 'readback-mismatch', ok + [('read-back', 'read', d_read(corrupt))]),
    ]
    masked = edit(edited, RB_MASK_AT, bytes([edited[RB_MASK_AT] ^ 0x05, edited[RB_MASK_AT + 1] ^ 0x80]))
    tolerated = edit(masked, RB_STAMP_AT, bytes([(edited[RB_STAMP_AT] + 1) & 0xFF, (edited[RB_STAMP_AT + 1] + 1) & 0xFF]))
    outside_range = edit(edited, RB_OUTSIDE_RANGE_AT, bytes([edited[RB_OUTSIDE_RANGE_AT] ^ 0x01]))
    scenarios += [
        ('readback_tolerated', 'After the write the radio holds a masked bit at %d and %d changed, and two bytes of '
         'the commit-rewritten range at %d rewritten (schema 0.3.13): tolerated and counted per declared entry; the '
         'second declared range was not rewritten and is listed with count 0.'
         % (RB_MASK_AT, RB_MASK_AT + 1, RB_STAMP_AT), 'ok', ok + [('read-back', 'read', d_read(tolerated))]),
        ('readback_outside_range', 'After the write the radio holds byte %d changed, the first byte after the last '
         'declared commit-rewritten range: the read-back names it.' % RB_OUTSIDE_RANGE_AT, 'readback-mismatch',
         ok + [('read-back', 'read', d_read(outside_range))]),
    ]
    # the generated values (schema 0.3.14, P33): the model TP1B declares a random value, the clock, the local time, a host
    # name and an adapter address; the driver lays them into the image before the policy, so the write sends and the
    # read-back holds exactly the overlaid bytes
    radio_b, edit_b = edit(normal, 4, GEN_MODEL.encode('ascii')), edit(edited, 4, GEN_MODEL.encode('ascii'))
    approved = overlay(edit_b)
    gen_ok = [('backup', 'read', d_read(radio_b)), ('write', 'write', d_write(radio_b, approved))]
    first = next(i for i, (a, b) in enumerate(zip(edit_b, approved)) if a != b)
    wrong_host = edit(approved, GEN_HOST_AT, bytes([approved[GEN_HOST_AT] ^ 0x01]))
    generated_scenarios = [
        ('generated_write', 'A live write of radio_edit_b (model TP1B) to a radio that holds radio_normal_b: the '
         'driver lays the random value, the clock, the local time, the host name and the adapter address of the fixed '
         'sources into the image, the policy approves it, the write sends it and the read-back holds it.', 'ok',
         gen_ok + [('read-back', 'read', d_read(approved))], None),
        ('generated_readback_wrong', 'After the write the radio holds another byte at the declared host name position '
         '%d: the read-back names it.' % GEN_HOST_AT, 'readback-mismatch',
         gen_ok + [('read-back', 'read', d_read(wrong_host))], GEN_HOST_AT),
        ('generated_readback_before_overlay', 'After the write the radio holds the image from before the overlay: the '
         'read-back names the first generated byte that differs, %d.' % first, 'readback-mismatch',
         gen_ok + [('read-back', 'read', d_read(edit_b))], first),
        ('generated_readback_outside', 'After the write the radio holds byte %d changed, outside every declared '
         'position, mask and range: the read-back names it.' % RB_OUTSIDE_RANGE_AT, 'readback-mismatch',
         gen_ok + [('read-back', 'read', d_read(edit(approved, RB_OUTSIDE_RANGE_AT,
                                                     bytes([approved[RB_OUTSIDE_RANGE_AT] ^ 0x01]))))],
         RB_OUTSIDE_RANGE_AT),
    ]
    scenarios.append(
        ('identify', 'An identity read of radio_normal: enter, ident and leave; no block is read.', 'ok',
         [('identify', 'read', d_identify(normal))]))
    out = {}
    for name, text, expect, sessions, corrupt in generated_scenarios:
        for i, (session, path, rec) in enumerate(sessions, 1):
            events, spans = redact(rec.events)
            doc = {'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                   'events': events,
                   'driver': {'scenario': name, 'session': session, 'path': path,
                              'image': 'toypacket/proto/radio_edit_b.tpimg', 'expect': expect, 'corrupt_at': corrupt,
                              'generated': generated_report(edit_b, approved)}}
            if expect == 'ok':
                doc['driver']['tolerance'] = rb_tolerance(0, 0)
            if spans:
                doc['redactions'] = spans
            out['%s/%02d-%s.json' % (name, i, session)] = doc
    for name, text, expect, sessions in scenarios:
        for i, (session, path, rec) in enumerate(sessions, 1):
            driver = {'scenario': name, 'session': session, 'path': path, 'image': f_edit, 'expect': expect,
                      'corrupt_at': DRIVER_CORRUPT_AT if expect == 'readback-mismatch' else None}
            if name == 'readback_tolerated':
                driver['tolerance'] = rb_tolerance(2, 2)
            if name == 'readback_outside_range':
                driver['corrupt_at'] = RB_OUTSIDE_RANGE_AT
            if name in LEAVE_OF_EXISTING:
                driver['leave'] = LEAVE_OF_EXISTING[name]
            if name == 'identify':
                driver['image'] = None
                driver['identity'] = {'model': normal[4:8].decode('ascii'),
                                      'firmware': normal[8:16].decode('ascii').rstrip(), 'size': len(normal)}
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                'events': rec.events, 'driver': driver,
            }
    out.update(grown_fixtures())
    return out


# ---- live get and live set over packets (ADR 0017, conformance/toypacket/live/<scenario>/NN-<session>.json)
# One folder per case, one transcript per line the driver opens. The item commands come from the `items` of
# packs/toypacket/spec/protocol.json; the values are made up (the old ones are those the fake radio starts with).
# A gate refusal opens no line: its one transcript is that of the write-path session, with no event.
LIVE_OLD = [('tone', 2), ('gain', 7)]
LIVE_NEW = [('tone', 5), ('gain', 12)]


def live_items():
    proto = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    return {i['key']: i for i in proto['items']}


def live_get_request(key):
    text = live_items()[key]['get'].encode('ascii')
    return message(LIVE_GET, NORMAL, 0, len(text), text)


def live_set_request(key, value):
    text = live_items()[key]['set'].replace('{value}', str(value)).encode('ascii')
    return message(LIVE_SET, NORMAL, 0, len(text), text)


def live_end(rec):
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


def d_live_get(image, pairs):
    """enter, ident, one get per item (its answer holds the value of `pairs`), leave."""
    rec = Recorder()
    head_events(rec, image)
    for key, value in pairs:
        rec.send(live_get_request(key))
        rec.recv(answer(LIVE_GET, (live_items()[key]['answer_prefix'] + str(value)).encode('ascii')))
    return live_end(rec)


def d_live_set(image, pairs, fail=None):
    """enter, ident, one set per item, leave. `fail`: 'nak' (the radio refuses the first set; the one leave frame
    follows) or 'disconnect' (the link drops at the first set; nothing more is sent)."""
    rec = Recorder()
    head_events(rec, image)
    for key, value in pairs:
        rec.send(live_set_request(key, value))
        if fail == 'disconnect':
            rec.disconnect()
            return rec
        if fail == 'nak':
            rec.recv(answer(LIVE_SET, status=0x15))
            leave_events(rec)
            return rec
        rec.recv(answer(LIVE_SET, live_items()[key]['set_answer'].encode('ascii')))
    return live_end(rec)


def live_fixtures():
    normal = radio_images()[0]
    other = edit(normal, 4, b'TP1B')
    backup = ('backup', 'read', d_read(normal))
    get = ('live-get', 'read', d_live_get(normal, LIVE_OLD))
    setting = ('live-set', 'write', d_live_set(normal, LIVE_NEW))
    ignored = [LIVE_NEW[0], LIVE_OLD[1]]
    scenarios = [
        ('get', 'A live get of two items.', 'ok', [('live-get', 'read', d_live_get(normal, LIVE_OLD))]),
        ('set', 'A live set of two items with its read-back.', 'ok',
         [backup, get, setting, ('live-read-back', 'read', d_live_get(normal, LIVE_NEW))]),
        ('gate_refused', 'The pre-flight gate refuses a set frame: no line is opened.', 'gate-refused',
         [('live-set', 'write', Recorder())]),
        ('write_disconnected', 'The link drops at the first set.', 'write-disconnected',
         [backup, get, ('live-set', 'write', d_live_set(normal, LIVE_NEW, 'disconnect'))]),
        ('machine_failed', 'The radio refuses the first set.', 'machine-failed',
         [backup, get, ('live-set', 'write', d_live_set(normal, LIVE_NEW, 'nak'))]),
        ('readback_mismatch', 'The radio acknowledges the second item and keeps its old value.',
         'live-readback-mismatch',
         [backup, get, setting, ('live-read-back', 'read', d_live_get(normal, ignored))]),
        ('identity_mismatch', 'The backup shows another model.', 'model-mismatch',
         [('backup', 'read', d_read(other))]),
    ]
    out = {}
    for name, text, expect, sessions in scenarios:
        pairs = LIVE_OLD if name == 'get' else LIVE_NEW
        for i, (session, path, rec) in enumerate(sessions, 1):
            driver = {'scenario': name, 'session': session, 'path': path, 'expect': expect,
                      'image': 'toypacket/proto/radio_normal.tpimg', 'pairs': [list(p) for p in pairs]}
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                'events': rec.events, 'driver': driver,
            }
    return out


def live_files():
    return {'toypacket/live/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
            for k, v in live_fixtures().items()}


def driver_files():
    return {'toypacket/driver/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
            for k, v in driver_fixtures().items()}


# ---- the restore run over packets (conformance/toypacket/restore/<scenario>/NN-<session>.json, SPEC R10, capability P31)
# One folder per scenario, one transcript per device the driver opens for a restore run of the made-up model TP1A: the
# write step (the backup read, the write, the read-back), the restart probes (the identify machine; a transcript that
# starts with a disconnect is a device open that fails while the radio is off the bus) and the live-set step (the backup
# read, the live get, the live set and the live read-back). The request lists the items in reverse order; the driver
# sets them in the order the pack declares (tone, then gain). A scenario without a device has only `scenario.json`.
RESTORE_ITEMS = [['gain', 12], ['tone', 5]]
RESTORE_FAILED_OPENS = 2        # probes whose open fails before the radio answers
RESTORE_INPUTS = 'toypacket/restore/inputs/'


def restore_inputs():
    """-> {'<name>': bytes} of the images the restore scenarios write."""
    edited = radio_images()[1]
    return {'radio_edit.tpimg': edited,
            'radio_id_edit.tpimg': operator_images()[1],
            'radio_edit_tp1b.tpimg': edit(edited, 4, b'TP1B')}


def d_silent_probe():
    """A restart probe whose device opens and never answers the enter."""
    rec = Recorder()
    rec.send(enter_request())
    rec.tick(rec.now + STEP_TIMEOUT['enter'] + 1)
    return rec


def restore_fixtures():
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the restore scenarios."""
    normal, edited = radio_images()[0], radio_images()[1]
    id_normal, id_edited = operator_images()
    corrupt = edit(edited, DRIVER_CORRUPT_AT, bytes([edited[DRIVER_CORRUPT_AT] ^ 0xFF]))
    other = edit(edited, 4, b'TP1B')
    declared = [tuple(p) for p in reversed(RESTORE_ITEMS)]
    old = [(k, dict(LIVE_OLD)[k]) for k, _ in declared]

    def write_step(radio, new, write=None, read_back=None):
        return [('backup', 'read', d_read(radio)), ('write', 'write', write or d_write(radio, new)),
                ('read-back', 'read', d_read(new if read_back is None else read_back))]

    def probe(rec):
        return ('restart-probe', 'read', rec)

    def live_step(image, fail=None):
        sessions = [('live-backup', 'read', d_read(image)), ('live-get', 'read', d_live_get(image, old)),
                    ('live-set', 'write', d_live_set(image, declared, fail))]
        if fail is None:
            sessions.append(('live-read-back', 'read', d_live_get(image, declared)))
        return sessions

    def answered(image):
        return [probe(d_gone()) for _ in range(RESTORE_FAILED_OPENS)] + [probe(d_identify(image))]

    stamped = d_stamped_write(id_normal, id_edited, OPERATOR_UNIT)
    scenarios = [
        ('full', 'A complete run: the write step, two restart probes whose device open fails, one answered probe, then '
         'the live set in the declared order (tone, then gain) with its read-back.', 'radio_edit.tpimg', 'ok', None,
         write_step(normal, edited) + answered(edited) + live_step(edited)),
        ('restart_timeout', 'The radio never answers after the write step: failed opens and silent probes run until the '
         'declared limit, then the run ends with restore-restart-timeout at step restart; no live-set device opens.',
         'radio_edit.tpimg', 'restore-restart-timeout', 'restart',
         write_step(normal, edited) + [probe(d_gone()), probe(d_gone()), probe(d_silent_probe()),
                                       probe(d_silent_probe()), probe(d_silent_probe()), probe(d_gone())]),
        ('other_model', 'A restart probe is answered by another model: model-mismatch at step restart.',
         'radio_edit.tpimg', 'model-mismatch', 'restart',
         write_step(normal, edited) + [probe(d_gone()), probe(d_identify(other))]),
        ('write_failed', 'The read-back of the write step differs: readback-mismatch at step write; no restart probe '
         'opens.', 'radio_edit.tpimg', 'readback-mismatch', 'write',
         write_step(normal, edited, read_back=corrupt)),
        ('live_set_failed', 'The radio refuses the first set of the live-set step: machine-failed at step live-set.',
         'radio_edit.tpimg', 'machine-failed', 'live-set',
         write_step(normal, edited) + [probe(d_identify(edited))] + live_step(edited, fail='nak')),
        ('undeclared_model', 'The image is of the model TP1B, which has no restore declaration: refused with '
         'restore-not-declared before any device opens, so the scenario has no transcript.', 'radio_edit_tp1b.tpimg',
         'restore-not-declared', None, []),
        ('stamped', 'A complete run of a stamped write (firmware ID-1.0) with the operator value %s=%d: the stamp '
         'frame carries it in the write session only.' % (OPERATOR_SLOT, OPERATOR_UNIT), 'radio_id_edit.tpimg', 'ok',
         None, write_step(id_normal, id_edited, write=stamped) + answered(id_edited) + live_step(id_edited)),
    ]
    out = {}
    for name, text, file, expect, step, sessions in scenarios:
        info = {'scenario': name, 'input': RESTORE_INPUTS + file, 'items': RESTORE_ITEMS, 'expect': expect,
                'failed_step': step}
        if name == 'stamped':
            info['operator_values'] = {OPERATOR_SLOT: str(OPERATOR_UNIT)}
        if not sessions:
            out['%s/scenario.json' % name] = {'schema_version': SCHEMA_VERSION, 'description': text, 'driver': info}
        for i, (session, path, rec) in enumerate(sessions, 1):
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': SCHEMA_VERSION, 'description': text,
                'events': rec.events, 'driver': dict(info, session=session, path=path)}
    return out


def restore_files():
    files = {'toypacket/restore/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
             for k, v in restore_fixtures().items()}
    files.update({RESTORE_INPUTS + k: v for k, v in restore_inputs().items()})
    return files

# ---- the leave after a failure (ADR 0033 WP14, conformance/toypacket/leave/<scenario>/NN-<session>.json)
# Once a session has entered the radio's mode, the driver sends the declared leave frame once after an error, an
# interrupt or a disconnect, through the gate of the session's own path; its outcome is recorded and never changes the
# code. A disconnect is the one case where the link refuses the frame (recorded as unsent): the transcript ends with
# the `disconnect` event. A scenario runs the driver's read entry (`run` read) or its write entry (`run` write); an
# interrupt is raised when the run's pump asks for the `interrupt_ask`-th time (it asks at every progress step, over
# every session of the run), and a raised interrupt drops the rest of the batch it was found in.
BACKUP_BLOCKS = len(range(0, IMAGE_SIZE, BLOCK))
LEAVE_EXPECT = {'error': 'machine-failed', 'interrupt': 'interrupted'}
STATUS_NAK, STATUS_PASSWORD = 0x15, 0x1B


def lv_head_read(rec, image, blocks):
    """enter, ident and `blocks` answered block reads, then the request of the next block (when asked)."""
    head_events(rec, image)
    for a in list(range(0, IMAGE_SIZE, BLOCK))[:blocks]:
        n = min(BLOCK, IMAGE_SIZE - a)
        rec.send(message(READ, NORMAL, a, n))
        rec.recv(answer(READ, struct.pack('>HH', a, n) + image[a:a + n]))


def lv_next_request(rec, blocks):
    a = list(range(0, IMAGE_SIZE, BLOCK))[blocks]
    rec.send(message(READ, NORMAL, a, min(BLOCK, IMAGE_SIZE - a)))


def lv_session(kind, failure, image, how='answered'):
    """The recording of the read or verify session that fails: error (the second block read is not answered),
    interrupt (raised after the first block read) or disconnect (the radio is gone after the first request)."""
    rec = Recorder()
    if failure == 'disconnect':
        head_events(rec, image)
        lv_next_request(rec, 0)
        rec.disconnect()
        return rec
    lv_head_read(rec, image, 1)
    if failure == 'error':
        lv_next_request(rec, 1)
        rec.tick(rec.now + STEP_TIMEOUT['read_block'] + 1)
    leave_events(rec, how)
    return rec


def lv_write_session(failure, normal, edited):
    """The write session that fails: error (the radio refuses the announce), interrupt (raised after the first stream
    block) or disconnect (the radio is gone after the first stream block). The radio installs nothing."""
    rec = Recorder()
    read_events(rec, normal)
    stream = compress(edited)
    rec.send(announce_request(len(stream), len(edited)))
    if failure == 'error':
        rec.recv(answer(ANNOUNCE, status=STATUS_NAK))
        leave_events(rec)
        return rec
    rec.recv(answer(ANNOUNCE))
    a, chunk = stream_blocks(stream)[0]
    rec.send(message(WRITE, NORMAL, a, len(chunk), chunk))
    if failure == 'disconnect':
        rec.disconnect()
        return rec
    rec.recv(answer(WRITE, struct.pack('>HH', a, len(chunk))))
    leave_events(rec)
    return rec


def leave_fixtures():
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the leave scenarios."""
    normal, edited = radio_images()[:2]
    f_normal, f_edit = 'toypacket/proto/radio_normal.tpimg', 'toypacket/proto/radio_edit.tpimg'
    stream_count = len(stream_blocks(compress(edited)))
    ok = [('backup', 'read', d_read(normal)), ('write', 'write', d_write(normal, edited))]
    identity = {'model': normal[4:8].decode('ascii'), 'firmware': normal[8:16].decode('ascii').rstrip(),
                'size': len(normal)}
    scenarios = []   # (name, text, run, kind, failure, expect, leave, interrupt_ask, sessions)

    def add(name, text, run, kind, failure, expect, leave, ask, sessions):
        scenarios.append((name, text, run, kind, failure, expect, leave, ask, sessions))

    for failure in ('error', 'interrupt', 'disconnect'):
        expect = LEAVE_EXPECT.get(failure, 'machine-failed')
        leave = 'unsent' if failure == 'disconnect' else 'answered'
        what = {'error': 'the second block read is not answered', 'interrupt': 'the caller interrupts after the first '
                'block read', 'disconnect': 'the radio is gone after the first block request'}[failure]
        add('read_%s' % failure, 'A plain read of the radio: %s. After the enter, the leave frame is %s.'
            % (what, 'handed to the link once and refused' if failure == 'disconnect' else 'sent once'),
            'read', 'read', failure, expect, leave, 1 if failure == 'interrupt' else None,
            [('read', 'read', lv_session('read', failure, normal))])
        if failure == 'interrupt':
            # no interruptible write skips the read-back of a write that was sent: the read-back session runs in full
            # (its own leave frame is the machine's normal end) and is compared; the raised handle then ends the run
            add('verify_interrupt', 'A live write of radio_edit that succeeds while the caller\'s interrupt is raised '
                'from the first progress point after the last write frame. The read-back session runs in full and is '
                'compared, then the run ends with interrupted. The leave frame is sent once, at the end of the '
                'read-back session.',
                'write', 'verify', failure, expect, None, 2 * BACKUP_BLOCKS + stream_count + 1,
                ok + [('read-back', 'read', d_read(edited))])
        else:
            add('verify_%s' % failure, 'A live write of radio_edit that succeeds, then the read-back fails: %s. After '
                'the enter, the leave frame is %s.' % (what, 'handed to the link once and refused'
                                                       if failure == 'disconnect' else 'sent once'),
                'write', 'verify', failure, expect, leave, None,
                ok + [('read-back', 'read', lv_session('verify', failure, edited))])
        wexpect = {'error': 'machine-failed', 'interrupt': 'interrupted', 'disconnect': 'write-disconnected'}[failure]
        add('write_%s' % failure, 'A live write of radio_edit: %s. The radio installs nothing and no read-back runs.'
            % {'error': 'the radio refuses the announce', 'interrupt': 'the caller interrupts after the first stream '
               'block', 'disconnect': 'the radio is gone after the first stream block'}[failure],
            'write', 'write', failure, wexpect, leave, 2 * BACKUP_BLOCKS + 1 if failure == 'interrupt' else None,
            [ok[0], ('write', 'write', lv_write_session(failure, normal, edited))])
    add('leave_unanswered', 'A plain read whose second block read is not answered: the leave frame is sent once and '
        'the radio does not answer it. The error code stays.', 'read', 'read', 'error', 'machine-failed',
        'unanswered', None, [('read', 'read', lv_session('read', 'error', normal, 'unanswered'))])
    rec = Recorder()
    rec.send(enter_request())
    rec.recv(answer(ENTER, status=STATUS_PASSWORD))
    leave_events(rec)
    add('password_request', 'The radio answers the enter with a made-up request for a password. The toypacket machine '
        'has no password mode: it ends at the enter step after one frame, then the leave frame is sent once.',
        'read', 'read', 'password', 'machine-failed', 'answered', None, [('read', 'read', rec)])
    rec = Recorder()
    rec.send(enter_request())
    rec.recv(answer(ENTER, status=STATUS_NAK))
    add('enter_refused', 'The radio refuses the enter: the mode was never entered, so no leave frame is sent.',
        'read', 'read', 'refusal', 'machine-failed', None, None, [('read', 'read', rec)])
    out = {}
    for name, text, run, kind, failure, expect, leave, ask, sessions in scenarios:
        for i, (session, path, rec) in enumerate(sessions, 1):
            driver = {'scenario': name, 'session': session, 'path': path, 'run': run, 'kind': kind,
                      'failure': failure, 'image': f_normal if run == 'read' else f_edit, 'expect': expect,
                      'leave': leave, 'interrupt_ask': ask, 'corrupt_at': None,
                      'asks_password': failure == 'password'}
            if run == 'read':
                driver['identity'] = identity
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                'events': rec.events, 'driver': driver}
    return out


# ---- the interrupted identify (conformance/toypacket/identify/<scenario>/NN-<session>.json): the caller's interrupt is
# raised from the first progress point of the identify session, which the pump answers with the interrupted event.
# The frames are those of the plain identify (enter, ident, the machine's own leave frame, sent once); the run ends
# with interrupted and returns no identity, and no frame beyond the recorded ones is sent.
def identify_fixtures():
    rec = d_identify(radio_images()[0])
    driver = {'scenario': 'interrupted', 'session': 'identify', 'path': 'read', 'run': 'identify', 'expect': 'interrupted',
              'leave': None, 'interrupt_ask': IDENTIFY_INTERRUPT_ASK}
    return {'interrupted/01-identify.json': {
        'schema_version': SCHEMA_VERSION,
        'description': 'The identify session of the radio with the caller\'s interrupt raised from the first progress '
                       'point: the run ends with interrupted, returns no identity and sends only the recorded frames. '
                       'Session 1: identify.',
        'events': rec.events, 'driver': driver}}


IDENTIFY_INTERRUPT_ASK = 1


def identify_files():
    return {'toypacket/identify/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
            for k, v in identify_fixtures().items()}


def leave_files():
    return {'toypacket/leave/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
            for k, v in leave_fixtures().items()}


# ---- the unlock and the re-lock (schema 0.3.33, P58, conformance/toypacket/unlock/<scenario>/NN-<session>.json)
# The made-up locked toy radio: model TP1A with the made-up firmware LK-1.0, which takes one unlock frame (the secret
# phrase, 'ok' padded with spaces to four bytes) before the first frame of a session and one re-lock frame before the
# leave. The scenarios are a plain read run with the secret supplied; they live in their own folder, outside the driver
# scenario folders that the shells replay. The unlock frame carries the secret: the corpus of the gate never does.
UNLOCK_FIRMWARE = b'LK-1.0'.ljust(8, b' ')
UNLOCK_SECRET = 'ok'
UNLOCK_CMD, RELOCK_CMD = 0x5701, 0x5702
STEP_TIMEOUT.update({'tp_unlock_step': 500, 'tp_relock_step': 500})


def locked_image():
    return edit(radio_images()[0], 8, UNLOCK_FIRMWARE)


def ul_session(how):
    """The recording of a read session of the locked radio. `how`: accepted (unlock, read, re-lock, leave), refused (the
    unlock is answered with a refusal), silent (the unlock is not answered), relock_refused (the re-lock is answered with
    a refusal, the leave follows)."""
    image = locked_image()
    rec = Recorder()
    rec.send(unlock_frame(UNLOCK_SECRET.encode('ascii').ljust(4, b' ')))
    if how == 'silent':
        rec.tick(rec.now + STEP_TIMEOUT['tp_unlock_step'] + 1)
        return rec
    rec.recv(answer(UNLOCK_CMD, status=STATUS_NAK if how == 'refused' else 0x00))
    if how == 'refused':
        return rec
    read_events(rec, image)
    rec.send(relock_frame())
    rec.recv(answer(RELOCK_CMD, status=STATUS_NAK if how == 'relock_refused' else 0x00))
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


def unlock_fixtures():
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the unlock scenarios."""
    image = locked_image()
    identity = {'model': image[4:8].decode('ascii'), 'firmware': image[8:16].decode('ascii').rstrip(),
                'size': len(image)}
    out = {}
    for name, how, expect, text in (
            ('unlock_accepted', 'accepted', 'ok', 'The locked radio accepts the unlock: the read follows, one re-lock '
             'frame goes out after the last data frame and before the leave frame.'),
            ('unlock_refused', 'refused', 'unlock-refused', 'The locked radio refuses the unlock: exactly one unlock '
             'frame is sent, nothing else follows and nothing is retried.'),
            ('unlock_silent', 'silent', 'unlock-refused', 'The locked radio does not answer the unlock: the run ends '
             'after the step timeout with no second unlock frame.'),
            ('relock_refused', 'relock_refused', 'relock-failed', 'The locked radio accepts the unlock and the read, then '
             'refuses the re-lock: the leave frame follows, the re-lock is not repeated and the run ends with '
             'relock-failed.')):
        driver = {'scenario': name, 'session': 'read', 'path': 'read', 'run': 'read', 'image': 'toypacket/unlock/radio_locked.tpimg',
                  'expect': expect, 'secret': UNLOCK_SECRET, 'identity': identity, 'corrupt_at': None,
                  'unlock': {'sent': 1, 'relock': 0 if how in ('refused', 'silent') else 1}}
        out['%s/01-read.json' % name] = {
            'schema_version': SCHEMA_VERSION, 'description': '%s Session 1: read.' % text,
            'events': ul_session(how).events, 'driver': driver}
    return out


def unlock_files():
    files = {'toypacket/unlock/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
             for k, v in unlock_fixtures().items()}
    files['toypacket/unlock/radio_locked.tpimg'] = locked_image()
    return files



# ---- the request-driven write (schema 0.3.15, P26): conformance/toypacket/request_write/<scenario>/NN-<session>.json
# The model TP1A with the made-up firmware RQ-1.0 (declared in packs/toypacket/spec/protocol.json, request_write) writes at
# the radio's requests: after the backup read the radio asks for slices of the image, in its own order and size, and the
# host answers each with a write block of exactly that slice. The radio repeats one request, skips the slices whose bytes
# equal the backup (so the read-back still matches) and ends with a request for zero bytes. The refused scenario asks for a
# range that is not inside the image: the driver ends the session before any data frame is sent.
RQ_FIRMWARE = b'RQ-1.0'.ljust(8, b' ')
RQ2_FIRMWARE = b'RQ-2.0'.ljust(8, b' ')   # schema 0.3.30: the same write, but the request has bit fields and two forms
RQ_FLIPS = (60, 61, 110, 111)             # bytes of the channel table the request-driven image changes besides byte 98
RQ_OUT_OF_IMAGE = (IMAGE_SIZE - 2, 8)    # made up: starts inside the image and ends 6 bytes beyond it
RQ_FLAGS, RQ_TAG = 0x5, 0xA7             # made up: the flag bits and the tag byte of a request of the forms scenario


def request_message(address, count):
    return message(REQUEST, NORMAL, address, count)


def request_forms_message(address, count, long_form, more=0):
    """The request of the forms scenario (schema 0.3.30, packs/toypacket/spec/protocol.json, tp_rq_msg), written down a
    second time here on purpose: the inner message numbers its bits from the most significant bit of the field's first
    byte. Bits 0..11 of the first two bytes are the address, bits 12..15 the flags, bit 16 the more bit and bits 17..23
    the count. A long form adds one tag byte."""
    assert 0 <= address < 1 << 12 and 0 <= count < 1 << 7 and more in (0, 1)
    inner = struct.pack('>H', (address << 4) | RQ_FLAGS) + bytes([(more << 7) | count])
    if long_form:
        inner += bytes([RQ_TAG])
    return seal(inner)


def request_images(firmware=RQ_FIRMWARE):
    """(normal, edited): the radio's image before and after the write, both with the given firmware."""
    normal, edited, _, _ = radio_images()
    for at in RQ_FLIPS:       # more changed bytes in the writable table area, so that several slices differ
        edited = edit(edited, at, bytes([edited[at] ^ 0x01]))
    return edit(normal, 8, firmware), edit(edited, 8, firmware)


def request_asks(old, new):
    """The slices the fake radio asks for: the second half of the changed range first, then the first half, that half
    again (a repeat), and one byte of it (another size). Nothing outside the changed range is asked (a skipped slice)."""
    changed = [i for i in range(len(old)) if old[i] != new[i]]
    lo, hi = changed[0], changed[-1]
    mid = (lo + hi) // 2
    asks = [(mid + 1, hi - mid), (lo, mid + 1 - lo), (lo, mid + 1 - lo), (lo, 1)]
    assert all(1 <= n <= BLOCK for _, n in asks) and hi > mid and lo > 0 and hi + 1 < len(old)
    return asks


def d_request_write(radio, new, asks, request=None):
    """The write session of a request-driven write: enter, ident, the backup read, then per request one data frame.
    `request(i, address, count)` builds the radio's i-th request (default: the plain request message)."""
    request = request or (lambda i, a, n: request_message(a, n))
    rec = Recorder()
    read_events(rec, radio)
    for i, (a, n) in enumerate(asks):
        rec.recv(request(i, a, n))
        rec.send(message(WRITE, NORMAL, a, n, new[a:a + n]))
        rec.recv(answer(WRITE, struct.pack('>HH', a, n)))
    rec.recv(request(len(asks), 0, 0))
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


def d_request_refused(radio, ask):
    """The radio asks for a range outside the image: nothing is sent after the backup read."""
    rec = Recorder()
    read_events(rec, radio)
    rec.recv(request_message(*ask))
    return rec


def forms_request(i, address, count):
    """The requests of the forms scenario alternate between the long form (even index) and the short form (odd index),
    the closing request for zero bytes included."""
    return request_forms_message(address, count, long_form=i % 2 == 0, more=1 if count else 0)


def request_write_fixtures():
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the request-driven write scenarios."""
    normal, edited = request_images()
    f_edit = 'toypacket/request_write/radio_rq_edit.tpimg'
    normal2, edited2 = request_images(RQ2_FIRMWARE)
    f_edit2 = 'toypacket/request_write/radio_rq2_edit.tpimg'
    asks = request_asks(normal, edited)
    asks2 = request_asks(normal2, edited2)
    scenarios = [
        ('success', 'A live request-driven write of radio_rq_edit to a radio that holds radio_rq_normal (TP1A, firmware '
         'RQ-1.0): the radio asks for %d slices in its own order and sizes, the second one twice, and skips every byte '
         'that equals the backup; the host answers each with a write block of exactly that slice, then the read-back is '
         'equal.' % len(asks), 'ok', f_edit,
         [('backup', 'read', d_read(normal)), ('write', 'write', d_request_write(normal, edited, asks)),
          ('read-back', 'read', d_read(edited))]),
        ('out_of_image', 'The radio asks for %d bytes at %d, which ends beyond the image of %d bytes: the driver ends the '
         'write session with served-bytes-differ and sends no data frame; nothing is read back.'
         % (RQ_OUT_OF_IMAGE[1], RQ_OUT_OF_IMAGE[0], IMAGE_SIZE), 'served-bytes-differ', f_edit,
         [('backup', 'read', d_read(normal)), ('write', 'write', d_request_refused(normal, RQ_OUT_OF_IMAGE))]),
        ('forms', 'A live request-driven write of radio_rq2_edit to a radio that holds radio_rq2_normal (TP1A, firmware '
         'RQ-2.0, schema 0.3.30): the same slices as the first scenario, but the radio\'s requests carry the address, '
         'the flag bits and the count in bit fields (numbered from the most significant bit) and alternate between the '
         'long form (4 inner bytes) and the short form (3 inner bytes); the host answers each with a write block of exactly '
         'that slice, then the read-back is equal.', 'ok', f_edit2,
         [('backup', 'read', d_read(normal2)),
          ('write', 'write', d_request_write(normal2, edited2, asks2, forms_request)),
          ('read-back', 'read', d_read(edited2))]),
    ]
    out = {}
    for name, text, expect, image, sessions in scenarios:
        for i, (session, path, rec) in enumerate(sessions, 1):
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                'events': rec.events,
                'driver': {'scenario': name, 'session': session, 'path': path, 'image': image, 'expect': expect,
                           'corrupt_at': None}}
    return out


def request_write_files():
    files = {'toypacket/request_write/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
             for k, v in request_write_fixtures().items()}
    normal, edited = request_images()
    files['toypacket/request_write/radio_rq_normal.tpimg'] = normal
    files['toypacket/request_write/radio_rq_edit.tpimg'] = edited
    normal2, edited2 = request_images(RQ2_FIRMWARE)
    files['toypacket/request_write/radio_rq2_normal.tpimg'] = normal2
    files['toypacket/request_write/radio_rq2_edit.tpimg'] = edited2
    return files


# ---- the padded write (schema 0.3.22, P38): conformance/toypacket/padded_write/<scenario>/NN-<session>.json
# The model TP1A with the made-up firmware PD-1.0 writes its stream blocks in the padded request framing
# packet_request_fixed_padded of packs/toypacket/spec/protocol.json: the valid bytes are the whole packet of the block
# (its own checksum included), followed by padding up to the frame size and a sum8 over every byte before it. Every other
# frame of the write is a plain packet, and the radio answers every frame with a plain packet.
PD_FIRMWARE = b'PD-1.0'.ljust(8, b' ')


def request_framing():
    """The made-up padded request framing, read from the dictionary of the pack (the one place that holds it)."""
    proto = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    framing = {f['key']: f for f in proto['framings']}['packet_request_fixed_padded']
    assert framing['kind'] == 'fixed_padded' and framing['checksum'] == {'kind': 'sum8', 'start': 0,
                                                                           'coverage': 'padded'}
    assert (framing['length_offset'], framing['length_width'], framing['byte_order'], framing['adjust']) == (
        1, 2, 'be', 4)
    return framing


def padded_request(packet):
    """The padded frame of a request packet: the packet, the pad byte up to the last byte, the sum8 of the rest."""
    framing = request_framing()
    size, pad = framing['size'], bytes.fromhex(framing['pad_byte'])
    assert len(packet) <= size - 1
    frame = bytes(packet) + pad * (size - 1 - len(packet))
    return frame + bytes([sum(frame) & 0xFF])


def padded_images():
    """(normal, edited): the radio's image before and after the padded write, both with the firmware PD-1.0."""
    normal, edited, _, _ = radio_images()
    return edit(normal, 8, PD_FIRMWARE), edit(edited, 8, PD_FIRMWARE)


def d_padded_write(radio, new):
    """The write session: like d_write, but every stream block goes out padded."""
    rec = Recorder()
    read_events(rec, radio)
    stream = compress(new)
    rec.send(announce_request(len(stream), len(new)))
    rec.recv(answer(ANNOUNCE))
    for a, chunk in stream_blocks(stream):
        rec.send(padded_request(message(WRITE, NORMAL, a, len(chunk), chunk)))
        rec.recv(answer(WRITE, struct.pack('>HH', a, len(chunk))))
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


# ---- the diagnostic region read (schema 0.3.20, P40): conformance/toypacket/diagnostic/<scenario>/01-diagnostic.json
# A mode of its own: enter it, ask for the size of a numbered region, read the region in chunks of 32 bytes, leave. The
# blob is saved by the driver apart from image backups. Region 1 has 100 bytes, region 2 has 40 (both made up); the
# declared maxima are 128 and 64.
DIAG_ENTER, DIAG_SIZE, DIAG_READ = 0x5401, 0x5402, 0x5403
DIAGNOSTIC_MODE = 0x44
DIAG_CHUNK = 32
DIAG_REGIONS = {1: (100, 3, 1), 2: (40, 5, 2)}      # region: (size, multiplier, offset) of the made-up blob bytes
F_NORMAL = 'toypacket/proto/radio_normal.tpimg'


def diagnostic_blob(region):
    size, a, b = DIAG_REGIONS[region]
    return bytes((i * a + b) % 251 for i in range(size))


def d_diagnostic(region, reported=None):
    """The session of a diagnostic read: enter the mode, the size query, the chunk reads, leave. A reported size that is
    not the region's (an oversize, or zero) ends the run after the size answer."""
    blob = diagnostic_blob(region)
    rec = Recorder()
    rec.send(message(DIAG_ENTER, DIAGNOSTIC_MODE))
    rec.recv(answer(DIAG_ENTER))
    rec.send(message(DIAG_SIZE, region))
    size = len(blob) if reported is None else reported
    rec.recv(answer(DIAG_SIZE, struct.pack('>H', size)))
    if reported is not None:
        return rec
    for a in range(0, len(blob), DIAG_CHUNK):
        n = min(DIAG_CHUNK, len(blob) - a)
        rec.send(message(DIAG_READ, region, a, n))
        rec.recv(answer(DIAG_READ, struct.pack('>HH', a, n) + blob[a:a + n]))
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


# ---- the operator values (schema 0.3.27, P52): conformance/toypacket/driver/operator_value_*/NN-<session>.json
# The model TP1A with the made-up firmware ID-1.0 declares the operator value tp_unit_id (1 to 9999, required): the
# write sends a stamp frame after the last stream block, the unit number in the address field, and the radio answers it.
# The two refusal scenarios end before any session opens: their one transcript has no event.
ID_FIRMWARE = b'ID-1.0'.ljust(8, b' ')
OPERATOR_SLOT = 'tp_unit_id'
OPERATOR_UNIT = 1234
F_ID_NORMAL = 'toypacket/operator_value/radio_id_normal.tpimg'
F_ID_EDIT = 'toypacket/operator_value/radio_id_edit.tpimg'


def operator_images():
    """(normal, edited): the radio's image before and after the stamped write, both with the firmware ID-1.0."""
    normal, edited, _, _ = radio_images()
    return edit(normal, 8, ID_FIRMWARE), edit(edited, 8, ID_FIRMWARE)


def d_stamped_write(radio, new, unit):
    """The write session: like d_write, then the stamp frame with the unit number before the leave."""
    rec = Recorder()
    read_events(rec, radio)
    stream = compress(new)
    rec.send(announce_request(len(stream), len(new)))
    rec.recv(answer(ANNOUNCE))
    for a, chunk in stream_blocks(stream):
        rec.send(message(WRITE, NORMAL, a, len(chunk), chunk))
        rec.recv(answer(WRITE, struct.pack('>HH', a, len(chunk))))
    rec.send(message(STAMP, NORMAL, unit))
    rec.recv(answer(STAMP, struct.pack('>HH', unit, 0)))
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


def operator_value_fixtures():
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the operator value scenarios of the driver."""
    normal, edited = operator_images()
    out = {}
    scenarios = (
        ('operator_value_write', 'A live write of radio_id_edit (TP1A, firmware ID-1.0) with the operator value %s=%d: '
         'the stamp frame after the last stream block carries the unit number, the radio receives it and the read-back '
         'is equal.' % (OPERATOR_SLOT, OPERATOR_UNIT), 'ok', {OPERATOR_SLOT: str(OPERATOR_UNIT)},
         [('backup', 'read', d_read(normal)), ('write', 'write', d_stamped_write(normal, edited, OPERATOR_UNIT)),
          ('read-back', 'read', d_read(edited))]),
        ('operator_value_missing', 'The required operator value %s is not supplied: the driver refuses with '
         'operator-value-missing before any session opens (the transcript has no event).' % OPERATOR_SLOT,
         'operator-value-missing', {}, [('refused', 'read', None)]),
        ('operator_value_out_of_range', 'The operator value %s=10000 is above the declared range 1 to 9999: the driver '
         'refuses with operator-value-invalid before any session opens (the transcript has no event).' % OPERATOR_SLOT,
         'operator-value-invalid', {OPERATOR_SLOT: '10000'}, [('refused', 'read', None)]))
    for name, text, expect, values, sessions in scenarios:
        for i, (session, path, rec) in enumerate(sessions, 1):
            # a refusal opens no session, so it has no image of a session to read; the image the write is asked for is
            # `write_image` (like an identity read, it has `image` null and is not run as a read)
            driver = {'scenario': name, 'session': session, 'path': path, 'image': F_ID_EDIT, 'expect': expect,
                      'corrupt_at': None, 'operator_values': values}
            if rec is None:
                driver.update(image=None, write_image=F_ID_EDIT)
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                'events': [] if rec is None else rec.events, 'driver': driver}
    return out


def operator_value_files():
    files = {'toypacket/driver/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
             for k, v in operator_value_fixtures().items()}
    normal, edited = operator_images()
    files[F_ID_NORMAL] = normal
    files[F_ID_EDIT] = edited
    return files


def padded_write_fixtures():
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the padded write scenario."""
    normal, edited = padded_images()
    f_edit = 'toypacket/padded_write/radio_pd_edit.tpimg'
    n_blocks = len(stream_blocks(compress(edited)))
    text = ('A live padded write of radio_pd_edit to a radio that holds radio_pd_normal (TP1A, firmware PD-1.0): the %d '
            'stream blocks go out as 80-byte padded frames, every other frame as a plain packet, then the read-back is '
            'equal.' % n_blocks)
    sessions = [('backup', 'read', d_read(normal)), ('write', 'write', d_padded_write(normal, edited)),
                ('read-back', 'read', d_read(edited))]
    out = {}
    for i, (session, path, rec) in enumerate(sessions, 1):
        out['success/%02d-%s.json' % (i, session)] = {
            'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
            'events': rec.events,
            'driver': {'scenario': 'success', 'session': session, 'path': path, 'image': f_edit, 'expect': 'ok',
                       'corrupt_at': None}}
    return out


def padded_write_files():
    files = {'toypacket/padded_write/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
             for k, v in padded_write_fixtures().items()}
    normal, edited = padded_images()
    files['toypacket/padded_write/radio_pd_normal.tpimg'] = normal
    files['toypacket/padded_write/radio_pd_edit.tpimg'] = edited
    return files


def diagnostic_fixtures():
    """-> {'<scenario>/01-diagnostic.json': transcript}."""
    out = {}
    for name, text, region, reported, events, expect in (
            ('region_1', 'A diagnostic read of region 1 (100 bytes, 4 chunk reads of at most 32 bytes): the blob is '
             'saved in the backup folder as a diagnostic blob.', 1, None, None, 'ok'),
            ('region_2', 'A diagnostic read of region 2 (40 bytes, 2 chunk reads): a region of a different size.', 2,
             None, None, 'ok'),
            ('size_over_max', 'The radio reports 129 bytes for region 1, above the declared maximum of 128: the run '
             'ends after the size answer, before any chunk read; nothing is saved.', 1, 129, None, 'machine-failed'),
            ('size_zero', 'The radio reports a size of 0 for region 1: the run ends after the size answer, before any '
             'chunk read; nothing is saved.', 1, 0, None, 'machine-failed'),
            ('undeclared_region', 'Region 9 is not declared by the pack: the driver ends with read-not-declared before '
             'anything is opened (the transcript has no event).', 9, None, [], 'read-not-declared')):
        rec = d_diagnostic(region, reported) if events is None else None
        driver = {'scenario': name, 'session': 'diagnostic', 'path': 'read', 'image': F_NORMAL, 'expect': expect,
                  'corrupt_at': None, 'region': region}
        if expect == 'ok':
            driver['blob'] = 'toypacket/diagnostic/region_%d.bin' % region
        out['%s/01-diagnostic.json' % name] = {
            'schema_version': SCHEMA_VERSION, 'description': '%s Session 1: diagnostic.' % text,
            'events': rec.events if rec else [], 'driver': driver}
    return out


def diagnostic_files():
    files = {'toypacket/diagnostic/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
             for k, v in diagnostic_fixtures().items()}
    for region in DIAG_REGIONS:
        files['toypacket/diagnostic/region_%d.bin' % region] = diagnostic_blob(region)
    return files


# ---- the record read (schema 0.3.20, P46): conformance/toypacket/record/<scenario>/01-record.json
# One request by id and sub-selector; the id is the table id and the sub-selector the entry id of the read-entry request.
# The declared records are id 1 (sub-selectors 0 and 1, at most 16 bytes), id 2 (sub-selector 1, 24) and id 3 (0, 16).
RECORD_AT = {(1, 0): (56, 16), (1, 1): (72, 16), (2, 1): (140, 20), (3, 0): (160, 12)}


def record_fixtures():
    """-> {'<scenario>/01-record.json': transcript}."""
    normal = radio_images()[0]
    out = {}
    for name, text, rid, sub, expect in (
            ('record_1_0', 'A record read of id 1, sub-selector 0: one request and one answer; nothing is saved.',
             1, 0, 'ok'),
            ('record_2_1', 'A record read of id 2, sub-selector 1 (a record of 20 bytes).', 2, 1, 'ok'),
            ('undeclared_id', 'Record id 9 is not declared: read-not-declared before anything is opened.', 9, 0,
             'read-not-declared'),
            ('undeclared_sub', 'Sub-selector 7 of record id 1 is not declared: read-not-declared before anything is '
             'opened.', 1, 7, 'read-not-declared')):
        rec = Recorder()
        driver = {'scenario': name, 'session': 'record', 'path': 'read', 'image': F_NORMAL, 'expect': expect,
                  'corrupt_at': None, 'id': rid, 'sub': sub}
        if expect == 'ok':
            at, n = RECORD_AT[(rid, sub)]
            record = normal[at:at + n]
            rec.send(entry_request(rid, sub))
            rec.recv(answer(RENTRY, bytes([rid]) + struct.pack('>H', sub) + bytes([len(record)]) + record))
            driver['record'] = record.hex()
        out['%s/01-record.json' % name] = {
            'schema_version': SCHEMA_VERSION, 'description': '%s Session 1: record.' % text,
            'events': rec.events, 'driver': driver}
    return out


def record_files():
    return {'toypacket/record/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
            for k, v in record_fixtures().items()}


# ---- the made-up Bluetooth model (schema 0.3.28, ADR 0037): conformance/toypacket/ble/<scenario>/
# The same messages of a record read and of the file export of file 0 as above, on a GATT link and on an RFCOMM serial
# port. 01-gatt.json is a packet transcript: one `send` event is one written value, one `recv` event is one notification
# or indication. The negotiated MTU is 23, so a value holds at most 20 bytes (the MTU minus 3): a frame is cut into
# consecutive slices and a reply or event spreads over several notifications. 01-stream.json is the same messages as a
# byte stream (RFCOMM): one `send` and one `recv` event per message. Unsolicited events (the entries of `events` in the
# protocol dictionary) sit between messages: never inside one. Every id, UUID and number is invented.
BLE_MTU = 23
BLE_EVENTS = {'link_alert': 0x7F01, 'level_note': 0x7F02}   # the command word of an event frame, at offset 3


def event_frame(event_id, level):
    return seal(struct.pack('>HB', BLE_EVENTS[event_id], level))


def ble_messages(recorded, events):
    """The messages [(kind, frame)] of a recording; `events` maps the index of a received message to the event frames
    that arrive before it: [(event id, level)]."""
    out, received = [], 0
    for e in recorded:
        if 'send' in e:
            out.append(('send', bytes.fromhex(e['send'])))
            continue
        for event_id, level in events.get(received, []):
            out.append(('event', event_frame(event_id, level)))
        out.append(('recv', bytes.fromhex(e['recv'])))
        received += 1
    return out


def ble_gatt_events(messages):
    """The packet transcript events: every message in slices of the MTU minus 3 bytes, a notification every 5 ms."""
    slice_len, now, out = BLE_MTU - 3, 0, []
    for kind, frame in messages:
        for a in range(0, len(frame), slice_len):
            if kind == 'send':
                out.append({'send': frame[a:a + slice_len].hex()})
            else:
                now += 5
                out.append({'recv': frame[a:a + slice_len].hex(), 'at': now})
    return out


def ble_stream_events(messages):
    now, out = 0, []
    for kind, frame in messages:
        if kind == 'send':
            out.append({'send': frame.hex()})
        else:
            now += 5
            out.append({'recv': frame.hex(), 'at': now})
    return out


def ble_fixtures():
    """-> {'<scenario>/01-gatt.json' and '<scenario>/01-stream.json': transcript}."""
    normal = radio_images()[0]
    at, n = RECORD_AT[(1, 0)]
    record = normal[at:at + n]
    rec = Recorder()
    rec.send(entry_request(1, 0))
    rec.recv(answer(RENTRY, bytes([1]) + struct.pack('>H', 0) + bytes([len(record)]) + record))
    scenarios = [
        ('record_1_0', 'A record read of id 1, sub-selector 0, over Bluetooth. Two events arrive before the answer.',
         rec.events, {0: [('link_alert', 3), ('level_note', 80)]}, {'session': 'record', 'id': 1, 'sub': 0,
                                                                     'record': record.hex()}),
        ('files_export_0', 'The export of file 0 over Bluetooth: the select request is written as two values. An event '
         'arrives before the count answer and one before the close answer.',
         f_session(index=0).events, {1: [('link_alert', 7)], 6: [('level_note', 20)]},
         {'session': 'files', 'index': 0, 'bytes': 'toypacket/files/entry_0.bin'}),
    ]
    out = {}
    for name, text, recorded, events, driver in scenarios:
        messages = ble_messages(recorded, events)
        meta = dict(driver, scenario=name, path='read', image=F_NORMAL, mtu=BLE_MTU,
                    events=[{'id': i, 'frame': event_frame(i, lv).hex()}
                            for k in sorted(events) for i, lv in events[k]])
        for file, kind, evs in (('01-gatt.json', 'packet', ble_gatt_events(messages)),
                                ('01-stream.json', 'stream', ble_stream_events(messages))):
            out['%s/%s' % (name, file)] = {
                'schema_version': SCHEMA_VERSION, 'kind': kind,
                'description': '%s %s' % (text, 'One value or notification per event (the MTU is %d).' % BLE_MTU
                                          if kind == 'packet' else 'RFCOMM: the same messages as a byte stream.'),
                'events': evs, 'driver': dict(meta, link='gatt' if kind == 'packet' else 'rfcomm')}
    return out


# The identify, read and write runs with the two events between messages (the report member `events`, results schema
# 0.1.20): conformance/toypacket/ble/<scenario>/<NN>-<session>-gatt.json and -stream.json, one pair per session. The
# `driver.events` of a file lists what arrives in that session, with the arrival time on that link's clock.
def ble_run_scenarios():
    """-> [(scenario, text, run, expect, [(session, path, recorded, {received index: [(event id, level)]}, ends)])]."""
    normal, edited = radio_images()[:2]
    two = {1: [('link_alert', 5)], 2: [('level_note', 40)]}
    return [
        ('identify_events', 'An identity read with two events.', 'identify', 'ok',
         [('identify', 'read', d_identify(normal).events, two, None)]),
        ('read_events', 'A plan read of radio_normal with two events.', 'read', 'ok',
         [('read', 'read', d_read(normal).events, two, None)]),
        ('read_events_failed', 'A plan read in which an event arrives and then the radio is gone.', 'read',
         'machine-failed',
         [('read', 'read', d_read(normal).events[:3], {}, ('link_alert', 9))]),
        ('write_events', 'A live write of radio_edit with an event in the backup and one in the read-back.', 'write',
         'ok',
         [('backup', 'read', d_read(normal).events, {1: [('link_alert', 11)]}, None),
          ('write', 'write', d_write(normal, edited).events, {}, None),
          ('read-back', 'read', d_read(edited).events, {2: [('level_note', 60)]}, None)]),
    ]


def ble_run_fixtures():
    out = {}
    for name, text, run, expect, sessions in ble_run_scenarios():
        for i, (session, path, recorded, events, ends) in enumerate(sessions, 1):
            messages = ble_messages(recorded, events)
            if ends:
                messages.append(('event', event_frame(*ends)))
            for link, kind, evs in (('gatt', 'packet', ble_gatt_events(messages)),
                                    ('rfcomm', 'stream', ble_stream_events(messages))):
                arrived, now = [], 0
                for what, frame in messages:
                    if what == 'send':
                        continue
                    parts = (len(frame) + BLE_MTU - 4) // (BLE_MTU - 3) if link == 'gatt' else 1
                    now += 5 * parts
                    if what == 'event':
                        ident = next(k for k, v in BLE_EVENTS.items() if v == int.from_bytes(frame[3:5], 'big'))
                        arrived.append({'session': session, 'id': ident, 'at_ms': now, 'hex': frame.hex()})
                if ends:
                    evs = evs + [{'disconnect': True}]
                file = '%s/%02d-%s-%s.json' % (name, i, session, 'gatt' if link == 'gatt' else 'stream')
                out[file] = {
                    'schema_version': SCHEMA_VERSION, 'kind': kind,
                    'description': '%s Session %d: %s, %s.' % (
                        text, i, session,
                        'one value or notification per event (the MTU is %d)' % BLE_MTU if link == 'gatt'
                        else 'RFCOMM: the same messages as a byte stream'),
                    'events': evs,
                    'driver': {'scenario': name, 'session': session, 'path': path, 'run': run, 'expect': expect,
                               'link': link, 'mtu': BLE_MTU,
                               'image': 'toypacket/proto/radio_edit.tpimg' if run == 'write' else None,
                               'events': arrived}}
    return out


def ble_files():
    return {'toypacket/ble/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
            for k, v in {**ble_fixtures(), **ble_run_fixtures()}.items()}


# The driver runs over a GATT link (ADR 0037 follow-up): conformance/toypacket/ble_driver/<scenario>/<NN>-<session>.json,
# packet transcripts for the fake GATT peer. The sessions are those of the USB driver scenarios of the same name (and one
# plan read), with every message cut into slices of at most the MTU minus 3 bytes. A session of one `disconnect` event is
# a failed open attempt.
BLE_DRIVER_SCENARIOS = ('identify', 'read', 'success', 'reconnect_then_read_back', 'firmware_mismatch',
                        'maintenance_identity', 'disconnect_during_write', 'read_back_mismatch')


def ble_slices(recorded):
    """The GATT packet events of a recording: `send` and `recv` events in slices, a notification every 5 ms; any other
    event is kept in its place."""
    slice_len, now, out = BLE_MTU - 3, 0, []
    for e in recorded:
        if 'send' not in e and 'recv' not in e:
            out.append(dict(e))
            continue
        kind = 'send' if 'send' in e else 'recv'
        frame = bytes.fromhex(e[kind])
        for a in range(0, len(frame), slice_len):
            part = {kind: frame[a:a + slice_len].hex()}
            if kind == 'recv':
                now += 5
                part['at'] = now
            out.append(part)
    return out


def ble_driver_fixtures():
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the driver scenarios over GATT."""
    usb = driver_fixtures()
    usb['read/01-read.json'] = {
        'description': 'A plan read of radio_normal. Session 1: read.', 'events': d_read(radio_images()[0]).events,
        'driver': {'scenario': 'read', 'session': 'read', 'path': 'read', 'image': F_NORMAL, 'expect': 'ok',
                   'corrupt_at': None}}
    out = {}
    for rel, doc in usb.items():
        if rel.split('/')[0] not in BLE_DRIVER_SCENARIOS:
            continue
        out[rel] = {
            'schema_version': SCHEMA_VERSION, 'kind': 'packet',
            'description': '%s Over GATT: one value or notification per event (the MTU is %d).'
                           % (doc['description'], BLE_MTU),
            'events': ble_slices(doc['events']), 'driver': dict(doc['driver'], link='gatt', mtu=BLE_MTU)}
    return out


def ble_driver_files():
    return {'toypacket/ble_driver/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
            for k, v in ble_driver_fixtures().items()}


# ---- the file-management session (schema 0.3.23, P42): conformance/toypacket/files/<scenario>/01-files.json
# A read-only session: open it in the read mode, ask for the number of files, ask for each entry (name and size), select a
# file by name, read it in chunks of 32 bytes addressed by chunk index, close. The three files are made up: 100, 64 and 0
# bytes. A delete or a write is refused by the driver before anything is opened (no event).
FILE_OPEN, FILE_COUNT, FILE_ENTRY, FILE_SELECT, FILE_READ, FILE_CLOSE = 0x5501, 0x5502, 0x5503, 0x5504, 0x5505, 0x5506
FILE_READ_MODE = 0x52
FILE_CHUNK = 32
FILES = [('alpha.dat', 100), ('beta.dat', 64), ('gamma.dat', 0)]


def file_content(index):
    return bytes((i * 7 + index * 13 + 5) % 251 for i in range(FILES[index][1]))


def f_session(index=None, listed=False, select_size=None, short_chunk=False, until=None):
    """The session of a file list (index None) or of the export of file `index`. `until` stops the recording after that
    many sent frames (a run that ended with a failure)."""
    rec = Recorder()
    sent = [0]

    def send(frame):
        sent[0] += 1
        rec.send(frame)

    def done():
        return until is not None and sent[0] >= until

    send(message(FILE_OPEN, FILE_READ_MODE))
    rec.recv(answer(FILE_OPEN))
    send(message(FILE_COUNT, NORMAL))
    rec.recv(answer(FILE_COUNT, bytes([len(FILES)])))
    if index is None:
        for i, (name, size) in enumerate(FILES):
            send(message(FILE_ENTRY, NORMAL, i))
            rec.recv(answer(FILE_ENTRY, bytes([i]) + struct.pack('>H', size) + ('%-12s' % name).encode('ascii')))
    elif index < len(FILES):
        name, size = FILES[index]
        send(message(FILE_ENTRY, NORMAL, index))
        rec.recv(answer(FILE_ENTRY, bytes([index]) + struct.pack('>H', size) + ('%-12s' % name).encode('ascii')))
        send(message(FILE_SELECT, NORMAL, 0, len(name), name.encode('ascii')))
        rec.recv(answer(FILE_SELECT, struct.pack('>H', size if select_size is None else select_size)))
        if select_size is None:
            data = file_content(index)
            for n, a in enumerate(range(0, size, FILE_CHUNK)):
                length = min(FILE_CHUNK, size - a)
                send(message(FILE_READ, NORMAL, n, length))
                chunk = data[a:a + length]
                rec.recv(answer(FILE_READ, struct.pack('>H', n) + (chunk[:-1] if short_chunk else chunk)))
                if short_chunk:
                    return rec
    else:
        return rec
    send(message(FILE_CLOSE, NORMAL))
    rec.recv(answer(FILE_CLOSE))
    return rec


def files_fixtures():
    """-> {'<scenario>/01-files.json': transcript}."""
    entries = [{'index': i, 'name': n, 'size': s} for i, (n, s) in enumerate(FILES)]
    out = {}
    for name, text, action, index, expect, rec_args in (
            ('list', 'The list of the three files: open in the read mode, the count, each entry, close.',
             'list', None, 'ok', {}),
            ('export_0', 'The export of file 0 (100 bytes): the entry, the select by name, four chunk reads of at most '
             '32 bytes addressed 0 to 3, close.', 'export', 0, 'ok', {'index': 0}),
            ('export_1', 'The export of file 1 (64 bytes, an exact multiple of the chunk size): two chunk reads.',
             'export', 1, 'ok', {'index': 1}),
            ('export_2', 'The export of file 2 (0 bytes): no chunk read.', 'export', 2, 'ok', {'index': 2}),
            ('index_out_of_range', 'File index 3 is above the count of 3: the run ends after the count answer, '
             'before any entry request.', 'export', 3, 'machine-failed', {'index': 3}),
            ('select_size_over_max', 'The select answer reports 300 bytes, above the declared maximum of 256: the run '
             'ends before any chunk read.', 'export', 0, 'machine-failed', {'index': 0, 'select_size': 300}),
            ('chunk_ends_early', 'The first chunk answer holds one byte less than asked: the run ends at the chunk '
             'step.', 'export', 0, 'machine-failed', {'index': 0, 'short_chunk': True}),
            ('refused_delete', 'A delete of a file is refused by the driver with file-change-refused before anything '
             'is opened (the transcript has no event).', 'delete', 0, 'file-change-refused', None),
            ('refused_write', 'A write of a file is refused by the driver with file-change-refused before anything is '
             'opened (the transcript has no event).', 'write', 0, 'file-change-refused', None)):
        rec = f_session(**rec_args) if rec_args is not None else None
        driver = {'scenario': name, 'session': 'files', 'path': 'read', 'image': F_NORMAL, 'expect': expect,
                  'corrupt_at': None, 'action': action}
        if action in ('export', 'delete', 'write'):
            driver['index'] = index
        if action == 'list':
            driver['entries'] = entries
        if expect == 'ok' and action == 'export':
            driver['bytes'] = 'toypacket/files/entry_%d.bin' % index
        out['%s/01-files.json' % name] = {
            'schema_version': SCHEMA_VERSION, 'description': '%s Session 1: files.' % text,
            'events': rec.events if rec else [], 'driver': driver}
    return out


def files_files():
    files = {'toypacket/files/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
             for k, v in files_fixtures().items()}
    for i in range(len(FILES)):
        files['toypacket/files/entry_%d.bin' % i] = file_content(i)
    return files


# ---- the device-info read (schema 0.3.21, P47): conformance/toypacket/device_info/<scenario>/
# Each record that the declared entries need is read in a session of its own (NN-record.json, unredacted, for replay).
# `expected.json` holds the output without and with include-private, computed here from the declaration in
# packs/toypacket/spec/protocol.json and the made-up record table below (a twin of the fake radio's table).
# `redacted/NN-record.json` is the transcript that a recorder must write: the bytes of the private entries are the
# placeholder byte 0x2a, each span is a redaction of kind `private`.
PLACEHOLDER = 0x2a
DEVICE_INFO_TABLE = {   # (table, entry): the made-up record
    (1, 4): b'TPDEVICE' + bytes([0x01, 0x02]) + b'SN4711',
    (2, 5): 'Toy'.encode('utf-16-le').ljust(12, b'\0') + 'Mx Owl'.encode('utf-16-le'),
    (3, 6): bytes([0x03, 0x02, 0x01, 0x00, 0xa1, 0xb2, 0xc3, 0xd4]) + bytes(8),
}


def device_info_decl():
    d = json.loads((ROOT / 'packs' / PACK / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    return d['device_info']


def decode_info(entry, record):
    """The value of one entry from the record bytes (twin of the decoding in rigpack-proto)."""
    raw = record[entry['offset']:entry['offset'] + entry['length']]
    assert len(raw) == entry['length'], entry['name']
    if entry['type'] == 'text':
        if entry['encoding'] == 'ascii':
            return raw.split(b'\0', 1)[0].decode('ascii')
        units = [raw[i:i + 2] for i in range(0, len(raw), 2)]
        kept = []
        for u in units:
            if u == b'\0\0':
                break
            kept.append(u)
        return b''.join(kept).decode('utf-16-le')
    if entry['type'] == 'uint':
        return int.from_bytes(raw, entry['order'])
    return raw.hex()


def device_info_result(record_of, include_private):
    decl = device_info_decl()
    entries, left_out = [], []
    for e in decl['entries']:
        private = bool(e.get('private'))
        if private and not include_private:
            left_out.append(e['name'])
            continue
        entries.append({'name': e['name'], 'type': e['type'], 'value': decode_info(e, record_of[(e['id'], e['sub'])]),
                        'private': private})
    return {'pack': PACK, 'model': 'TP1A', 'entries': entries, 'left_out': left_out}


def device_info_records():
    """The distinct records (table, entry) in declaration order."""
    out = []
    for e in device_info_decl()['entries']:
        if (e['id'], e['sub']) not in out:
            out.append((e['id'], e['sub']))
    return out


def redact_record_events(events, table, entry):
    """The events of one record session with the private bytes replaced, and the redactions of kind private."""
    decl = device_info_decl()
    spans = [(e['name'], decl['answer_offset'] + e['offset'], e['length']) for e in decl['entries']
             if e.get('private') and (e['id'], e['sub']) == (table, entry)]
    out, redactions = [], []
    for i, ev in enumerate(events):
        if 'recv' in ev and spans:
            frame = bytearray.fromhex(ev['recv'])
            for name, off, n in spans:
                frame[off:off + n] = bytes([PLACEHOLDER]) * n
                redactions.append({'key': name, 'kind': 'private', 'event': i, 'offset': off, 'size': n})
            ev = dict(ev, recv=bytes(frame).hex())
        out.append(ev)
    return out, redactions


def device_info_session(table, entry, record, short=None):
    rec = Recorder()
    rec.send(entry_request(table, entry))
    data = record if short is None else record[:short]
    rec.recv(answer(RENTRY, bytes([table]) + struct.pack('>H', entry) + bytes([len(data)]) + data))
    return rec.events


def device_info_files():
    out = {}

    def dump(path, value):
        out['toypacket/device_info/' + path] = (json.dumps(value, indent=1, sort_keys=True) + '\n').encode('utf-8')

    for scenario, short in (('ok', None), ('short_answer', 9)):
        for n, (table, entry) in enumerate(device_info_records(), 1):
            cut = short if (short is not None and n == 1) else None
            events = device_info_session(table, entry, DEVICE_INFO_TABLE[(table, entry)], cut)
            driver = {'scenario': scenario, 'session': 'record', 'path': 'read', 'image': F_NORMAL,
                      'id': table, 'sub': entry, 'expect': 'ok'}
            text = ('A device-info session: record %d sub %d, one request and one answer%s.'
                    % (table, entry, ' (a short answer)' if cut else ''))
            dump('%s/%02d-record.json' % (scenario, n), {
                'schema_version': SCHEMA_VERSION, 'description': text, 'events': events, 'driver': driver})
            red, spans = redact_record_events(events, table, entry)
            doc = {'schema_version': SCHEMA_VERSION, 'description': text + ' Private bytes redacted.',
                   'events': red}
            if spans:
                doc['redactions'] = spans
            dump('%s/redacted/%02d-record.json' % (scenario, n), doc)
    dump('ok/expected.json', {
        'description': 'The output of the device-info read of the ok scenario, without and with include-private.',
        'without_private': device_info_result(DEVICE_INFO_TABLE, False),
        'with_private': device_info_result(DEVICE_INFO_TABLE, True)})
    dump('short_answer/expected.json', {
        'description': 'The first record answers with 9 bytes: the entry that needs byte 10 is named in the error.',
        'error_contains': 'info.revision'})
    return out


# ---------------------------------------------------------------------------------------------- lookup cases
# The lookup cases of both synthetic packs (conformance/<pack>/lookup/, lookup_case.schema.json, ADR 0031). The
# expected results come from this twin of the lookup rules, which reads the packs' dictionary files, and from the
# reference gate twin (tools/protocol_gate.py) for the verdicts of a frame under the empty session. They never come
# from the Rust code under test.
LOOKUP_PACKS = {'toyclone': 'TC-1 (toyclone, synthetic)', 'toypacket': 'TP-1 (toypacket, synthetic)'}
LOOKUP_FILES = ('fields', 'enums', 'check', 'protocol', 'conversion', 'normalisation', 'undecoded', 'version')
LOOKUP_IDENTIFIERS = {('check', 'rules'): 'code', ('protocol', 'opt_ins'): 'id', ('protocol', 'read_allowlist'): 'id',
                      ('protocol', 'write_set'): 'id', ('protocol', 'deny'): 'id', ('version', 'models'): 'code'}


def lookup_entries(packs):
    """(pack, file stem, section, entry) in the order of the lookup rules: packs as given, files in the fixed order,
    sections alphabetically, entries in array order."""
    for pack in packs:
        for stem in LOOKUP_FILES:
            path = ROOT / 'packs' / pack / 'spec' / (stem + '.json')
            if not path.exists():
                continue
            top = json.loads(path.read_text(encoding='utf-8'))
            for section in sorted(k for k, v in top.items()
                                  if isinstance(v, list) and all(isinstance(x, dict) for x in v)):
                for entry in top[section]:
                    yield pack, stem, section, entry


def lookup_limit(limit):
    return 50 if limit is None else max(1, min(200, limit))


def twin_lookup(packs, key, limit=None):
    want = key.strip().lower()
    hits = []
    for pack, stem, section, e in lookup_entries(packs):
        names = [e.get('key'), e.get(LOOKUP_IDENTIFIERS.get((stem, section), ''))]
        if any(isinstance(n, str) and n.lower() == want for n in names):
            hits.append({'dictionary': '%s/%s' % (pack, stem), 'section': section, 'entry': e})
    return {'count': len(hits), 'entries': hits[:lookup_limit(limit)]}


def twin_search(packs, query, limit=None):
    words = [w.lower() for w in query.split()]
    hits = []
    for pack, stem, section, e in lookup_entries(packs):
        ident = e.get(LOOKUP_IDENTIFIERS.get((stem, section), ''))
        parts = [x for x in (e.get('key'), ident, e.get('name'), e.get('doc')) if isinstance(x, str)]
        text = '\n'.join(parts).lower()
        if all(w in text for w in words):
            hits.append({'dictionary': '%s/%s' % (pack, stem), 'section': section,
                         'key': e.get('key') or ident or '', 'doc': e.get('doc') if isinstance(e.get('doc'), str) else ''})
    shown = hits[:lookup_limit(limit)]
    return {'total': len(hits), 'shown': len(shown), 'hits': shown}


def twin_spec_version(packs):
    versions = json.loads((ROOT / 'spec' / 'schema' / 'versions.json').read_text(encoding='utf-8'))['schemas']
    api = json.loads((ROOT / 'spec' / 'dictionary' / 'binding_api.json').read_text(encoding='utf-8'))
    cargo = (ROOT / 'Cargo.toml').read_text(encoding='utf-8').split('[workspace.package]', 1)[1]
    kit_version = [l for l in cargo.splitlines() if l.startswith('version')][0].split('"')[1]
    rows = []
    for pack in packs:
        fields = json.loads((ROOT / 'packs' / pack / 'spec' / 'fields.json').read_text(encoding='utf-8'))
        rows.append({'id': pack, 'display_name': LOOKUP_PACKS[pack], 'schema_version': fields['schema_version'],
                     'spec_version': fields['spec_version']})
    return {'kit_version': kit_version, 'binding_api_version': api['schema_version'],
            'schemas': {n: row['version'] for n, row in versions.items()}, 'packs': rows}


def twin_verdict(decision):
    """The GateVerdict of a decision of the reference gate twin."""
    out = {'verdict': 'admitted', 'reason': 'admitted', 'rule': None, 'opt_in': None, 'bound': None}
    if decision['decision'] == 'admit':
        assert not decision['refinement'], 'a case must not rest on a refinement'
        out['rule'] = decision['entry']
        return out
    out['verdict'] = 'denied'
    kind = decision['refusal']
    out['reason'] = {'denied': 'deny'}.get(kind, kind)
    out['rule'] = decision.get('deny') or decision.get('entry')
    out['opt_in'] = decision.get('opt_in')
    out['bound'] = decision.get('bound')
    return out


def lookup_cases(pack, frames, step_key):
    """-> {relative path: bytes} of conformance/<pack>/lookup/. The cases run against a kit of this pack alone and against a kit of both packs alike: every lookup names the pack
    in its options, and a spec_version result is reduced to the entry of the pack. `frames` maps the case tag (admitted, denied, opt_in,
    not_admitted) to a hex frame; `step_key` is a key of a protocol step or framing of the pack."""
    one = [pack]
    proto = json.loads((ROOT / 'packs' / pack / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    out = {}

    def case(name, text, covers, fn, args, options, result=None, error=None):
        d = {'name': name, 'description': text, 'pack': pack, 'call': {'fn': fn, 'args': args, 'options': options},
             'expect': {'kind': 'error', 'error': error} if error else {'kind': 'result', 'result': result},
             'covers': covers, 'schema_version': '1.0.0'}
        out['%s/lookup/%s.json' % (pack, name)] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False)
                                                   + '\n').encode('utf-8')

    ident = 'rd_ident'
    case('lookup_hit', 'A gate rule id is found in the protocol dictionary of the pack.', ['lookup-hit', 'identifier'],
         'dict_lookup', [ident], {'pack': pack}, twin_lookup(one, ident))
    case('lookup_case_insensitive', 'The key matches whatever its case.', ['lookup-hit'], 'dict_lookup',
         [ident.upper()], {'pack': pack}, twin_lookup(one, ident))
    case('lookup_miss', 'An unknown key gives no entries and no error.', ['lookup-miss'], 'dict_lookup',
         ['no-such-key-anywhere'], {'pack': pack}, twin_lookup(one, 'no-such-key-anywhere'))
    case('lookup_rule_code', 'A check rule code is an identifier of the rules section: the code and the rules match.',
         ['identifier', 'limit-clamp'], 'dict_lookup', ['structure'], {'limit': 0, 'pack': pack},
         twin_lookup(one, 'structure', 0))
    case('lookup_pack_filter', 'The pack option restricts the lookup to the dictionaries of one pack.',
         ['pack-filter'], 'dict_lookup', ['structure'], {'pack': pack, 'limit': 3},
         twin_lookup(one, 'structure', 3))
    case('lookup_empty_key', 'An empty key is a request error.', ['empty-key'], 'dict_lookup', ['  '], {'pack': pack},
         error='request')
    case('lookup_unknown_pack', 'An unknown pack id is a request error.', ['unknown-pack'], 'dict_lookup',
         [ident], {'pack': 'no-such-pack'}, error='request')
    case('search_words', 'A search needs every word of the query.', ['search-words'], 'dict_search',
         ['read frame'], {'limit': 5, 'pack': pack}, twin_search(one, 'read frame', 5))
    case('search_limit_clamp', 'A limit above 200 is clamped to 200.', ['limit-clamp', 'search-words'],
         'dict_search', ['the'], {'limit': 500, 'pack': pack}, twin_search([pack], 'the', 500))
    case('search_no_words', 'A query without words is a request error.', ['empty-key'], 'dict_search', [' '], {'pack': pack},
         error='request')
    case('search_unknown_pack', 'An unknown pack id is a request error.', ['unknown-pack'], 'dict_search',
         ['ident'], {'pack': 'no-such-pack'}, error='request')
    case('spec_version', 'The versions of the kit, the schemas and the pack (the list of packs is reduced to this pack).', ['spec-version'], 'spec_version',
         [], {}, twin_spec_version(one))
    keys = {e['key']: e for section in ('steps', 'items', 'framings') for e in proto.get(section, [])}
    case('describe_key', 'A key of a protocol step or framing gives its entry and no verdicts.', ['describe-key'],
         'command_describe', [pack, step_key], {}, {'pack': pack, 'code': step_key, 'command': keys[step_key]})
    for tag, frame in frames.items():
        paths = {}
        for path in ('read', 'write'):
            paths[path + '_path'] = twin_verdict(protocol_gate.Gate(proto, path, [], None, {}).check(bytes.fromhex(frame)))
        cover = {'admitted': 'describe-admitted', 'denied': 'describe-denied', 'opt_in': 'describe-opt-in',
                 'not_admitted': 'describe-not-admitted'}[tag]
        result = {'pack': pack, 'code': frame, 'command': None}
        result.update(paths)
        case('describe_' + tag, 'The verdicts of both gates for a frame, under the empty session (%s).' % tag,
             [cover], 'command_describe', [pack, frame], {}, result)
    case('describe_unknown_pack', 'An unknown pack id is a request error.', ['unknown-pack'], 'command_describe',
         ['no-such-pack', step_key], {}, error='request')
    case('describe_unknown_key', 'Neither a key nor a hex frame is a request error.', ['unknown-key'],
         'command_describe', [pack, 'no-such-key'], {}, error='request')
    case('describe_empty', 'An empty frame is a request error.', ['empty-key'], 'command_describe', [pack, ''], {},
         error='request')
    return out


# ---------------------------------------------------------------------------------------------- port cases
# The port cases of both synthetic packs (conformance/<pack>/ports/, port_case.schema.json, ADR 0031 step 2). The
# expected results come from this twin of the port rules and of the link settings, which reads the packs' protocol
# dictionaries; never from the Rust code under test. A toyclone case runs over the kit of both packs, in this order
# (its first-pack-wins case needs both); a toypacket case names its own pack only, because toypacket's integration
# tier does not have toyclone, and its results are the same over the larger kit of a product (no toyclone rule
# matches a toypacket port).
PORT_KIT = ['toyclone', 'toypacket']
PORT_UNCLASSIFIED = 'no pack has a rule for this port'


def port_protocol(pack):
    return json.loads((ROOT / 'packs' / pack / 'spec' / 'protocol.json').read_text(encoding='utf-8'))


def port_rule_matches(match, port):
    """Every key of the match must hold; ids are compared case-insensitively, the name pattern on the whole name."""
    import re
    for key in ('usb_vendor', 'usb_product'):
        if key in match and (port.get(key) is None or port[key].lower() != match[key].lower()):
            return False
    if 'name_pattern' in match and re.fullmatch(match['name_pattern'], port['name'], re.S) is None:
        return False
    if 'description_contains' in match:
        d = port.get('description')
        if d is None or match['description_contains'].strip().lower() not in d.lower():
            return False
    return True


def twin_classify(packs, ports):
    out = []
    for port in ports:
        hits = []
        for pack in packs:
            for rule in port_protocol(pack).get('ports', []):
                if port_rule_matches(rule['match'], port):
                    hits.append((pack, rule))
                    break
        cls, reason = ('unclassified', PORT_UNCLASSIFIED) if not hits else (hits[0][1]['class'], hits[0][1]['reason'])
        out.append({'name': port['name'], 'class': cls, 'offered': cls in ('programming', 'candidate'),
                    'reason': reason, 'packs': [p for p, _ in hits]})
    return out


def twin_link_settings(pack):
    t = port_protocol(pack)['transport']
    proto = port_protocol(pack)
    bauds = list(proto['rate_search']['rates']) if 'rate_search' in proto else [t['rate']]
    if 'rate_change' in proto and proto['rate_change']['rate'] not in bauds:
        bauds.append(proto['rate_change']['rate'])
    return {'pack': pack, 'default_baud': t['rate'], 'allowed_bauds': bauds, 'data_bits': t['data_bits'],
            'parity': t['parity'], 'stop_bits': t['stop_bits'], 'flow_control': t.get('flow_control', 'none'),
            'details': {'inter_frame_ms': t['inter_frame_ms']}}


def port_cases(pack):
    """-> {relative path: bytes} of conformance/<pack>/ports/."""
    out = {}
    kit = PORT_KIT if pack == 'toyclone' else ['toypacket']

    def case(name, text, covers, fn, arg, result=None, error=None):
        d = {'name': name, 'description': text, 'kit': kit, 'call': {'fn': fn, 'args': [arg]},
             'expect': {'kind': 'error', 'error': error} if error else {'kind': 'result', 'result': result},
             'covers': covers, 'schema_version': '1.0.0'}
        out['%s/ports/%s.json' % (pack, name)] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False)
                                                  + '\n').encode('utf-8')

    def classify(name, text, covers, ports):
        case(name, text, covers, 'classify_ports', ports, result=twin_classify(kit, ports))

    clone_rule = port_protocol('toyclone')['ports'][0]['match']
    packet_rule = port_protocol('toypacket')['ports'][0]['match']
    if pack == 'toyclone':
        classify('ports_programming', 'The ids of the toyclone rule, in capitals, class the port as programming, offered.',
                 ['class-programming', 'offered'],
                 [{'name': 'toy-port0', 'kind': 'usb', 'usb_vendor': clone_rule['usb_vendor'].upper(),
                   'usb_product': clone_rule['usb_product']}])
        classify('ports_first_pack_wins', 'A port both packs match gets the class of the first pack and lists both.',
                 ['first-pack-wins', 'class-programming'],
                 [{'name': 'toy-modem7', 'usb_vendor': clone_rule['usb_vendor'], 'usb_product': clone_rule['usb_product'],
                   'description': 'The Toy Modem'}])
        classify('ports_vendor_alone_is_not_enough', 'The match keys combine with AND: the vendor alone matches nothing.',
                 ['unclassified'], [{'name': 'toy-port1', 'usb_vendor': clone_rule['usb_vendor']}])
        classify('ports_keep_the_input_order', 'The result has the order of the input, and an unclassified port is not offered.',
                 ['class-programming', 'class-excluded', 'unclassified', 'offered'],
                 [{'name': 'z-last', 'usb_vendor': clone_rule['usb_vendor'], 'usb_product': clone_rule['usb_product']},
                  {'name': 'toy-modem2', 'description': 'toy MODEM on a toy board'},
                  {'name': 'a-first'}])
        case('link_settings_toyclone', 'The serial settings of toyclone come from its protocol dictionary.',
             ['link-settings'], 'link_settings', 'toyclone', result=twin_link_settings('toyclone'))
    else:
        classify('ports_excluded', 'A name and a description that match the toypacket rule class the port as excluded.',
                 ['class-excluded'],
                 [{'name': 'toy-modem3', 'kind': 'unknown', 'description': packet_rule['description_contains'].upper()}])
        classify('ports_name_alone_is_not_enough', 'The name pattern without the description matches nothing.',
                 ['unclassified'], [{'name': 'toy-modem4'}])
        classify('ports_unclassified', 'A port that no rule matches is unclassified, not offered, with no pack.',
                 ['unclassified'], [{'name': 'plain-port', 'kind': 'pci'}])
        classify('ports_empty_list', 'An empty list of ports gives an empty list.', ['unclassified'], [])
        case('ports_empty_name', 'A port without a name is a request error.', ['request-error'], 'classify_ports',
             [{'name': ''}], error='request')
        case('ports_malformed_vendor', 'A usb_vendor that is not 4 hex digits is a request error.', ['request-error'],
             'classify_ports', [{'name': 'x', 'usb_vendor': '12'}], error='request')
        case('ports_not_a_list', 'Ports that are not a list are a request error.', ['request-error'], 'classify_ports',
             {'name': 'x'}, error='request')
        case('link_settings_unsupported', 'A pack without a serial transport has no link settings.', ['unsupported'],
             'link_settings', 'toypacket', error='unsupported')
        case('link_settings_unknown_pack', 'An unknown pack id is a request error.', ['unknown-pack'],
             'link_settings', 'no-such-pack', error='request')
    return out
