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
                 7 has no name), 13 power (0 to 3), 14 u16le dwell (x10 ms, at most 5000 ms)
      zone:      spec size 20: 0 UTF-16LE name (16 bytes, space padded), 16 members, 17 first channel, 18 bit 0
                 locked, 19 depth (0 to 8)
      settings:  size 12: 0 BCD pin (secret), 2 volume (0 to 15), 3 language (0 en 1 de 2 fr), 4 UTF-16LE label
                 (8 bytes, space padded)
      The size of a record in a file may differ from the spec's. A field that does not lie completely inside the
      size is not decoded; the bytes of it that exist, and the bytes behind the spec's record, stay in unknown_hex.
    container (.tpc): header (16): TPKC, u16le version, u32le body length, u32le image length, u16le sum of the body;
      body: the image compressed (control byte c: below 0x80 = c+1 literal bytes follow; 0x80 to 0xFE = c-0x80+3
      copies of the next byte; the canonical encoding is greedy with repeats of 3 to 129 bytes and literals of at most
      128), then XORed with the repeating key 5a c3 17 9e 2d.
"""
import hashlib
import json
import struct

RADIO = 'TP-1'
PACK = 'toypacket'
SCHEMA_VERSION = '0.1.0'
KEY = bytes.fromhex('5ac3179e2d')
HEAD = 32
ENTRY = 8
TABLE_IDS = {'channels': 1, 'zones': 2, 'settings': 3}
SPEC_SIZE = {'channels': 16, 'zones': 20, 'settings': 12}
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


def container_bytes(image, version, stream=None, checksum_delta=0):
    stream = compress(image) if stream is None else stream
    body = xor(stream)
    head = b'TPKC' + struct.pack('<HIIH', version, len(body), len(image), (sum(body) + checksum_delta) & 0xFFFF)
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


def record_bytes(table, item, size):
    """The bytes of one record of `size` bytes: the fields that fit, then the kept tail."""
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
                extras[('%s.%d.unknown_hex' % (name, i)) if name != 'settings' else 'settings.unknown_hex'] = r
        if name == 'settings':
            doc['settings'] = docs[0]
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
            'image_c_narrow': c_narrow}


# ---------------------------------------------------------------------------------------------- documents

def detect_doc(data, fmt, model):
    return {'pack': PACK, 'format': fmt, 'layout': 'main', 'radio': RADIO, 'size': len(data), 'model': model,
            'model_status': MODELS[model] if model else None}


def finding(code, rule, offset, region, message):
    return {'code': code, 'severity': SEVERITY[code], 'rule': rule, 'offset': offset, 'region': region,
            'message': message}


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
    mutant('dir_unknown_table', '.tpimg', 'tp_image', 'image_a_basic', edit(a, entry_at(0), bytes([9])),
           'the first entry names the table id 9',
           [finding('tp-directory', 'tp_directory', entry_at(0), 'tp_image.directory', 'unknown table')])
    ch_at = HEAD + 3 * ENTRY
    st_at = ch_at + 4 * 16 + 2 * 20
    mutant('enum_out_of_range', '.tpimg', 'tp_image', 'image_a_basic', edit(a, ch_at + 16 + 12, bytes([5])),
           'the mode code of channel 1 is 5, outside the table',
           [finding('value', 'field_value', ch_at + 16 + 12, 'tp_image.channels', 'mode code 5')])
    mutant('range_out_of_bounds', '.tpimg', 'tp_image', 'image_a_basic', edit(a, st_at + 2, bytes([99])),
           'the volume is 99, above its range',
           [finding('value', 'field_value', st_at + 2, 'tp_image.settings', 'volume 99')])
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
    return files
