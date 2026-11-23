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
    container (.tpc): header (16): TPKC, u16le version, u32le body length, u32le image length, u16le sum of the body;
      body: the image compressed (control byte c: below 0x80 = c+1 literal bytes follow; 0x80 to 0xFE = c-0x80+3
      copies of the next byte; the canonical encoding is greedy with repeats of 3 to 129 bytes and literals of at most
      128), then XORed with the repeating key 5a c3 17 9e 2d.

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
    mutant('off_grid_dwell', '.tpimg', 'tp_image', 'image_a_basic', edit(a, ch_at + 16 + 14, struct.pack('<H', 7)),
           'the dwell of channel 1 is 70 ms, off the 20 ms grid',
           [finding('value', 'field_value', ch_at + 16 + 14, 'tp_image.channels', 'dwell 70 ms off grid')])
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
    files.update(radio_files())
    files.update(driver_files())
    return files


# ---------------------------------------------------------------------------------------------- the radio side

SYNC, SEL = 0xA5, 0x7A
ENTER, LEAVE, IDENT, READ, RENTRY, ANNOUNCE, WRITE, CLOCK = 0x5001, 0x5002, 0x5003, 0x5101, 0x5102, 0x5201, 0x5202, 0x5301
PROGRAMMING, MAINTENANCE, NORMAL, UNSAFE_LEAVE = 0x50, 0x4D, 0x00, 0xEE
PASSWORD = b'tp-pw1'
IMAGE_SIZE, BLOCK = 172, 64
STEP_TIMEOUT = {'enter': 500, 'ident': 500, 'read_block': 800, 'read_entry': 800, 'announce': 800,
                'write_block': 800, 'leave': 1500}
PROTO_SCHEMA_VERSION = '0.1.0'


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
    out.append(('boundary', message(ENTER, PROGRAMMING, 0, 24, bytes(24))))
    out.append(('boundary', message(ENTER, PROGRAMMING, 0, 25, bytes(25))))
    out.append(('boundary', message(ENTER, PROGRAMMING, 0, 0)))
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
    return out


def gate_corpus():
    proto = json.loads((ROOT / 'packs' / 'toypacket' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    gates = [(c['name'], protocol_gate.Gate(proto, c['path'], c['opt_ins'], c['target'], c['bounds']))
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
                       ('radio_maint_edit', maint_edited)):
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


def d_read(image, maintenance=False):
    """The backup or read-back session: enter, ident, the read blocks, leave (or only enter and ident)."""
    rec = Recorder()
    if maintenance:
        head_events(rec, image, maintenance=True)
        return rec
    read_events(rec, image)
    rec.send(message(LEAVE, NORMAL))
    rec.recv(answer(LEAVE))
    return rec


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


def d_gone():
    rec = Recorder()
    rec.disconnect()
    return rec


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
    out = {}
    for name, text, expect, sessions in scenarios:
        for i, (session, path, rec) in enumerate(sessions, 1):
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                'events': rec.events,
                'driver': {'scenario': name, 'session': session, 'path': path, 'image': f_edit, 'expect': expect,
                           'corrupt_at': DRIVER_CORRUPT_AT if expect == 'readback-mismatch' else None},
            }
    return out


def driver_files():
    return {'toypacket/driver/' + k: (json.dumps(v, indent=1, sort_keys=True) + '\n').encode('utf-8')
            for k, v in driver_fixtures().items()}
