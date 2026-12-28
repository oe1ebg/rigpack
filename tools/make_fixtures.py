#!/usr/bin/env python3
"""Generate the synthetic conformance fixtures (SPEC R11): `conformance/toyclone/`, `conformance/toypacket/` (made by
tools/make_fixtures_toypacket.py) and `conformance/MANIFEST.json`.

Everything is invented here: the made-up radio TC-1, its callsign-free channel names, frequencies and codes. The bytes
are built from the facts below, in Python, and the expected documents are built from the same description of the
content, NOT by calling the Rust codec, so the codec and this generator check each other. The output is
deterministic: no clock, no randomness (SOURCE_DATE_EPOCH is set to a fixed value anyway), no zlib compressor (the
b64z form uses zlib stored blocks, whose bytes are the same on every platform).

    make_fixtures.py            write conformance/
    make_fixtures.py --check    regenerate in a temporary directory and compare with conformance/ (exit 1 on a difference)
    make_fixtures.py --out DIR  write into DIR instead of conformance/

The driver transcripts (conformance/toyclone/driver/) are one directory per scenario of the driver, with one transcript
per line the driver opens, in order.

The gate corpus (conformance/toyclone/gate/corpus.json) holds frames of five classes, made with a fixed-seed
generator of its own (not Python's random module, so the bytes are the same on every Python), under several gate
configurations, each with the decision of the reference twin tools/protocol_gate.py over the pack's protocol.json.
The vendor corpus (conformance/toyclone/gate/vendor_corpus.json) does the same for USB vendor control requests against
the pack's vendor_control table (ADR 0015).

The layout of the files (the same facts as packs/toyclone/spec/, written down a second time on purpose):

    image, layout a (1734 bytes), layout b (3334 bytes):
      0 header (24)  24 bitmaps (26)  50 settings (24)  74 settings copy (24)  98 channels (100 x 16 or 32)
      then reserved (8, zero), spare (16, unused), vendor (12, unknown)
    container (.tcx): header (20), info (8), blob (160), settings mirror (24: the settings of the embedded image, stored
      a second time), image, u16 little-endian sum of all bytes before it
      info: 0 u16le load length (the size of the image), 2 u16le save count, 4 state (1 radio_read, 2 new_file), 5 zero (3)
    banner file (.tcb): banner (12): TCBN, the CRC-32 of everything after the banner followed by the constant suffix
      of the pack's fields dictionary (not stored), as 8 upper-case hex digits; values (2): 0 s8 trim (half steps: the
      document shows raw / 2), 1 u8 hold (raw 0 is the text off, else raw x 10); then the image verbatim
    linked file (.tcl, 82 bytes): header (8): TCLK, model code; words (8): u32le gain, u32le step; words copy (8): the
      words with each 4-byte element reversed (this copy is the authoritative side); block (12): text note, padded
      with spaces; block head (4): the first 4 bytes of the block; four slots (8 each): u8 in-use flag, u8 next,
      u8 previous, u8 own number, 4-byte text label; four tags (2 each): the first 2 characters of each label;
      trailer (2): u16le pin (a secret).
      The slot numbers of the links are stored plus 1. Model TC1A regenerates the links (the next and previous live
      slot in slot order, wrapping; 0 for a slot that is not live; the own number of every slot); TC1B keeps them.
    zones file (.tcz, 26 bytes): header (11): TCZN, model code, u8 region code, u16le pin (a secret); three zones (5 each): u8 band, four u8
      levels. The region code chooses how band and levels are coded (fields schema 0.1.16, value_select): region 0 the
      stored value is an index of the names low, mid, top; region 1 the document shows the stored value plus 100;
      region 2 the document shows the stored value plus 100 as one of the names alpha, beta, gamma (the number when
      the table lacks it). A region code other than 0, 1 and 2 has no coding.
"""
import argparse
import binascii
import hashlib
import json
import os
import pathlib
import struct
import sys
import tempfile
import zlib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import protocol_gate  # noqa: E402  (the reference twin decides the gate corpus)
import make_fixtures_toypacket  # noqa: E402  (the second synthetic pack: conformance/toypacket/)
import make_fixtures_pcapng  # noqa: E402  (pcapng export of a toyclone session: conformance/toyclone/capture_export/)
import make_fixtures_captures  # noqa: E402  (foreign captures of toyclone reads: conformance/toyclone/capture_import/)

ROOT = pathlib.Path(__file__).resolve().parents[1]
os.environ['SOURCE_DATE_EPOCH'] = '1700000000'

SCHEMA_VERSION = '1.0.0'
RADIO = 'TC-1'
PACK = 'toyclone'
HDR, BMP, SET, SLOTS = 24, 26, 24, 100
OFF_HDR, OFF_BMP, OFF_SET = 0, 24, 50
OFF_COPY, OFF_CH = 74, 98
CHAN = {'a': 16, 'b': 32, 'c': 32}
SPARE = {'a': 16, 'b': 16, 'c': 20}
# layout c (made up): the first REVERSE_FIRST channel records are stored in reverse logical order
REVERSE_FIRST = 5
CON_HDR, INFO, BLOB, MIRROR = 20, 8, 160, 24
OFF_MIRROR = CON_HDR + INFO + BLOB  # 188
IMG_BASE = OFF_MIRROR + MIRROR  # 212
BAN_HDR, BAN_VAL = 12, 2
BAN_BASE = BAN_HDR + BAN_VAL  # 14
STATE = {'radio_read': 1, 'new_file': 2}
PLACEHOLDER = b'<empty>\xff'
VENDOR_SEEN = bytes.fromhex('00112233445566778899aabb')

MODES = ['FM', 'NFM', 'AM', 'USB', 'LSB']
TONE_MODES = ['off', 'tone', 'tsql', 'dcs']
TONES = ['none', '67.0', '71.9', '74.4', '77.0', '88.5', '100.0', '123.0']
BACKLIGHTS = ['off', 'low', 'high']
MODELS = {'TC1A': ('a', 'verified'), 'TC1B': ('b', 'verified'), 'TC1C': ('b', 'unverified'),
          'TC1E': ('a', 'verified'), 'TC1F': ('a', 'unverified')}
FIRMWARES = ('1.00', '1.01', '1.10')
# the made-up container info of the fixtures: (save count, state)
CONTAINER_INFO = {'container_a': (7, 'radio_read'), 'container_b': (258, 'new_file')}

# severities and codes of the rules of packs/toyclone/spec/check.json
SEVERITY = {
    'structure': 'error', 'unknown-bytes': 'error', 'known-undecoded': 'warning', 'value': 'error',
    'unknown-version': 'error', 'unverified-model': 'warning', 'unknown-model': 'warning',
    'bad-checksum': 'error', 'bitmap-inconsistent': 'warning', 'bad-load-length': 'error',
}
# rules whose severity is not the one of their code: the two rules of the linked file are warnings
RULE_SEVERITY = {'tc_linked_copy': 'warning', 'tc_links': 'warning'}


def layout_geometry(layout):
    ch_end = OFF_CH + CHAN[layout] * SLOTS
    return {'reserved': ch_end, 'spare': ch_end + 8, 'vendor': ch_end + 8 + SPARE[layout],
            'size': ch_end + 20 + SPARE[layout]}


def stored_slot(layout, i):
    """The stored record that holds the logical channel entry i."""
    return REVERSE_FIRST - 1 - i if layout == 'c' and i < REVERSE_FIRST else i


def region_key(name, layout):
    return 'tc_image.%s%s' % (name, {'a': '', 'b': '_b', 'c': '_c'}[layout])


# ---------------------------------------------------------------------------------------------- byte packers

def bcd_be(n, size):
    digits = '%0*d' % (size * 2, n)
    if len(digits) != size * 2:
        raise ValueError('%d does not fit %d bytes of BCD' % (n, size))
    return bytes.fromhex(digits)


def ascii_field(text, size, pad):
    raw = bytes(0xDF if ch == '°' else ord(ch) for ch in text)
    if len(raw) > size:
        raise ValueError('%r is longer than %d' % (text, size))
    return raw + bytes([pad]) * (size - len(raw))


def digits_field(text, size):
    nibbles = []
    for ch in text:
        nibbles.append(0xA if ch == '*' else 0xB if ch == '#' else int(ch))
    if len(nibbles) > size * 2:
        raise ValueError('digit string too long')
    nibbles += [0xF] * (size * 2 - len(nibbles))
    return bytes((nibbles[i] << 4) | nibbles[i + 1] for i in range(0, len(nibbles), 2))


def utf16_field(text, size):
    raw = text.encode('utf-16-le')
    if len(raw) > size:
        raise ValueError('label too long')
    return raw + bytes(size - len(raw))


def zlib_stored(data):
    """A valid zlib stream made of stored blocks: the same bytes on every platform."""
    out = bytearray(b'\x78\x01')
    blocks = [data[i:i + 65535] for i in range(0, len(data), 65535)] or [b'']
    for i, blk in enumerate(blocks):
        out.append(1 if i == len(blocks) - 1 else 0)
        out += struct.pack('<HH', len(blk), len(blk) ^ 0xFFFF) + blk
    out += struct.pack('>I', zlib.adler32(data) & 0xFFFFFFFF)
    return bytes(out)


def b64z(data):
    return binascii.b2a_base64(zlib_stored(data), newline=False).decode('ascii')


def sha(data):
    return hashlib.sha256(data).hexdigest()


# ---------------------------------------------------------------------------------------------- content description

def chan(rx=0, offset_khz=0, mode=0, high_power=False, scramble=False, busy_lock=False, tone_mode=0, tone=0,
         name=None, group=0, talkback=False, priority=0, dtmf='', label='', resid=0):
    """One channel slot. `name` None is the placeholder of an empty slot."""
    return dict(rx=rx, offset_khz=offset_khz, mode=mode, high_power=high_power, scramble=scramble,
                busy_lock=busy_lock, tone_mode=tone_mode, tone=tone, name=name, group=group, talkback=talkback,
                priority=priority, dtmf=dtmf, label=label, resid=resid)


def image(layout, model, channels, used, skip=(), firmware='1.01', beep=True, backlight=1, serial=1, build=1,
          resid16=0, byte17=0, lock=1234, squelch=3, step_hz=12500, scan=(), scan_tail=b'', timeout_s=600,
          title='Test', reserved=bytes(8), spare=bytes(16), vendor=bytes(12)):
    return dict(layout=layout, model=model, channels=channels, used=sorted(used), skip=sorted(skip),
                firmware=firmware, beep=beep, backlight=backlight, serial=serial, build=build, resid16=resid16,
                byte17=byte17, lock=lock, squelch=squelch, step_hz=step_hz, scan=list(scan), scan_tail=scan_tail,
                timeout_s=timeout_s, title=title, reserved=reserved, spare=spare, vendor=vendor)


def channel_bytes(layout, c):
    b = bytearray(CHAN[layout])
    b[0:4] = bcd_be(c['rx'] // 10, 4)
    b[4:6] = struct.pack('<H', c['offset_khz'] // 5)
    b[6] = (c['mode'] | (8 if c['high_power'] else 0) | (0x10 if c['scramble'] else 0)
            | (0x20 if c['busy_lock'] else 0) | (c['tone_mode'] << 6))
    b[7] = c['tone']
    b[8:16] = PLACEHOLDER if c['name'] is None else ascii_field(c['name'], 8, 0xFF)
    if layout in ('b', 'c'):
        b[16] = c['group']
        b[17] = (1 if c['talkback'] else 0) | (c['priority'] << 1) | (c['resid'] << 4)
        b[18:24] = digits_field(c['dtmf'], 6)
        b[24:32] = utf16_field(c['label'], 8)
    return bytes(b)


def bitmap_bytes(indexes, msb0, size=13):
    b = bytearray(size)
    for n in indexes:
        b[n // 8] |= (0x80 >> (n % 8)) if msb0 else (1 << (n % 8))
    return bytes(b)


def image_bytes(im):
    lay = im['layout']
    geo = layout_geometry(lay)
    buf = bytearray(geo['size'])
    h = bytearray(HDR)
    h[0:4] = b'TCIM'
    h[4:8] = im['model'].encode('ascii')
    h[8:16] = ascii_field(im['firmware'], 8, 0x20)
    h[16] = (0x80 if im['beep'] else 0) | (im['resid16'] << 2) | im['backlight']
    h[17] = im['byte17']
    h[18:22] = struct.pack('>I', im['serial'])
    h[22:24] = struct.pack('<H', im['build'])
    buf[OFF_HDR:OFF_HDR + HDR] = h
    buf[OFF_BMP:OFF_BMP + 13] = bitmap_bytes(im['used'], False)
    buf[OFF_BMP + 13:OFF_BMP + 26] = bitmap_bytes(im['skip'], True)
    s = bytearray(SET)
    s[0:2] = bcd_be(im['lock'], 2)
    s[2] = im['squelch']
    s[3] = im['step_hz'] // 125
    s[4] = len(im['scan'])
    live = bytes(im['scan']) + im['scan_tail']
    if len(live) > 8:
        raise ValueError('scan list too long')
    s[5:13] = live + bytes(8 - len(live))
    s[13:15] = struct.pack('>H', im['timeout_s'] // 5)
    s[15:24] = ascii_field(im['title'], 9, 0x20)
    buf[OFF_SET:OFF_SET + SET] = s
    buf[OFF_COPY:OFF_COPY + SET] = s
    for i in range(SLOTS):
        c = im['channels'].get(i, chan())
        at = OFF_CH + stored_slot(lay, i) * CHAN[lay]
        buf[at:at + CHAN[lay]] = channel_bytes(lay, c)
    buf[geo['reserved']:geo['reserved'] + 8] = im['reserved']
    buf[geo['spare']:geo['spare'] + SPARE[lay]] = im['spare']
    buf[geo['vendor']:geo['vendor'] + 12] = im['vendor']
    return bytes(buf)


def container_bytes(im, version, tool, blob, save=0, state='new_file', load=None):
    """A container. `load` is the stored load length: the size of the image unless a mutant overrides it."""
    body = image_bytes(im)
    h = bytearray(CON_HDR)
    h[0:4] = b'TOYC'
    h[4:6] = struct.pack('<H', version)
    h[6:10] = im['model'].encode('ascii')
    h[10:20] = ascii_field(tool, 10, 0x20)
    info = struct.pack('<HHB', len(body) if load is None else load, save, STATE[state]) + bytes(3)
    assert len(info) == INFO and len(blob) == BLOB
    mirror = body[OFF_SET:OFF_SET + SET]  # the settings of the embedded image, stored a second time
    assert len(mirror) == MIRROR
    return with_checksum(bytes(h) + info + blob + mirror + body + b'\0\0')


def banner_suffix():
    """The constant bytes that the banner CRC covers after the file: read from the pack's fields dictionary, where the
    format declares them (`checksums`, `suffix_hex`); the file does not store them."""
    fields = json.loads((ROOT / 'packs' / 'toyclone' / 'spec' / 'fields.json').read_text(encoding='utf-8'))
    fmt = next(f for f in fields['formats'] if f['key'] == 'tc_banner')
    return bytes.fromhex(fmt['checksums'][0]['suffix_hex'])


def banner_bytes(im, trim, hold, delta=0):
    """A banner file: banner (magic, CRC-32 text), the two raw values, the image. `delta` spoils the CRC."""
    body = struct.pack('<bB', trim, hold) + image_bytes(im)
    crc = (zlib.crc32(body + banner_suffix()) + delta) & 0xFFFFFFFF
    return b'TCBN' + ('%08X' % crc).encode('ascii') + body


def link_values(live, n=4, base=1):
    """(next, previous, own number) of every slot for the live slots `live`: the ring in slot order, wrapping."""
    order = sorted(live)
    out = []
    for i in range(n):
        if i in order:
            k = order.index(i)
            out.append((order[(k + 1) % len(order)] + base, order[k - 1] + base, i + base))
        else:
            out.append((0, 0, i + base))
    return out


def linked_slots(live, labels, links=None):
    """The four slots: in-use flag, label and the links (regenerated from `live` unless `links` gives them)."""
    links = links or link_values(live)
    return [{'in_use': 1 if i in live else 0, 'label': labels[i], 'next': links[i][0], 'prev': links[i][1],
             'slot': links[i][2]} for i in range(4)]


LINKED_PIN = 4711


def linked_bytes(model, gain, step, note, slots, words_orig=None, head=None, tags=None):
    """A linked file. `words_orig`, `head` and `tags` override the stored copies (the originals of the words, the block
    head, the tags) so that a copy differs."""
    wo = struct.pack('<II', *(words_orig or (gain, step)))
    block = ascii_field(note, 12, 0x20)
    body = b''.join(bytes([s['in_use'], s['next'], s['prev'], s['slot']]) + ascii_field(s['label'], 4, 0x20)
                    for s in slots)
    tag = tags if tags is not None else b''.join(ascii_field(s['label'][:2], 2, 0x20) for s in slots)
    return (b'TCLK' + model.encode('ascii') + wo + struct.pack('>II', gain, step) + block +
            (head if head is not None else block[:4]) + body + tag + struct.pack('<H', LINKED_PIN))


def expected_for_linked(model, gain, step, note, slots, data, stored=None):
    entries = []
    for i, s in enumerate(slots):
        e = {'in_use': s['in_use'], 'label': s['label'], 'index': i}
        if model != 'TC1A':  # only the model that regenerates leaves the links out of a plain document
            e.update({'next': s['next'], 'prev': s['prev'], 'slot': s['slot']})
        entries.append(e)
    doc = {'radio': RADIO, 'pack': PACK, 'layout': 'main',
           'source': {'format': 'tc_linked', 'file': {'size': len(data), 'sha256': sha(data)}},
           'header': {'magic': 'TCLK', 'model': model}, 'words': {'gain': gain, 'step': step},
           'block': {'note': note}, 'slots': entries, 'trailer': {'pin': {'redacted': True}}}
    lossless = dict(doc)
    if stored:
        lossless['stored_derived'] = stored
    return data, doc, lossless, secrets_doc(doc, {'trailer.pin': LINKED_PIN})


ZONE_NAMES_LOW = {0: 'low', 1: 'mid', 2: 'top'}
ZONE_NAMES_HIGH = {100: 'alpha', 101: 'beta', 102: 'gamma'}
ZONES_BASE, ZONE_SIZE = 11, 5
ZONES_PIN = 4321


def zones_bytes(model, region, zones):
    """A zones file: `zones` is a list of (band, [four levels]) stored values."""
    body = b''.join(bytes([band] + list(levels)) for band, levels in zones)
    return b'TCZN' + model.encode('ascii') + bytes([region]) + struct.pack('<H', ZONES_PIN) + body


def zone_value(region, stored):
    """The document value of a stored band or level under a region code (made up, written down here again)."""
    if region == 0:
        return ZONE_NAMES_LOW.get(stored, stored)
    if region == 1:
        return stored + 100
    return ZONE_NAMES_HIGH.get(stored + 100, stored + 100)


def expected_for_zones(model, region, zones, data):
    doc = {'radio': RADIO, 'pack': PACK, 'layout': 'main',
           'source': {'format': 'tc_zones', 'file': {'size': len(data), 'sha256': sha(data)}},
           'header': {'magic': 'TCZN', 'model': model, 'region_code': region, 'pin': {'redacted': True}},
           'zones': [{'band': zone_value(region, band), 'levels': [zone_value(region, v) for v in levels], 'index': i}
                     for i, (band, levels) in enumerate(zones)]}
    return data, doc, dict(doc), secrets_doc(doc, {'header.pin': ZONES_PIN})


def lk_finding(rule, offset, region, message):
    return {'code': 'structure', 'severity': RULE_SEVERITY[rule], 'rule': rule, 'offset': offset, 'region': region,
            'message': message}


def with_checksum(buf):
    n = len(buf) - 2
    return buf[:n] + struct.pack('<H', sum(buf[:n]) & 0xFFFF)


# ---------------------------------------------------------------------------------------------- expected documents

def segment(buf, start, end, min_zero=4):
    """Pieces (offset, length, is_zero) of buf[start:end]: runs of at least min_zero zero bytes, and the rest."""
    if end <= start:
        return []
    if not any(buf[start:end]):
        return [(start, end - start, True)]
    runs, i = [], start
    while i < end:
        if buf[i] == 0:
            j = i
            while j < end and buf[j] == 0:
                j += 1
            if j - i >= min_zero:
                runs.append((i, j))
            i = j
        else:
            i += 1
    out, pos = [], start
    for a, b in runs:
        if a > pos:
            out.append((pos, a - pos, False))
        out.append((a, b - a, True))
        pos = b
    if pos < end:
        out.append((pos, end - pos, False))
    return out


def unknown_entry(name, offset, chunk, zero):
    e = {'name': name, 'offset': offset, 'length': len(chunk)}
    if zero:
        e['zero'] = True
        e['sha256'] = sha(chunk)
    else:
        e['unknown_hex'] = chunk.hex()
    return e


def config_form(doc, slot_tables=()):
    """The configuration form of a plain document (R5.3): no tail keys, no source.file, and a table with slot identity
    lists only its live entries, each with its index, without its liveness list. `slot_tables` is a list of
    (table path, liveness path)."""
    def strip(v):
        if isinstance(v, dict):
            return {k: strip(x) for k, x in v.items() if not k.endswith('_tail_hex')}
        if isinstance(v, list):
            return [strip(x) for x in v]
        return v
    out = strip(doc)
    out.get('source', {}).pop('file', None)
    for path, live in slot_tables:
        section, key = live.split('.')
        if not isinstance(doc.get(section), dict) or key not in doc[section]:
            continue
        used = doc[section][key]
        out[path] = [dict(e, index=i) for i, e in enumerate(doc[path]) if i in used]
        out[section].pop(key)
    return out


def channel_doc(layout, i, c):
    d = {
        'index': i, 'rx_hz': c['rx'], 'offset_khz': c['offset_khz'],
        'mode': MODES[c['mode']] if c['mode'] < len(MODES) else c['mode'],
        'high_power': c['high_power'], 'scramble': c['scramble'], 'busy_lock': c['busy_lock'],
        'tone_mode': TONE_MODES[c['tone_mode']], 'tone': TONES[c['tone']],
        'name': c['name'],
    }
    if layout in ('b', 'c'):
        d.update(group=c['group'], talkback=c['talkback'], priority=c['priority'], dtmf=c['dtmf'], label=c['label'])
    return d


def image_doc(im, base, fmt, file_bytes, container=None):
    """(plain document, extras, secrets) of an image at `base` of a file. extras are applied for lossless."""
    lay = im['layout']
    geo = layout_geometry(lay)
    img = image_bytes(im)
    settings = {
        'lock_code': {'redacted': True}, 'squelch': im['squelch'], 'step_hz': im['step_hz'], 'scan_list': im['scan'],
        'timeout_s': im['timeout_s'], 'title': im['title'],
    }
    if any(im['scan_tail']):
        settings['scan_list_tail_hex'] = (im['scan_tail'] + bytes(8 - len(im['scan']) - len(im['scan_tail']))).hex()
    doc = {
        'radio': RADIO, 'pack': PACK, 'layout': lay,
        'source': {'format': fmt, 'file': {'size': len(file_bytes), 'sha256': sha(file_bytes)}},
    }
    if container:
        doc['container'] = container
    doc['header'] = {
        'magic': 'TCIM', 'model_code': im['model'], 'firmware': im['firmware'], 'beep': im['beep'],
        'backlight': BACKLIGHTS[im['backlight']], 'serial': im['serial'], 'build': im['build'],
    }
    doc['slots'] = {'used': im['used'], 'skip': im['skip']}
    doc['settings'] = settings
    doc['channels'] = [channel_doc(lay, i, im['channels'].get(i, chan())) for i in range(SLOTS)]
    extras = {}
    if im['resid16'] or im['byte17']:
        h = bytearray(HDR)
        h[16] = im['resid16'] << 2
        h[17] = im['byte17']
        extras['header.unknown_hex'] = bytes(h).hex()
    if lay in ('b', 'c'):
        for i in range(SLOTS):
            c = im['channels'].get(i, chan())
            if c['resid']:
                r = bytearray(32)
                r[17] = c['resid'] << 4
                extras['channels.%d.unknown_hex' % i] = bytes(r).hex()
    entries = []
    for name in ('reserved', 'spare', 'vendor'):
        at = geo[name]
        size = {'reserved': 8, 'spare': SPARE[lay], 'vendor': 12}[name]
        for off, ln, zero in segment(img, at, at + size):
            entries.append(unknown_entry(name, base + off, img[off:off + ln], zero))
    secrets = {'settings.lock_code': im['lock']}
    return doc, extras, entries, secrets


def apply_extras(doc, extras, entries):
    out = json.loads(json.dumps(doc))
    for path, value in extras.items():
        node = out
        parts = path.split('.')
        for p in parts[:-1]:
            node = node[int(p)] if isinstance(node, list) else node[p]
        node[parts[-1]] = value
    if entries:
        out['unknown_hex'] = entries
    return out


def expected_for_image(im, fname):
    data = image_bytes(im)
    doc, extras, entries, secrets = image_doc(im, 0, 'tc_image', data)
    return data, doc, apply_extras(doc, extras, entries), secrets_doc(doc, secrets)


def expected_for_container(im, version, tool, blob, fname, save=0, state='new_file'):
    data = container_bytes(im, version, tool, blob, save, state)
    cont = {'magic': 'TOYC', 'version': version, 'model_code': im['model'], 'tool_version': tool,
            'load_len': len(image_bytes(im)), 'save_count': save, 'state': state}
    doc, extras, entries, secrets = image_doc(im, IMG_BASE, 'tc_container', data, container=cont)
    blob_entry = {'name': 'blob', 'offset': CON_HDR + INFO, 'length': BLOB}
    if any(blob):
        blob_entry['b64z'] = b64z(blob)
    else:
        blob_entry.update(zero=True, sha256=sha(blob))
    entries = [blob_entry] + entries
    return data, doc, apply_extras(doc, extras, entries), secrets_doc(doc, secrets)


def expected_for_banner(im, trim, hold):
    data = banner_bytes(im, trim, hold)
    doc, extras, entries, secrets = image_doc(im, BAN_BASE, 'tc_banner', data)
    doc['banner'] = {'magic': 'TCBN', 'trim': trim // 2 if trim % 2 == 0 else trim / 2,
                     'hold': 'off' if hold == 0 else hold * 10}
    return data, doc, apply_extras(doc, extras, entries), secrets_doc(doc, secrets)


NOTES_HDR = 8            # notes file: TCNT, the model code; then the image, then the notes table


def notes_bytes(im, notes):
    """A notes file (.tcn): header, the image verbatim, then the notes table: an entry count, then per entry the slot,
    the byte length and the UTF-8 text. `notes` is a list of (slot, text) in file order."""
    out = b'TCNT' + im['model'].encode('ascii') + image_bytes(im) + bytes([len(notes)])
    for slot, text in notes:
        t = text.encode('utf-8')
        out += bytes([slot, len(t)]) + t
    return out


def expected_for_notes(im, notes):
    data = notes_bytes(im, notes)
    doc, extras, entries, secrets = image_doc(im, NOTES_HDR, 'tc_notes', data)
    doc['notes_header'] = {'magic': 'TCNT', 'model': im['model']}
    doc['notes'] = [{'slot': s, 'value': t} for s, t in notes]
    return data, doc, apply_extras(doc, extras, entries), secrets_doc(doc, secrets)


NOTES_FIXTURES = {   # name -> (image name, notes in file order): several, a non-ASCII one and an empty table
    'notes_basic': ('image_a_basic', [(3, 'Hilltop relay'), (1, 'Net 20:00'), (40, 'Summit')]),
    'notes_utf8': ('image_a_basic', [(2, 'Zürich Café ☕')]),
    'notes_empty': ('image_a_empty', []),
}


def secrets_doc(doc, secrets):
    return {'radio': RADIO, 'source': doc['source'], 'secrets': secrets}


def detect_doc(data, fmt, layout, model):
    return {'pack': PACK, 'format': fmt, 'layout': layout, 'radio': RADIO, 'size': len(data), 'model': model,
            'model_status': MODELS[model][1] if model in MODELS else 'unknown'}


def findings_doc(case, fmt, base, mutation, findings):
    rows = sorted(findings, key=lambda f: (f['offset'], f['code'], f['rule'], f['region']))
    return {'case': case, 'format': fmt, 'base': base, 'input': 'file', 'mutation': mutation,
            'findings': rows, 'schema_version': SCHEMA_VERSION}


def finding(code, rule, offset, region, message, path=None):
    f = {'code': code, 'severity': SEVERITY[code], 'rule': rule, 'offset': offset, 'region': region,
         'message': message}
    if path is not None:
        f['path'] = path
    return f


# ---------------------------------------------------------------------------------------------- the fixtures

def fixture_images():
    """name -> image description, for the raw images."""
    basic_channels = {
        0: chan(rx=446006250, offset_khz=0, mode=1, tone_mode=1, tone=3, name='Home'),
        1: chan(rx=145500000, offset_khz=600, mode=0, high_power=True, tone_mode=2, tone=5, name='Relay 7'),
        2: chan(rx=430125000, offset_khz=7600, mode=0, scramble=True, busy_lock=True, tone=1, name='Peak 1°C'),
        3: chan(rx=118250000, mode=2, name='Air'),
        4: chan(rx=14250000, mode=3, tone_mode=0, name='Net 20m'),
        5: chan(rx=7100000, mode=4, name='Net 40m'),
        9: chan(rx=144800000, mode=7, name='Raw 7'),
        20: chan(rx=433500000, offset_khz=0, mode=0, name='Old one'),   # a stale slot: not in the used bitmap
        40: chan(rx=446093750, mode=1, tone_mode=3, tone=7, name='Hill'),
    }
    used_a = {0, 1, 2, 3, 4, 5, 9, 40}
    a_basic = image('a', 'TC1A', basic_channels, used_a, skip={3, 9}, firmware='1.01', beep=True, backlight=1,
                    serial=20260307, build=4242, resid16=5, byte17=0, lock=1234, squelch=3, step_hz=7500,
                    scan=[0, 1, 40], scan_tail=bytes([17]), timeout_s=600, title='Home base',
                    spare=bytes(range(1, 17)), vendor=VENDOR_SEEN)
    a_empty = image('a', 'TC1A', {}, set(), firmware='1.00', beep=False, backlight=0, serial=1, build=1,
                    lock=42, squelch=0, step_hz=12500, scan=[], timeout_s=0, title='')
    edited = dict(basic_channels)
    edited[2] = chan(rx=430125000, offset_khz=7600, mode=0, scramble=True, busy_lock=True, tone=1, name='Peak 2°C')
    a_edit = dict(a_basic, channels=edited)
    b_channels = {
        0: chan(rx=446006250, mode=1, tone_mode=1, tone=2, name='Base', group=3, talkback=True, priority=5,
                dtmf='*123#', label='Tür1', resid=0xA),
        1: chan(rx=145600000, offset_khz=600, mode=0, high_power=True, name='Relay 1', group=15, dtmf='0123456789#*',
                label='R1'),
        2: chan(rx=433000000, mode=0, name='Peak 3°C', label='Gipf'),
        5: chan(rx=144300000, mode=3, name='SSB', priority=7, resid=1),
        30: chan(rx=145000000, mode=0, name='Stale b', group=2, dtmf='555', label='old'),  # stale: not used
    }
    b_basic = image('b', 'TC1B', b_channels, {0, 1, 2, 5}, skip={1}, firmware='1.10', beep=True, backlight=2,
                    serial=99887766, build=7, resid16=0x1F, byte17=0x80, lock=7, squelch=9, step_hz=25000,
                    scan=[0, 1, 2, 5], timeout_s=30, title='Mobile 2', spare=bytes(16), vendor=bytes(12))
    b_unver = image('b', 'TC1C', {0: chan(rx=446006250, mode=1, name='New one', label='N')}, {0}, firmware='1.10',
                    serial=5, build=9, lock=9999, step_hz=6250, scan=[0], title='Newer')
    full_channels = {i: chan(rx=430000000 + 12500 * i, mode=i % 4, name='Full %d' % i) for i in range(SLOTS)}
    a_full = image('a', 'TC1A', full_channels, set(range(SLOTS)), skip={0}, firmware='1.01', serial=77, build=3,
                   lock=1111, squelch=2, step_hz=12500, scan=[0, 1], timeout_s=60, title='All slots')
    # the made-up diagnostic model TC1E (schema 0.3.13): layout a, the image of the drift scenario
    e_edit = dict(a_edit, model='TC1E')
    return {'image_a_basic': a_basic, 'image_a_empty': a_empty, 'image_a_edit': a_edit,
            'image_b_basic': b_basic, 'image_b_unverified': b_unver, 'image_a_full': a_full,
            'image_e_edit': e_edit}


def blob_pattern(n):
    return bytes((i // 8) % 251 for i in range(n))


# ---- recorded protocol sequences (conformance/toyclone/proto/)
# The facts of the made-up serial protocol are written down a second time here, on purpose (as the file facts are),
# so that this generator checks packs/toyclone/spec/protocol.json and the pack's hooks independently:
#   block read request 52 addr(2) len(2) chk, answer 41 addr(2) len(2) data chk, refusal 15 ...
#   block write 57 addr(2) len(2) data chk, answer 06 addr(2) 00 00 chk
#   ident "TC?\r\n" -> "TCOK TC1A\r\n"; end "TCEND\r\n" -> "TCDONE\r\n"; live commands end with CR, refusal "ERR\r"
#   rate change "TCRATE 25000\r\n" -> "TCRATE OK\r\n" (at the old rate; the line then moves to 25000)
#   rate search: candidates 19200, 25000, 12500; 2 probes (the ident) per candidate, 100 ms apart
PROTO_IMAGE_SIZE = 1734
PROTO_BLOCK = 256
PROTO_TIMEOUT = {'ident': 500, 'rate_change': 500, 'read_block': 800, 'write_block': 800, 'end': 500, 'live': 300}
RATE_CANDIDATES = (19200, 25000, 12500)
RATE_ATTEMPTS = 2
RATE_PAUSE_MS = 100
RATE_NEW = 25000
PROTO_CHUNK = 100   # a block answer arrives in chunks of this size


def p_sum(b):
    return sum(b) & 0xFF


def p_seal(b):
    return bytes(b) + bytes([p_sum(b)])


def p_blocks(size=PROTO_IMAGE_SIZE, block=PROTO_BLOCK):
    return [(a, min(block, size - a)) for a in range(0, size, block)]


def p_head(kind, addr, n):
    return bytes([kind, addr >> 8, addr & 0xFF, n >> 8, n & 0xFF])


def p_read_req(addr, n):
    return p_seal(p_head(0x52, addr, n))


def p_read_ans(addr, data):
    return p_seal(p_head(0x41, addr, len(data)) + bytes(data))


def p_write_req(addr, data):
    return p_seal(p_head(0x57, addr, len(data)) + bytes(data))


def p_ack(addr):
    return p_seal(bytes([0x06, addr >> 8, addr & 0xFF, 0, 0]))


def p_block_ack(addr):
    """The host's made-up acknowledgement of a block in a radio-started read (kind 0x4B, schema 0.3.10)."""
    return p_seal(bytes([0x4B, addr >> 8, addr & 0xFF]))


def p_nak(addr, n=0):
    return p_seal(p_head(0x15, addr, n))


IDENT_REQ, IDENT_ANS = b'TC?\r\n', b'TCOK TC1A\r\n'
END_REQ, END_ANS = b'TCEND\r\n', b'TCDONE\r\n'
RATE_REQ, RATE_ANS = b'TCRATE %d\r\n' % RATE_NEW, b'TCRATE OK\r\n'


class Recorder:
    """Builds the event list of one sequence; the clock is the caller's (milliseconds)."""

    def __init__(self):
        self.events, self.now = [], 0

    def send(self, frame):
        self.events.append({'send': bytes(frame).hex()})

    def recv(self, data, chunk=0):
        data = bytes(data)
        parts = [data[i:i + chunk] for i in range(0, len(data), chunk)] if chunk else [data]
        for part in parts:
            self.now += 5
            self.events.append({'recv': part.hex(), 'at': self.now})

    def tick(self, at):
        self.now = at
        self.events.append({'tick': at})

    def disconnect(self):
        self.events.append({'disconnect': True})


def proto_sequence(name, description, machine, inputs, rec, outcome):
    return {'name': name, 'description': description, 'machine': machine, 'inputs': inputs,
            'events': rec.events, 'outcome': outcome, 'schema_version': SCHEMA_VERSION}


def rate_change_events(rec, line=None):
    """The rate change after the ident: request, acknowledgement, and (in a driver transcript) the new line."""
    rec.send(RATE_REQ)
    rec.recv(RATE_ANS)
    if line is not None:
        rec.events.append({'control': dict(line, rate=RATE_NEW)})


def clone_read_events(image, rec, upto=None, fault=None, rate_line=False, size=PROTO_IMAGE_SIZE, ident=IDENT_ANS):
    """ident (and the rate change when `rate_line` is a line or True), then the read blocks; `fault` (kind) is
    applied to the block at index `upto`."""
    rec.send(IDENT_REQ)
    rec.recv(ident)
    if rate_line:
        rate_change_events(rec, None if rate_line is True else rate_line)
    for i, (a, n) in enumerate(p_blocks(size)):
        rec.send(p_read_req(a, n))
        if i == upto:
            return a
        rec.recv(p_read_ans(a, image[a:a + n]), PROTO_CHUNK)
    return None


def mirror_fixture():
    """The mirrored live item (schema 0.3.30): a live get of the selector item `channel` and of `channel_tone`, which
    mirrors the tone field of the channel record whose number (from 1) the selector holds. Channel 3 is the instance 2
    of the 100 channel records. A declaration only: the frames are those of any live get."""
    rec = Recorder()
    rec.send(b'CH?\r')
    rec.recv(b'CH=3\r')
    rec.send(b'CT?\r')
    rec.recv(b'CT=2\r')
    doc = proto_sequence('live_get_mirror', 'Live get of the selected channel and of the tone code it mirrors.',
                         'live_get', {'keys': ['channel', 'channel_tone']}, rec,
                         {'done': {'values': [['channel', 3], ['channel_tone', 2]]}})
    doc['mirror'] = {'item': 'channel_tone', 'selector': 'channel', 'instances': 100,
                     'target': {'record': 'tc.channel_a', 'instance': 2, 'field': 'tc.channel_a.tone', 'value': 2}}
    return doc


def proto_fixtures(images):
    basic = image_bytes(images['image_a_basic'])
    edit = image_bytes(images['image_a_edit'])
    assert len(basic) == len(edit) == PROTO_IMAGE_SIZE
    out = {}
    f_basic, f_edit = 'files/image_a_basic.tcimg', 'files/image_a_edit.tcimg'

    rec = Recorder()
    clone_read_events(basic, rec)
    out['clone_read'] = proto_sequence('clone_read', 'Clone read of image_a_basic: ident, then every block in order.',
                                       'clone_read', {}, rec, {'done': {'image': f_basic}})

    # the made-up toy radio accepts a partial write: the success image changes some write blocks, not all
    changed, total = len(p_changed(basic, edit)), len(p_blocks())
    assert 0 < changed < total, (changed, total)

    rec = Recorder()
    clone_write_events(rec, basic, edit)
    out['clone_write'] = proto_sequence(
        'clone_write', 'Clone write of image_a_edit to a radio that holds image_a_basic: ident, backup read, the '
        'block writes of the changed blocks only, end frame.', 'clone_write',
        {'image': f_edit, 'radio_holds': f_basic}, rec, {'save_backup': f_basic, 'done': {'completed': True}})

    rec = Recorder()
    clone_write_events(rec, basic, edit, all_blocks=True)
    out['clone_write_all_blocks'] = proto_sequence(
        'clone_write_all_blocks', 'Clone write of image_a_edit to a radio that holds image_a_basic, with the '
        'all-blocks marker: ident, backup read, a block write of every write block, end frame.', 'clone_write',
        {'image': f_edit, 'radio_holds': f_basic, 'all_blocks': True}, rec,
        {'save_backup': f_basic, 'done': {'completed': True}})

    rec = Recorder()
    rec.send(b'VOL?\r')
    rec.recv(b'VOL=12\r')
    rec.send(b'BL?\r')
    rec.recv(b'BL=2\r')
    out['live_get'] = proto_sequence('live_get', 'Live get of two items.', 'live_get',
                                     {'keys': ['volume', 'backlight']}, rec,
                                     {'done': {'values': [['volume', 12], ['backlight', 'high']]}})

    rec = Recorder()
    rec.send(b'VOL 7\r')
    rec.recv(b'VOL 7\r')
    rec.send(b'SQL 3\r')
    rec.recv(b'OK\r')
    out['live_set'] = proto_sequence('live_set', 'Live set of two items: one echoed, one answered with OK.',
                                     'live_set', {'pairs': [['volume', 7], ['squelch', 3]]}, rec,
                                     {'done': {'completed': True}})

    def failed(reason, step, address):
        return {'failed': {'reason': reason, 'step': step, 'address': address, 'key': None}}

    # error cases: the read of block index 1 (address 256) goes wrong
    a1, n1 = p_blocks()[1]
    good = p_read_ans(a1, basic[a1:a1 + n1])

    rec = Recorder()
    clone_read_events(basic, rec, upto=1)
    rec.tick(rec.now + PROTO_TIMEOUT['read_block'] + 1)
    out['error_timeout'] = proto_sequence('error_timeout', 'No answer to the block read at 256.', 'clone_read', {},
                                          rec, failed('timeout', 'read_block', a1))
    rec = Recorder()
    clone_read_events(basic, rec, upto=1)
    rec.recv(p_nak(a1))
    out['error_nak'] = proto_sequence('error_nak', 'The radio refuses the block read at 256.', 'clone_read', {},
                                      rec, failed('nak', 'read_block', a1))
    rec = Recorder()
    clone_read_events(basic, rec, upto=1)
    rec.recv(good[:PROTO_CHUNK])
    rec.tick(rec.now + PROTO_TIMEOUT['read_block'] + 1)
    out['error_short_answer'] = proto_sequence('error_short_answer', 'Part of the answer at 256, then silence.',
                                               'clone_read', {}, rec, failed('short-answer', 'read_block', a1))
    rec = Recorder()
    clone_read_events(basic, rec, upto=1)
    rec.recv(good[:-1] + bytes([good[-1] ^ 0xFF]), PROTO_CHUNK)
    out['error_checksum'] = proto_sequence('error_checksum', 'A wrong checksum in the answer at 256.', 'clone_read',
                                           {}, rec, failed('checksum', 'read_block', a1))
    rec = Recorder()
    clone_read_events(basic, rec, upto=1)
    rec.disconnect()
    out['error_disconnect'] = proto_sequence('error_disconnect', 'The radio is gone during the read at 256.',
                                             'clone_read', {}, rec, failed('disconnected', 'read_block', a1))

    # the rate search's probe and the rate change inside a session (schema 0.3.2)
    rec = Recorder()
    rec.send(IDENT_REQ)
    rec.recv(IDENT_ANS)
    out['probe'] = proto_sequence('probe', 'The probe of the rate search: the ident, answered.', 'probe', {}, rec,
                                  {'done': {'completed': True}})
    rec = Recorder()
    clone_read_events(basic, rec, rate_line=True)
    out['clone_read_rate_change'] = proto_sequence(
        'clone_read_rate_change', 'Clone read of image_a_basic with a rate change after the ident: the machine '
        'configures the line to %d before the first block request.' % RATE_NEW, 'clone_read_rate', {}, rec,
        {'done': {'image': f_basic}})
    rec = Recorder()
    clone_read_events(basic, rec, upto=0, rate_line=True)
    rec.tick(rec.now + PROTO_TIMEOUT['read_block'] + 1)
    out['error_rate_change_no_answer'] = proto_sequence(
        'error_rate_change_no_answer', 'The radio acknowledges the rate change but does not switch: no answer to the '
        'first block read at the new rate.', 'clone_read_rate', {}, rec, failed('timeout', 'read_block', 0))
    return out


# ---- driver transcripts (conformance/toyclone/driver/<scenario>/NN-<session>.json, SPEC R10)
# One directory per scenario, one transcript per line the driver opens, numbered in the order of the opens: the
# backup read (read path), the write session (write path: ident, its own backup read, the block writes, the end
# frame), failed reopen attempts (a transcript that is only a disconnect), the read-back (read path). Each transcript
# also names the image the driver writes and the result the scenario ends with ("ok" or an error code).
DRIVER_LINE = {'kind': 'line', 'rate': 19200, 'data_bits': 8, 'parity': 'even', 'stop_bits': 1}
DRIVER_CORRUPT_AT = 300            # a byte of the channel records, inverted after the write
DRIVER_PARTIAL_CORRUPT_AT = 1000   # a byte in a block the partial write does not send, inverted after the write
DRIVER_VOLATILE_AT = 1706 + 12     # the made-up idle counter of the spare region (layout a)
COMPAT_POSITION = 4                # the declared model-string position of toyclone (schema 0.3.25): the header's model code


def d_session(rate=None):
    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE) if rate is None else dict(DRIVER_LINE, rate=rate)})
    return rec


def d_read(radio, rate_change=False, size=PROTO_IMAGE_SIZE, ident=IDENT_ANS):
    rec = d_session()
    clone_read_events(radio, rec, rate_line=DRIVER_LINE if rate_change else False, size=size, ident=ident)
    return rec


def d_probe(rate, answers):
    """One line of the rate search set to `rate`: probes until one is answered (`answers`) or the attempts are used
    up, each unanswered probe timing out at its deadline, the next one after the pause."""
    rec = d_session(rate)
    for attempt in range(RATE_ATTEMPTS):
        if attempt:
            rec.now += RATE_PAUSE_MS
        rec.send(IDENT_REQ)
        if answers:
            rec.recv(IDENT_ANS)
            return rec
        rec.tick(rec.now + PROTO_TIMEOUT['ident'])
    return rec


def d_identify():
    """The identity read (ADR 0023): one line, the ident only (a block read names the session bound image_length,
    which the empty session of an identify lacks)."""
    rec = d_session()
    rec.send(IDENT_REQ)
    rec.recv(IDENT_ANS)
    return rec


def p_changed(radio, new, all_blocks=False, size=PROTO_IMAGE_SIZE):
    """The write blocks a toyclone write sends (schema 0.3.4, partial_write): those where `new` differs from the
    backup `radio`, or every block with `all_blocks`."""
    return [(a, n) for a, n in p_blocks(size) if all_blocks or radio[a:a + n] != new[a:a + n]]


def clone_write_events(rec, basic, new, all_blocks=False):
    rec.send(IDENT_REQ)
    rec.recv(IDENT_ANS)
    for a, n in p_blocks():
        rec.send(p_read_req(a, n))
        rec.recv(p_read_ans(a, basic[a:a + n]), PROTO_CHUNK)
    for a, n in p_changed(basic, new, all_blocks):
        rec.send(p_write_req(a, new[a:a + n]))
        rec.recv(p_ack(a))
    rec.send(END_REQ)
    rec.recv(END_ANS)


def d_write(radio, new, drop_at=None, rate_change=False, all_blocks=False, size=PROTO_IMAGE_SIZE, ident=IDENT_ANS):
    rec = d_session()
    clone_read_events(radio, rec, rate_line=DRIVER_LINE if rate_change else False, size=size, ident=ident)
    for i, (a, n) in enumerate(p_changed(radio, new, all_blocks, size)):
        rec.send(p_write_req(a, new[a:a + n]))
        if i == drop_at:
            rec.disconnect()
            return rec
        rec.recv(p_ack(a))
    rec.send(END_REQ)
    rec.recv(END_ANS)
    return rec


DIAG_REQ, DIAG_ANS = b'TCDIAG?\r\n', b'TCOK TC1E\r\n'
# the made-up read-back declarations of toyclone (packs/toyclone/spec/protocol.json, readback, schema 0.3.13)
RB_MASK_AT, RB_MASK = 120, (0x0F, 0x80)          # tc_status_bits (TC1A): two bytes
RB_STAMP_AT, RB_STAMP_SIZE = 1698, 4             # tc_commit_stamp (TC1A): rewritten at commit
RB_SPARE_AT, RB_SPARE_SIZE = 1702, 2             # tc_commit_spare (TC1A): declared, never rewritten
RB_OUTSIDE_RANGE_AT = 1704                       # the byte just after the last declared range
RB_DRIFT_AT, RB_DRIFT_SIZE = 64, 8               # tc_drift_probe (TC1E)
RB_DRIFTED_AT = 66                               # the byte of the drift range that changes
# the made-up secret view of TC1E (packs/toyclone/spec/protocol.json, readback.secret_views, schema 0.3.13), written down
# a second time here, on purpose: its key, its one range and the layout region that holds the range (P48)
SECRET_KEY, SECRET_AT, SECRET_SIZE, SECRET_REGION = 'tc_secret_keys', 300, 4, 'tc_image.channels'
SECRET_RADIO_BYTES = bytes([0x5A, 0xC3, 0x3C, 0xA5])   # what the radio holds in the range; the image holds other bytes


def rb_tolerance(mask, stamp, spare=0):
    """The tolerance list of a written report of TC1A: masks first, then the rewritten ranges, in declaration order."""
    return [{'kind': 'mask', 'key': 'tc_status_bits', 'offset': RB_MASK_AT, 'size': len(RB_MASK), 'count': mask},
            {'kind': 'commit-rewritten', 'key': 'tc_commit_stamp', 'offset': RB_STAMP_AT, 'size': RB_STAMP_SIZE,
             'count': stamp},
            {'kind': 'commit-rewritten', 'key': 'tc_commit_spare', 'offset': RB_SPARE_AT, 'size': RB_SPARE_SIZE,
             'count': spare}]


def d_privileged_read(radio, secret_fill=False):
    """The privileged read of a TC1E: the diagnostics request in the place of the ident request, then every block.
    The privileged read returns the stored bytes, the normal read the fill (`secret_fill`)."""
    rec = d_session()
    rec.send(DIAG_REQ)
    rec.recv(DIAG_ANS)
    for a, n in p_blocks():
        rec.send(p_read_req(a, n))
        rec.recv(p_read_ans(a, radio[a:a + n]), PROTO_CHUNK)
    return rec


def d_drift_check(radio, drift_at=None):
    """The drift-check session of a TC1E: the blocks that hold the declared range, the diagnostics request (the
    command), the same blocks again; a drifting radio changes the byte `drift_at` across the command."""
    rec = d_session()
    blocks = [(a, n) for a, n in p_blocks() if a < RB_DRIFT_AT + RB_DRIFT_SIZE and RB_DRIFT_AT < a + n]
    after = bytearray(radio)
    if drift_at is not None:
        after[drift_at] ^= 0x01
    for data in (radio, bytes(after)):
        rec.send(DIAG_REQ)
        rec.recv(DIAG_ANS)
        for a, n in blocks:
            rec.send(p_read_req(a, n))
            rec.recv(p_read_ans(a, data[a:a + n]), PROTO_CHUNK)
    return rec


# the made-up record scope, verification read and verify-pass marker of the model TC1D (packs/toyclone/spec/protocol.json,
# readback, schema 0.3.29), written down a second time here, on purpose: a mask and a rewritten range of the channel
# record (offsets relative to the record), the verification read of the channel records, and the marker that puts the
# channel records with tone code 7 on the verification pass
VF_MODEL = 'TC1D'
VF_AT, VF_RECORD, VF_SIZE = 98, 16, 1600            # the channel records of layout a
VF_MASK_REL = 6                                      # tc_channel_flags: mask 0x0F, in every channel record
VF_TAIL_REL, VF_TAIL_SIZE = 14, 2                    # tc_channel_tail: rewritten at commit, in every channel record
VF_NORMAL_RECORD, VF_VERIFIED_RECORD = 1, 40         # tone code 5 (normal pass) and 7 (verification pass)
VF_TAIL_RECORD = 2                                   # the record whose tail the radio rewrites
VF_INPUT = 'toyclone/verify/inputs/image_d_edit.tcimg'


def vf_at(record, rel):
    return VF_AT + record * VF_RECORD + rel


def vf_tolerance(mask, tail):
    """The tolerance list of a written report of TC1D: the scoped mask, then the scoped rewritten range."""
    return [{'kind': 'mask', 'key': 'tc_channel_flags', 'offset': VF_MASK_REL, 'size': 1, 'count': mask},
            {'kind': 'commit-rewritten', 'key': 'tc_channel_tail', 'offset': VF_TAIL_REL, 'size': VF_TAIL_SIZE,
             'count': tail}]


def d_verification_read(radio):
    """The verification read of a TC1D: the diagnostics request in the place of the ident request, then the blocks that
    hold a declared range."""
    rec = d_session()
    rec.send(DIAG_REQ)
    rec.recv(DIAG_ANS)
    for a, n in p_blocks():
        if a < VF_AT + VF_SIZE and VF_AT < a + n:
            rec.send(p_read_req(a, n))
            rec.recv(p_read_ans(a, radio[a:a + n]), PROTO_CHUNK)
    return rec


def verify_inputs(images):
    """-> {'<name>': bytes} of the verification scenarios: the image of the TC1D write (image_a_edit with the model code
    TC1D, the radio holds image_a_basic with it)."""
    b = bytearray(image_bytes(images['image_a_edit']))
    b[4:8] = b'TC1D'
    return {'image_d_edit.tcimg': bytes(b)}


def d_gone():
    rec = Recorder()
    rec.disconnect()
    return rec


# the made-up radio-owned declaration of toyclone (packs/toyclone/spec/protocol.json, radio_owned, schema 0.3.26, P44),
# written down a second time here, on purpose: a radio whose backup carries the build number 1337 (u16 little endian at
# 22) owns the reserved trailer bytes and parts of the first channel record; a clone write also takes the spare bytes
# and two nibbles of the second channel record.
PRESERVE_MARKER_AT, PRESERVE_MARKER = 22, bytes([0x39, 0x05])
PRESERVE_RANGE = ('marked_reserved', 1698, 8)
PRESERVE_MERGE = ('marked_first_channel', 98, bytes([0xFF, 0x0F]))
CLONE_RANGE = ('clone_spare', 1706, 16)
CLONE_MERGE = ('clone_second_channel', 114, bytes([0x0F, 0xF0]))


def preserve_images(images):
    """-> the bytes of the preserve scenarios: the radio's backup (it carries the marker), the user's image (it differs
    from the radio's in every owned part), and the images that a plain and a clone write lay in."""
    basic = image_bytes(images['image_a_basic'])
    edit = image_bytes(images['image_a_edit'])
    for m in (basic, edit):
        assert m[PRESERVE_MARKER_AT:PRESERVE_MARKER_AT + 2] != PRESERVE_MARKER
    def put(data, at, value):
        b = bytearray(data)
        b[at:at + len(value)] = value
        return bytes(b)
    radio = put(put(basic, PRESERVE_MARKER_AT, PRESERVE_MARKER), PRESERVE_RANGE[1], bytes(range(0x31, 0x39)))
    user = put(edit, PRESERVE_MARKER_AT, PRESERVE_MARKER)
    user = put(user, PRESERVE_RANGE[1], bytes(8))
    user = put(user, PRESERVE_MERGE[1], bytes(radio[98 + i] ^ 0xFF for i in range(2)))
    user = put(user, CLONE_RANGE[1], bytes(range(0x41, 0x51)))
    user = put(user, CLONE_MERGE[1], bytes(radio[114 + i] ^ 0xFF for i in range(2)))

    def lay(image, groups):
        """The parts of each group in order: a group's ranges, then its merges (the set first, then the write kind)."""
        out, applied = bytearray(image), []
        for ranges, merges in groups:
            for pid, start, length in ranges:
                out[start:start + length] = radio[start:start + length]
                applied.append((pid, 'range', start, length))
            for pid, start, mask in merges:
                for i, m in enumerate(mask):
                    out[start + i] = (image[start + i] & ~m & 0xFF) | (radio[start + i] & m)
                applied.append((pid, 'merge', start, len(mask)))
        return bytes(out), [{'id': a, 'kind': k, 'start': s, 'length': n,
                             'changed': sum(1 for j in range(s, s + n) if out[j] != image[j])}
                            for a, k, s, n in applied]
    plain, plain_parts = lay(user, [([PRESERVE_RANGE], [PRESERVE_MERGE])])
    clone, clone_parts = lay(user, [([PRESERVE_RANGE], [PRESERVE_MERGE]), ([CLONE_RANGE], [CLONE_MERGE])])
    assert plain != user and clone != plain
    return {'radio': radio, 'user': user, 'plain': plain, 'plain_parts': plain_parts, 'clone': clone,
            'clone_parts': clone_parts}


def preserve_inputs(images):
    pv = preserve_images(images)
    return {'preserve_user.tcimg': pv['user'], 'preserve_radio.tcimg': pv['radio']}


F_PRESERVE_USER = 'toyclone/preserve/inputs/preserve_user.tcimg'


def driver_fixtures(images):
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the driver scenarios."""
    basic = image_bytes(images['image_a_basic'])
    edit = image_bytes(images['image_a_edit'])
    b_basic = image_bytes(images['image_b_basic'])
    f_edit, f_b = 'toyclone/files/image_a_edit.tcimg', 'toyclone/files/image_b_basic.tcimg'
    f_basic_img = 'toyclone/files/image_a_basic.tcimg'

    def edited(data, at, value):
        b = bytearray(data)
        b[at:at + len(value)] = value
        return bytes(b)

    corrupt = edited(edit, DRIVER_CORRUPT_AT, bytes([edit[DRIVER_CORRUPT_AT] ^ 0xFF]))
    partial_corrupt = edited(edit, DRIVER_PARTIAL_CORRUPT_AT, bytes([edit[DRIVER_PARTIAL_CORRUPT_AT] ^ 0xFF]))
    assert basic[DRIVER_PARTIAL_CORRUPT_AT] == edit[DRIVER_PARTIAL_CORRUPT_AT]
    assert all(not a <= DRIVER_PARTIAL_CORRUPT_AT < a + n for a, n in p_changed(basic, edit))
    volatile = edited(edit, DRIVER_VOLATILE_AT, bytes([(edit[DRIVER_VOLATILE_AT] + 1) & 0xFF]))
    ok = [('backup', 'read', d_read(basic)), ('write', 'write', d_write(basic, edit))]
    # P32: the read-back of the radio after a write holds bytes that the pack declares
    masked = edited(edit, RB_MASK_AT, bytes([edit[RB_MASK_AT] ^ 0x05, edit[RB_MASK_AT + 1] ^ 0x80]))
    tolerated = edited(masked, RB_STAMP_AT, bytes([(edit[RB_STAMP_AT] + 1) & 0xFF, (edit[RB_STAMP_AT + 1] + 1) & 0xFF]))
    outside_mask = edited(edit, RB_MASK_AT, bytes([edit[RB_MASK_AT] ^ 0x10]))
    outside_range = edited(edit, RB_OUTSIDE_RANGE_AT, bytes([edit[RB_OUTSIDE_RANGE_AT] ^ 0x01]))
    e_basic, e_edit = edited(basic, 4, b'TC1E'), image_bytes(images['image_e_edit'])
    f_e_edit = 'toyclone/files/image_e_edit.tcimg'
    # P43 (schema 0.3.24): the unverified model TC1F (layout a, generation 2)
    f_f_edit = 'toyclone/restore/inputs/image_f_edit.tcimg'
    f_radio, f_new = image_bytes(restore_radio(images)), image_bytes(restore_image(images))
    f_answer = ('TCOK2 TC1F %s\r\n' % RESTORE_FIRMWARE).encode()
    f_backup = ('backup', 'read', r_g2(d_read(f_radio, ident=f_answer)))
    f_write = [f_backup, ('write', 'write', r_g2(d_write(f_radio, f_new, size=RESTORE_IMAGE_SIZE, ident=f_answer))),
               ('read-back', 'read', r_g2(d_read(f_new, size=RESTORE_IMAGE_SIZE, ident=f_answer)))]
    # P45 (schema 0.3.25): the write-as-is pair (image TC1E, radio TC1A) writes the image with the radio's model code
    # at the declared position (the bytes of image_a_edit); the convert pair (image TC1F, radio TC1A) writes the
    # result of the rule image_scaled (offset_scale 1) over the radio's backup, a generation 2 TC1A.
    as_is = edited(image_bytes(images['image_e_edit']), COMPAT_POSITION, basic[COMPAT_POSITION:COMPAT_POSITION + 4])
    assert as_is == edit
    c_radio, c_new = edited(f_radio, COMPAT_POSITION, b'TC1A'), edited(f_new, COMPAT_POSITION, b'TC1A')
    c_answer = ('TCOK2 TC1A %s\r\n' % RESTORE_FIRMWARE).encode()
    c_ok = [('backup', 'read', r_g2(d_read(c_radio, size=RESTORE_IMAGE_SIZE, ident=c_answer))),
            ('write', 'write', r_g2(d_write(c_radio, c_new, size=RESTORE_IMAGE_SIZE, ident=c_answer)))]
    pv = preserve_images(images)
    p_ok = [('backup', 'read', d_read(pv['radio']))]
    # P48 (ADR 0033 WP18): the image is for TC1E, the model with the secret view, and the radio is a TC1A (the pair is
    # declared as write as is; no write-set rule names TC1E), so the backup read is the privileged read. The radio's
    # bytes in the secret range differ from the image's.
    s_radio = edited(basic, SECRET_AT, SECRET_RADIO_BYTES)
    assert s_radio[SECRET_AT:SECRET_AT + SECRET_SIZE] != as_is[SECRET_AT:SECRET_AT + SECRET_SIZE]
    assert basic[SECRET_AT:SECRET_AT + SECRET_SIZE] == as_is[SECRET_AT:SECRET_AT + SECRET_SIZE]
    scenarios = [
        ('success', 'A live write of image_a_edit to a radio that holds image_a_basic, read back equal.', f_edit,
         'ok', ok + [('read-back', 'read', d_read(edit))]),
        ('model_mismatch', 'The radio holds image_a_basic with the model code TC1B: refused after the backup read.',
         f_edit, 'model-mismatch', [('backup', 'read', d_read(edited(basic, 4, b'TC1B')))]),
        ('firmware_mismatch', 'The radio holds image_a_basic with the firmware 1.00: refused after the backup read.',
         f_edit, 'firmware-mismatch', [('backup', 'read', d_read(edited(basic, 8, ascii_field('1.00', 8, 0x20))))]),
        ('size_mismatch', 'A layout b image for a radio of layout b: the one block plan reads 1734 bytes, the image '
         'has 3334.', f_b, 'size-mismatch', [('backup', 'read', d_read(b_basic))]),
        ('disconnect_during_write', 'The radio is gone after the block write at 0: the write ends, nothing is '
         'retried.', f_edit, 'write-disconnected',
         [ok[0], ('write', 'write', d_write(basic, edit, drop_at=0))]),
        ('reconnect_then_read_back', 'After the write the radio is gone for two reopen attempts, then read back '
         'equal.', f_edit, 'ok',
         ok + [('reopen', 'read', d_gone()), ('reopen', 'read', d_gone()), ('read-back', 'read', d_read(edit))]),
        ('read_back_mismatch', 'After the write the radio holds byte %d inverted: the read-back names it.'
         % DRIVER_CORRUPT_AT, f_edit, 'readback-mismatch', ok + [('read-back', 'read', d_read(corrupt))]),
        ('partial_read_back_mismatch', 'The write sends only the changed blocks; afterwards the radio holds byte %d '
         'inverted, in a block that was not written: the read-back names it.' % DRIVER_PARTIAL_CORRUPT_AT, f_edit,
         'readback-mismatch', ok + [('read-back', 'read', d_read(partial_corrupt))]),
        ('all_blocks', 'A live write of image_a_edit with all_blocks: every write block is sent, not only the changed '
         'ones; read back equal.', f_edit, 'ok',
         [ok[0], ('write', 'write', d_write(basic, edit, all_blocks=True)), ('read-back', 'read', d_read(edit))]),
        ('variant_unconfirmed', 'The radio holds image_a_basic with the model code TC1D, a declared variant of TC1A '
         '(schema 0.3.12): without the confirmation of this write the run ends after the backup read, before any '
         'write-path frame.', f_edit, 'variant-confirmation-required',
         [('backup', 'read', d_read(edited(basic, 4, b'TC1D')))]),
        ('variant_confirmed', 'The same radio as variant_unconfirmed, with the explicit confirmation of the variant '
         'difference for this write: the model check passes, the backup is saved, and the unchanged image policy '
         'refuses the image (its header differs from the radio\'s) before any write-path frame.', f_edit,
         'policy-refused', [('backup', 'read', d_read(edited(basic, 4, b'TC1D')))]),
        ('unchanged', 'A live write of image_a_basic to a radio that holds it: the backup is read and saved, nothing '
         'is written.', f_basic_img, 'unchanged', [ok[0]]),
        ('volatile_difference', 'After the write the idle counter of the spare region changed: not a difference.',
         f_edit, 'ok', ok + [('read-back', 'read', d_read(volatile))]),
        ('readback_tolerated', 'After the write the radio holds a masked bit at %d and %d changed, and two bytes of '
         'the commit-rewritten range at %d rewritten (schema 0.3.13): tolerated and counted per declared entry; the '
         'second declared range was not rewritten and is listed with count 0.'
         % (RB_MASK_AT, RB_MASK_AT + 1, RB_STAMP_AT), f_edit, 'ok', ok + [('read-back', 'read', d_read(tolerated))]),
        ('readback_outside_mask', 'After the write the radio holds byte %d with a bit changed that the declared mask '
         'does not cover: the read-back names it.' % RB_MASK_AT, f_edit, 'readback-mismatch',
         ok + [('read-back', 'read', d_read(outside_mask))]),
        ('readback_outside_range', 'After the write the radio holds byte %d changed, the first byte after the last '
         'declared commit-rewritten range: the read-back names it.' % RB_OUTSIDE_RANGE_AT, f_edit,
         'readback-mismatch', ok + [('read-back', 'read', d_read(outside_range))]),
        ('unverified_refused', 'The radio holds the TC1F image (a model that is listed but not verified, schema 0.3.24, '
         'P43) and the write has no allow_unverified flag: the run ends with model-unverified after the backup read, '
         'before any write-path frame.', f_f_edit, 'model-unverified', [f_backup]),
        ('unverified_allowed', 'The same radio as unverified_refused, with the explicit allow_unverified flag of this '
         'write: the write, the read-back and the compare run as for a verified model.', f_f_edit, 'ok', f_write),
        ('compat_refused', 'The radio holds image_a_basic with the model code TC1F and the image is for TC1A: the pack '
         'declares the pair the other way round (image TC1F, radio TC1A, schema 0.3.25, P45), so the run ends with '
         'model-mismatch after the backup read, before any write-path frame.', f_edit, 'model-mismatch',
         [('backup', 'read', d_read(edited(basic, 4, b'TC1F')))]),
        ('compat_as_is', 'The image is for the made-up model TC1E (image_e_edit) and the radio is a TC1A: the pack '
         'declares the pair (image TC1E, radio TC1A) as write as is (schema 0.3.25, P45). The written image is the '
         'image with the radio\'s model code at the declared position, the same bytes as image_a_edit, and the '
         'read-back equals it. The backup read runs before the radio\'s model is known, so it opens under the image\'s '
         'model: it is the privileged read of a TC1E.', f_e_edit, 'ok',
         [('backup', 'read', d_privileged_read(basic)), ('write', 'write', d_write(basic, edit)),
          ('read-back', 'read', d_read(as_is))]),
        ('compat_convert', 'The image is for the unverified model TC1F (generation 2) and the radio is a TC1A of '
         'firmware %s: the pack declares the pair (image TC1F, radio TC1A) as convert by the rule image_scaled with '
         'offset_scale 1 (schema 0.3.25, P45), and the unverified image model needs allow_unverified. The converted '
         'image is the rule\'s result over the radio\'s backup; the read-back equals it.' % RESTORE_FIRMWARE,
         f_f_edit, 'ok', c_ok + [('read-back', 'read', r_g2(d_read(c_new, size=RESTORE_IMAGE_SIZE, ident=c_answer)))]),
        ('preserve_merge', 'The radio\'s backup carries the build number 1337, which chooses the declared set "marked" '
         '(schema 0.3.26, P44): the reserved trailer bytes come from the radio as a whole range and parts of the first '
         'channel record as a bit merge. The written image is the user\'s image with those parts laid in; the '
         'read-back equals it.', F_PRESERVE_USER, 'ok',
         p_ok + [('write', 'write', d_write(pv['radio'], pv['plain'])), ('read-back', 'read', d_read(pv['plain']))]),
        ('preserve_clone', 'The same write as preserve_merge with the explicit clone option of this run: the chosen '
         'set and the parts of the write kind clone (the spare bytes and two nibbles of the second channel record) are '
         'laid in; the read-back equals the merged image.', F_PRESERVE_USER, 'ok',
         p_ok + [('write', 'write', d_write(pv['radio'], pv['clone'])), ('read-back', 'read', d_read(pv['clone']))]),
        ('preserve_readback_mismatch', 'The same write as preserve_merge, but the radio holds the unmerged user image '
         'afterwards: the read-back compares against the merged image and names the first byte of the first merged '
         'part.', F_PRESERVE_USER, 'readback-mismatch',
         p_ok + [('write', 'write', d_write(pv['radio'], pv['plain'])), ('read-back', 'read', d_read(pv['user']))]),
        ('drift_refused', 'The radio is a TC1E, whose declared drift check reads %d bytes at %d, sends the '
         'diagnostics request and reads them again: byte %d changed across the command, so the run ends after the '
         'backup, before any write-path frame.' % (RB_DRIFT_SIZE, RB_DRIFT_AT, RB_DRIFTED_AT), f_e_edit,
         'drift-detected', [('backup', 'read', d_privileged_read(e_basic)),
                            ('drift-check', 'read', d_drift_check(e_basic, RB_DRIFTED_AT))]),
    ]
    # schema 0.3.29 (ADR 0039): the model TC1D declares a mask and a rewritten range of the channel record, the
    # verification read of the channel records and the marker by the tone field. The radio holds image_a_basic and the
    # image is image_a_edit, both with the model code TC1D; the verification read is the fourth session.
    v_basic, v_edit = edited(basic, 4, b'TC1D'), edited(edit, 4, b'TC1D')
    assert v_edit == verify_inputs(images)['image_d_edit.tcimg']
    assert basic[vf_at(VF_NORMAL_RECORD, 7)] == 5 and basic[vf_at(VF_VERIFIED_RECORD, 7)] == 7
    v_ok = [('backup', 'read', d_read(v_basic)), ('write', 'write', d_write(v_basic, v_edit))]
    v_tolerated = edited(v_edit, vf_at(VF_NORMAL_RECORD, VF_MASK_REL), bytes([v_edit[vf_at(VF_NORMAL_RECORD, VF_MASK_REL)] ^ 0x05]))
    v_tolerated = edited(v_tolerated, vf_at(VF_TAIL_RECORD, VF_TAIL_REL),
                         bytes((v_edit[vf_at(VF_TAIL_RECORD, VF_TAIL_REL) + i] + 1) & 0xFF for i in range(VF_TAIL_SIZE)))
    v_caught = edited(v_edit, vf_at(VF_VERIFIED_RECORD, VF_MASK_REL), bytes([v_edit[vf_at(VF_VERIFIED_RECORD, VF_MASK_REL)] ^ 0x05]))
    scenarios += [
        ('verify_accepted', 'A live write to a TC1D (schema 0.3.29): after the write a masked bit of the channel record '
         '%d (normal pass) differs and the tail of the channel record %d was rewritten, both through scoped entries '
         '(offsets relative to the record, applied in every channel record): tolerated and counted. The verification '
         'read of the channel records follows the read-back; the channel record %d (tone code 7, verification pass) is '
         'compared exactly and is equal.' % (VF_NORMAL_RECORD, VF_TAIL_RECORD, VF_VERIFIED_RECORD), VF_INPUT, 'ok',
         v_ok + [('read-back', 'read', d_read(v_tolerated)),
                 ('verification', 'read', d_verification_read(v_tolerated))]),
        ('verify_mismatch', 'The same write as verify_accepted, but the radio holds a masked bit of the channel record '
         '%d (tone code 7, verification pass) changed: the normal read-back would tolerate it through the scoped mask, '
         'the verification read replaces the bytes of the record and compares them exactly, so the run ends with the '
         'read-back difference at byte %d.' % (VF_VERIFIED_RECORD, vf_at(VF_VERIFIED_RECORD, VF_MASK_REL)), VF_INPUT,
         'readback-mismatch',
         v_ok + [('read-back', 'read', d_read(v_caught)), ('verification', 'read', d_verification_read(v_caught))]),
    ]
    scenarios += [
        ('secret_refused', 'The image is for the made-up model TC1E, whose secret view (schema 0.3.13) declares %d bytes '
         'at %d, and the radio is a TC1A whose privileged backup holds other bytes there: the secret guard (ADR 0033 '
         'WP18, P48) ends the run with secret-differs after the privileged backup read, before the backup is saved and '
         'before any write-path frame.' % (SECRET_SIZE, SECRET_AT), f_e_edit, 'secret-differs',
         [('backup', 'read', d_privileged_read(s_radio))]),
        ('secret_allowed', 'The same radio and image as secret_refused, with the explicit allow_secret_change flag of '
         'this write: the backup is saved, the image is written as it is and read back equal, and the written report '
         'lists the secret view that differed.', f_e_edit, 'ok',
         [('backup', 'read', d_privileged_read(s_radio)), ('write', 'write', d_write(s_radio, as_is)),
          ('read-back', 'read', d_read(as_is))]),
    ]
    # P49 (ADR 0033 WP19): the exact payload of a write is stored next to the backup. The first write puts the edited
    # image to a radio that holds the basic one, the second puts the basic image back to the radio that now holds the
    # edited one; both run into one backup folder and the second leaves the first's files as they are.
    scenarios += [
        ('payload_stored', 'A live write of image_a_edit to a radio that holds image_a_basic, read back equal: the '
         'exact payload that the write session sends and the plan of the write are stored before the first write-path '
         'frame (ADR 0033 WP19, P49).', f_edit, 'ok',
         [('backup', 'read', d_read(basic)), ('write', 'write', d_write(basic, edit)),
          ('read-back', 'read', d_read(edit))]),
        ('payload_second', 'A live write of image_a_basic back to the radio that holds image_a_edit, read back equal, '
         'into the backup folder of payload_stored: its payload and plan are stored under their own names and the '
         'files of the write before it stay as they are.', f_basic_img, 'ok',
         [('backup', 'read', d_read(edit)), ('write', 'write', d_write(edit, basic)),
          ('read-back', 'read', d_read(basic))]),
    ]
    payload_sha = {'payload_stored': hashlib.sha256(edit).hexdigest(),
                   'payload_second': hashlib.sha256(basic).hexdigest()}
    found_at = RATE_CANDIDATES[-1]
    scenarios += [
        ('rate_search_found', 'A rate search against a radio that listens at %d only: the first two candidates get '
         'two unanswered probes each, the third answers.' % found_at, None, 'ok',
         [('probe', 'read', d_probe(r, r == found_at)) for r in RATE_CANDIDATES]),
        ('rate_search_none', 'A rate search against a radio that listens at 9600, which is no candidate: every '
         'candidate gets two unanswered probes.', None, 'rate-not-found',
         [('probe', 'read', d_probe(r, False)) for r in RATE_CANDIDATES]),
        ('rate_change', 'A live write of image_a_edit with machines that change the line rate to %d after the ident, '
         'to a radio that switches on command; read back equal.' % RATE_NEW, f_edit, 'ok',
         [('backup', 'read', d_read(basic, rate_change=True)),
          ('write', 'write', d_write(basic, edit, rate_change=True)),
          ('read-back', 'read', d_read(edit, rate_change=True))]),
    ]
    scenarios.append(
        ('identify', 'An identity read: the ident only, answered with the model code TC1A. The firmware is unknown '
         '(empty) and the size is that of the model\'s layout.', None, 'ok', [('identify', 'read', d_identify())]))
    out = {}
    for name, text, image, expect, sessions in scenarios:
        for i, (session, path, rec) in enumerate(sessions, 1):
            driver = {'scenario': name, 'session': session, 'path': path, 'image': image, 'expect': expect,
                      'corrupt_at': None, 'all_blocks': name == 'all_blocks'}
            if name == 'variant_confirmed':
                driver['confirm_variant'] = True
            if name == 'unverified_allowed':
                driver['allow_unverified'] = True
                driver['tolerance'] = []   # TC1F declares no read-back masks
            if name == 'compat_convert':
                driver['allow_unverified'] = True
            if name in ('compat_as_is', 'compat_convert'):
                driver['compatibility'] = {'image_model': 'TC1E' if name == 'compat_as_is' else 'TC1F',
                                           'radio_model': 'TC1A',
                                           'outcome': 'write-as-is' if name == 'compat_as_is' else 'convert',
                                           'conversion': None if name == 'compat_as_is' else 'image_scaled'}
                driver['written'] = 'edit' if name == 'compat_as_is' else 'converted'
            if name in ('secret_refused', 'secret_allowed'):
                driver['secret'] = {'view': SECRET_KEY, 'offset': SECRET_AT, 'size': SECRET_SIZE,
                                    'region': SECRET_REGION}
                driver['allow_secret_change'] = name == 'secret_allowed'
            if name == 'secret_allowed':
                driver['compatibility'] = {'image_model': 'TC1E', 'radio_model': 'TC1A', 'outcome': 'write-as-is',
                                           'conversion': None}
                driver['written'] = 'edit'
            if name in payload_sha:
                driver['payload_sha256'] = payload_sha[name]
            if name == 'payload_second':
                driver['follows'] = 'payload_stored'
            if name == 'identify':
                driver['identity'] = {'model': 'TC1A', 'firmware': '', 'size': len(basic)}
            if expect == 'readback-mismatch':
                driver['corrupt_at'] = DRIVER_PARTIAL_CORRUPT_AT if name.startswith('partial') else DRIVER_CORRUPT_AT
            if name == 'readback_tolerated':
                driver['tolerance'] = rb_tolerance(2, 2)
            if name == 'readback_outside_mask':
                driver['corrupt_at'] = RB_MASK_AT
            if name == 'readback_outside_range':
                driver['corrupt_at'] = RB_OUTSIDE_RANGE_AT
            if name == 'verify_accepted':
                driver['tolerance'] = vf_tolerance(1, 2)
            if name == 'verify_mismatch':
                driver['corrupt_at'] = vf_at(VF_VERIFIED_RECORD, VF_MASK_REL)
            if name == 'drift_refused':
                driver['drift_at'] = RB_DRIFTED_AT
            if name.startswith('preserve_'):
                driver['preserve'] = {'set': 'marked', 'kind': 'clone' if name == 'preserve_clone' else None,
                                      'parts': pv['clone_parts'] if name == 'preserve_clone' else pv['plain_parts']}
                driver['clone'] = name == 'preserve_clone'
                if name == 'preserve_readback_mismatch':
                    driver['corrupt_at'] = min(i for i in range(len(pv['user'])) if pv['user'][i] != pv['plain'][i])
            if name.startswith('rate_search'):
                driver['rate_found'] = found_at if expect == 'ok' else None
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                'events': rec.events, 'driver': driver,
            }
    return out


# ---- the live-set scenarios (conformance/toyclone/live_set/<scenario>/NN-<session>.json, SPEC R10, capability P30,
# schema 0.3.16). One directory per scenario, one transcript per line the driver opens for a live set of the made-up
# model TC1C, which declares the temporary item `squelch` and the link-changing item `backlight` (opted in): the backup
# read, the old-value get, the live set, the restore of the changed temporary items, the read-back and, last, the link
# item. The radio holds volume 5, squelch 2 and backlight 1 (the fake radio's defaults). Each transcript names its
# request (`pairs`, in request order), the result the scenario ends with and, for an interrupt, after how many set
# frames the caller interrupts.
LIVE_SET_SCHEMA_VERSION = '1.0.0'
LIVE_OLD = {'volume': 5, 'squelch': 2, 'backlight': 1}
LIVE_GET = {'volume': b'VOL?\r', 'squelch': b'SQL?\r', 'backlight': b'BL?\r'}
LIVE_ANSWER = {'volume': b'VOL=%d\r', 'squelch': b'SQL=%d\r', 'backlight': b'BL=%d\r'}
LIVE_SET = {'volume': b'VOL %d\r', 'squelch': b'SQL %d\r', 'backlight': b'BL %d\r'}
LIVE_SET_ANSWER = {'volume': b'VOL %d\r', 'squelch': b'OK\r', 'backlight': b'OK\r'}
LIVE_NAK = b'ERR\r'
LIVE_HIGH = 2      # the code of the backlight value "high"


def l_get(items):
    """A read-path live-get session. `items`: (key, answer) with the answer bytes, or None for an unanswered item."""
    rec = d_session()
    for key, answer in items:
        rec.send(LIVE_GET[key])
        if answer is None:
            rec.tick(rec.now + PROTO_TIMEOUT['live'])
        else:
            rec.recv(answer)
    return rec


def l_old(key, late=b''):
    return key, late + LIVE_ANSWER[key] % LIVE_OLD[key]


def l_set(items, drop_at=None):
    """A write-path live-set session. `items`: (key, value, answer) with the answer bytes; the radio is gone after the
    request of the item at index `drop_at`."""
    rec = d_session()
    for i, (key, value, answer) in enumerate(items):
        rec.send(LIVE_SET[key] % value)
        if i == drop_at:
            rec.disconnect()
            return rec
        rec.recv(answer)
    return rec


def l_ok(key, value):
    return key, value, LIVE_SET_ANSWER[key] % value if b'%d' in LIVE_SET_ANSWER[key] else LIVE_SET_ANSWER[key]


def live_set_fixtures(images):
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the live-set scenarios."""
    basic = image_bytes(images['image_a_basic'])
    radio = bytearray(basic)
    radio[4:8] = b'TC1C'
    radio = bytes(radio)
    held = 'toyclone/files/image_a_basic.tcimg'
    backup = ('backup', 'read', d_read(radio))
    restore = ('live-restore', 'write', l_set([l_ok('squelch', 2)]))
    back_sq = ('live-read-back', 'read', l_get([l_old('squelch')]))
    link = ('live-link', 'write', l_set([l_ok('backlight', LIVE_HIGH)]))
    refused_pairs = [['volume', 9], ['squelch', 4], ['backlight', 'high']]
    scenarios = [
        ('refused', 'The radio refuses the first of three requested items: the second is set and restored, the link '
         'item goes last, with no read-back.', refused_pairs, 'ok', None,
         [backup, ('live-get', 'read', l_get([l_old('volume'), l_old('squelch'), l_old('backlight')])),
          ('live-set', 'write', l_set([('volume', 9, LIVE_NAK), l_ok('squelch', 4)])), restore, back_sq, link]),
        ('stray_answer', 'The radio sends a late answer of the previous item before the answer to the squelch get: it '
         'is skipped and no value shifts.', [['volume', 9], ['squelch', 4]], 'ok', None,
         [backup, ('live-get', 'read', l_get([l_old('volume'), l_old('squelch', late=LIVE_ANSWER['volume'] % 5)])),
          ('live-set', 'write', l_set([l_ok('volume', 9), l_ok('squelch', 4)])), restore,
          ('live-read-back', 'read', l_get([('volume', LIVE_ANSWER['volume'] % 9), l_old('squelch')])), ]),
        ('unchanged', 'The requested volume equals the old value: it is reported unchanged, no frame is sent, and it '
         'is neither restored nor read back.', [['volume', 5], ['squelch', 4]], 'ok', None,
         [backup, ('live-get', 'read', l_get([l_old('volume'), l_old('squelch')])),
          ('live-set', 'write', l_set([l_ok('squelch', 4)])), restore, back_sq]),
        ('unanswered_in_backup', 'The radio does not answer the volume get before the set: the item is skipped, no '
         'set frame is sent for it.', [['volume', 9], ['squelch', 4]], 'ok', None,
         [backup, ('live-get', 'read', l_get([('volume', None), l_old('squelch')])),
          ('live-set', 'write', l_set([l_ok('squelch', 4)])), restore, back_sq]),
        ('link_last', 'The link item is the first of the request and the last frame of the run, on its own session '
         'after the read-back, with no read-back of its own.', [['backlight', 'high'], ['volume', 9]], 'ok', None,
         [backup, ('live-get', 'read', l_get([l_old('backlight'), l_old('volume')])),
          ('live-set', 'write', l_set([l_ok('volume', 9)])),
          ('live-read-back', 'read', l_get([('volume', LIVE_ANSWER['volume'] % 9)])), link]),
        ('restore_after_error', 'The radio is gone at the volume set after the squelch was changed: the squelch is '
         'restored on its own line, read back, and the run ends with the original error.',
         [['squelch', 4], ['volume', 9]], 'write-disconnected', None,
         [backup, ('live-get', 'read', l_get([l_old('squelch'), l_old('volume')])),
          ('live-set', 'write', l_set([l_ok('squelch', 4), l_ok('volume', 9)], drop_at=1)), restore, back_sq]),
        ('interrupt', 'The caller interrupts after the first set frame: no further set frame is sent, the squelch is '
         'restored and read back, the link item is never sent, and the run ends with the interrupt code.',
         refused_pairs[1:] + [['volume', 9]], 'live-interrupted', {'after_set_frames': 1},
         [backup, ('live-get', 'read', l_get([l_old('squelch'), l_old('backlight'), l_old('volume')])),
          ('live-set', 'write', l_set([l_ok('squelch', 4)])), restore, back_sq]),
        ('unverified_refused', 'The radio is a TC1C, a model that is listed but not verified (schema 0.3.24, P43), '
         'and the live set has no allow_unverified flag: the run ends with model-unverified after the backup read, '
         'before any set frame.', [['squelch', 4]], 'model-unverified', None, [backup]),
        ('interrupt_before_set', 'The caller interrupts before the first set frame: no write-path frame is sent and '
         'nothing is restored.', [['squelch', 4]], 'live-interrupted', {'after_set_frames': 0},
         [backup, ('live-get', 'read', l_get([l_old('squelch')]))]),
    ]
    out = {}
    for name, text, pairs, expect, interrupt, sessions in scenarios:
        for i, (session, path, rec) in enumerate(sessions, 1):
            driver = {'scenario': name, 'session': session, 'path': path, 'radio_holds': held, 'radio_model': 'TC1C',
                      'pairs': pairs, 'expect': expect, 'interrupt': interrupt,
                      'allow_unverified': name != 'unverified_refused'}
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': LIVE_SET_SCHEMA_VERSION, 'description': '%s Session %d: %s.' % (text, i, session),
                'events': rec.events, 'live_set': driver,
            }
    return out



# ---- the restore scenarios (conformance/toyclone/restore/<scenario>/NN-<session>.json, SPEC R10, capability P31 and
# F25, schema 0.3.17). One directory per scenario, one transcript per line the driver opens for a restore run of the
# made-up model TC1F: the write step (the backup read, the write, the read-back), the restart probes (the identify
# machine on its own read-path line: silent until the radio has restarted, then answered with the model of the written
# image) and the live-set step (as in the live-set scenarios). The radio holds the unverified layout a image, the file restores
# the same image with another channel, both with the model code TC1F. The request lists the items in reverse order; the driver sets them in
# the order the pack declares (squelch, then the link item backlight). The inputs are the two containers: the
# radio-read one is restored, the new-file one is refused before any line opens (a scenario without a transcript).
RESTORE_SCHEMA_VERSION = '1.0.0'
RESTORE_IMAGE_SIZE = PROTO_IMAGE_SIZE   # the block plan of the model TC1F (layout a)
RESTORE_FIRMWARE = '2.10'          # generation 2 (firmware from 2.00 on): the machines accept the `TCOK2` ident answer
RESTORE_SILENT_PROBES = 2        # probes the radio leaves unanswered after its read-back before it has restarted
RESTORE_TIMEOUT_PROBES = 4       # probes of a radio that never restarts: limit 2000 ms, poll 100 ms, ident wait 500 ms
RESTORE_PAIRS = [['backlight', 'high'], ['squelch', 4]]


RESTORE_INTERRUPT_WRITE_SENDS = 8   # frames the write session sent when the interrupt of `write_interrupted` was raised


def r_prefix(rec, sends):
    """The first `sends` sent frames of a recording with the answers that precede the next send; nothing after."""
    out, n = [], 0
    for e in rec.events:
        if 'send' in e:
            if n == sends:
                break
            n += 1
        out.append(e)
    cut = Recorder()
    cut.events, cut.now = out, rec.now
    return cut


def r_probe(answer=None):
    """A restart probe: one read-path line with the ident only, silent (None) or answered `answer`."""
    rec = d_session()
    rec.send(IDENT_REQ)
    if answer is None:
        rec.tick(rec.now + PROTO_TIMEOUT['ident'])
    else:
        rec.recv(answer)
    return rec


def restore_radio(images):
    """The image the radio holds in the restore scenarios: layout a with the model code TC1F (made up, unverified)."""
    return dict(images['image_a_basic'], model='TC1F', firmware=RESTORE_FIRMWARE)


def restore_image(images):
    """The image the restore scenarios write: the TC1F image of layout a with another channel (the title is in the
    preserved header)."""
    return dict(images['image_a_edit'], model='TC1F', firmware=RESTORE_FIRMWARE)


def r_g2(rec):
    """A session of generation 2 (the firmware of the restore image): its own ident request and end frame."""
    for e in rec.events:
        if e.get('send') == IDENT_REQ.hex():
            e['send'] = b'TC2?\r\n'.hex()
        if e.get('send') == END_REQ.hex():
            e['send'] = b'TC2END\r\n'.hex()
    return rec


def restore_inputs(images):
    """-> {'<name>': bytes} of the restore inputs: the two containers and the plain image of the made-up model TC1F
    (generation 2: its firmware is not in the known list of the check, so the image is not a file fixture)."""
    edit = restore_image(images)
    blob = blob_pattern(BLOB)
    return {'image_f_edit.tcimg': image_bytes(edit),
            'container_radio_read.tcx': container_bytes(edit, 2, 'TCW 2.2.0', blob, 3, 'radio_read'),
            'container_new_file.tcx': container_bytes(edit, 2, 'TCW 2.2.0', blob, 0, 'new_file')}


def restore_fixtures(images):
    """-> {'<scenario>/<NN>-<session>.json': transcript} of the restore scenarios, and the inputs."""
    radio = image_bytes(restore_radio(images))
    new = image_bytes(restore_image(images))
    assert radio != new and len(radio) == len(new) == RESTORE_IMAGE_SIZE
    firmware = RESTORE_FIRMWARE
    answer = ('TCOK2 TC1F %s\r\n' % firmware).encode()
    corrupt = bytearray(new)
    corrupt[DRIVER_CORRUPT_AT] ^= 0xFF
    other = image_bytes(images['image_a_basic'])       # a TC1A image: another model than the written one
    write_step = [('backup', 'read', r_g2(d_read(radio, ident=answer))),
                  ('write', 'write', r_g2(d_write(radio, new, size=RESTORE_IMAGE_SIZE, ident=answer))),
                  ('read-back', 'read', r_g2(d_read(new, size=RESTORE_IMAGE_SIZE, ident=answer)))]
    live_step = [('live-backup', 'read', r_g2(d_read(new, size=RESTORE_IMAGE_SIZE, ident=answer))),
                 ('live-get', 'read', l_get([l_old('squelch'), l_old('backlight')])),
                 ('live-set', 'write', l_set([l_ok('squelch', 4)])),
                 ('live-restore', 'write', l_set([l_ok('squelch', 2)])),
                 ('live-read-back', 'read', l_get([l_old('squelch')])),
                 ('live-link', 'write', l_set([l_ok('backlight', LIVE_HIGH)]))]
    probes = lambda silent, last='answer': (
        [('restart-probe', 'read', r_probe()) for _ in range(silent)] +
        ([('restart-probe', 'read', r_probe(answer))] if last == 'answer' else []))
    scenarios = [
        ('full', 'A complete run: the write step, two silent restart probes, one answered probe, then the live sets in '
         'the declared order (squelch, restored and read back; the link item last).', 'container_radio_read.tcx', 'ok',
         None, write_step + probes(RESTORE_SILENT_PROBES) + live_step),
        ('restart_timeout', 'The radio never answers after the write step: the probes run until the declared limit, '
         'then the run ends with restore-restart-timeout at step restart; no live-set line opens.',
         'container_radio_read.tcx', 'restore-restart-timeout', 'restart',
         write_step + probes(RESTORE_TIMEOUT_PROBES, last='silent')),
        ('write_failed', 'The read-back of the write step differs: the run ends with readback-mismatch at step write; '
         'no restart probe opens.', 'container_radio_read.tcx', 'readback-mismatch', 'write',
         [write_step[0], write_step[1], ('read-back', 'read', r_g2(d_read(bytes(corrupt), size=RESTORE_IMAGE_SIZE, ident=answer)))]),
        ('live_set_failed', 'The backup read of the live-set step shows another model than the written one: the run '
         'ends with model-mismatch at step live-set; nothing is set.', 'container_radio_read.tcx', 'model-mismatch',
         'live-set', write_step + probes(0) + [('live-backup', 'read', r_g2(d_read(other, size=RESTORE_IMAGE_SIZE, ident=answer)))]),
        ('write_interrupted', 'The caller\'s interrupt is raised from the 14th progress point of the run, inside the '
         'write session after its first write frame: no further write frame is sent, no read-back, restart probe or '
         'live-set line opens, and the run ends with interrupted at step write. The backup stays stored.',
         'container_radio_read.tcx', 'interrupted', 'write',
         [write_step[0], ('write', 'write', r_prefix(write_step[1][2], RESTORE_INTERRUPT_WRITE_SENDS))], 14),
        ('readback_interrupted', 'The caller\'s interrupt is raised during the read-back, after the last write frame: '
         'the read-back runs to the end and is compared, then the run ends with interrupted at step restart before '
         'any probe frame.', 'container_radio_read.tcx', 'interrupted', 'restart', write_step, 15),
        ('probe_interrupted', 'The caller\'s interrupt is raised during the first restart probe: no second probe and '
         'no live-set line opens, and the run ends with interrupted at step restart.', 'container_radio_read.tcx',
         'interrupted', 'restart', write_step + probes(1, last='silent'), 24),
        ('unverified_refused', 'The radio is a TC1F, a model that is listed but not verified (schema 0.3.24, P43), '
         'and the restore has no allow_unverified flag: the run ends with model-unverified at step write after the '
         'backup read; no write-path frame is sent and no restart probe opens.', 'container_radio_read.tcx',
         'model-unverified', 'write', [write_step[0]]),
        ('new_file_refused', 'The container is in the new-file state: refused with backup-not-radio-read before any '
         'line opens, so the scenario has no transcript.', 'container_new_file.tcx', 'backup-not-radio-read', None, []),
    ]
    out = {}
    for name, text, file, expect, step, sessions, *ask in scenarios:
        info = {'scenario': name, 'path': 'toyclone/restore/inputs/' + file, 'radio_model': 'TC1F',
                'items': RESTORE_PAIRS, 'expect': expect, 'failed_step': step,
                'allow_unverified': name != 'unverified_refused'}
        if ask:
            info['interrupt_ask'] = ask[0]
        if not sessions:
            out['%s/scenario.json' % name] = {'schema_version': RESTORE_SCHEMA_VERSION, 'description': text,
                                              'restore': info}
        for i, (session, path, rec) in enumerate(sessions, 1):
            driver = dict(info, session=session, path_of_line=path)
            out['%s/%02d-%s.json' % (name, i, session)] = {
                'schema_version': RESTORE_SCHEMA_VERSION, 'description': '%s Session: %s.' % (text, session),
                'events': rec.events, 'restore': driver,
            }
    return out


# ---- the purge scenario (conformance/toyclone/purge/, SPEC R10, capability P21 and P22)
# A made-up cable that sends stray bytes when the line opens. The transcript is what a session of the sequence
# clone_read_purge (schema 0.3.8: port reset, then a drain after the open) sees: the reset's modem lines, the line
# settings, the stray bytes of the drain, the purge control, then the ordinary clone read. It lives apart from
# conformance/toyclone/driver/, whose scenarios the plain driver replays. The transcript schema is 0.1.1 (the purge
# control kind).
PURGE_SCHEMA_VERSION = '1.0.0'
PURGE_STRAY = bytes([0xDE, 0xAD, 0x00, 0x7F])      # made-up noise at open


def purge_fixtures(images):
    """-> {'<scenario>.json': transcript} of the purge scenarios."""
    basic = image_bytes(images['image_a_basic'])
    rec = Recorder()
    rec.events.append({'control': {'kind': 'modem', 'dtr': False, 'rts': False}})
    rec.events.append({'control': {'kind': 'modem', 'dtr': True, 'rts': True}})
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.recv(PURGE_STRAY)
    rec.events.append({'control': {'kind': 'purge'}})
    clone_read_events(basic, rec)
    doc = {
        'schema_version': PURGE_SCHEMA_VERSION,
        'description': 'A clone read of a cable that sends %d stray bytes when the line opens, with the sequence '
                       'clone_read_purge: the port is reset, the stray bytes are drained and purged, then the '
                       'ident and the blocks are read.' % len(PURGE_STRAY),
        'events': rec.events,
        'purge': {'sequence': 'clone_read_purge', 'plain_sequence': 'clone_read', 'image': 'toyclone/files/image_a_basic.tcimg',
                  'stray': PURGE_STRAY.hex(), 'discarded': [PURGE_STRAY.hex()], 'settle_ms': 40, 'window_ms': 20},
    }
    return {'stray_bytes.json': doc}


# ---- the radio-started scenarios (conformance/toyclone/radio_started/, SPEC R10, capability P25, schema 0.3.10)
# A made-up radio whose operator starts the send. The transcript is what a session of the sequence
# clone_read_radio_started sees: the line settings, then the radio's first block before any host frame, then, after
# every block, the host's acknowledgement and the radio's next block. The second scenario is a radio that never
# starts: the session sees only the line settings and the first-frame wait running out.
RADIO_STARTED_SCHEMA_VERSION = '1.0.0'
RADIO_STARTED_FIRST_FRAME_MS = 30000   # the made-up first_frame_ms of the sequence


def radio_started_fixtures(images):
    """-> {'<scenario>.json': transcript} of the radio-started scenarios."""
    basic = image_bytes(images['image_a_basic'])
    image = 'toyclone/files/image_a_basic.tcimg'
    blocks = p_blocks()
    out = {}

    def doc(name, description, rec, **info):
        info.update(image=image, scenario=name, sequence='clone_read_radio_started',
                    first_frame_ms=RADIO_STARTED_FIRST_FRAME_MS)
        return {'schema_version': RADIO_STARTED_SCHEMA_VERSION, 'description': description, 'events': rec.events,
                'radio_started': info}

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    for i, (a, n) in enumerate(blocks):
        rec.recv(p_read_ans(a, basic[a:a + n]), PROTO_CHUNK)
        rec.send(p_block_ack(a))
    out['radio_started.json'] = doc(
        'radio_started', 'A clone read that the radio starts: the host sends nothing until the first block arrives, '
        'then acknowledges every block with 4B addr chk and the radio sends the next one.', rec, outcome='ok')

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.tick(RADIO_STARTED_FIRST_FRAME_MS)
    out['never_starts.json'] = doc(
        'never_starts', 'A radio that never starts its send: the host sends nothing and the wait for the first '
        'frame ends with timeout after %d ms.' % RADIO_STARTED_FIRST_FRAME_MS, rec, outcome='timeout')
    return out


# ---- the prepared-read scenarios (conformance/toyclone/prepared/, SPEC R10, capability P41, schema 0.3.20)
# A made-up radio that answers the prepare request TCPREP? with its image size after a delay. The transcript is what a
# read of the mode prepared sees: the line settings, the prepare frame, the answer (late or never in the failures) and
# then the block reads up to the size of the answer. The declared wait for the answer is 1500 ms.
PREPARED_SCHEMA_VERSION = '1.0.0'
PREPARE_REQ = b'TCPREP?\r\n'
PREPARE_WAIT_MS = 1500   # the made-up wait_ms of the prepared_read declaration
PREPARED_DELAY_MS = 700  # the delay of the answer of the success scenario


def prepare_answer(size):
    return b'TCPREP=' + struct.pack('>H', size) + b'\r\n'


def prepared_fixtures(images):
    """-> {'<scenario>.json': transcript} of the prepared-read scenarios."""
    basic = image_bytes(images['image_a_basic'])
    image = 'toyclone/files/image_a_basic.tcimg'
    out = {}

    def doc(name, description, rec, expect, delay):
        info = {'image': image, 'scenario': name, 'mode': 'prepared', 'wait_ms': PREPARE_WAIT_MS, 'delay_ms': delay,
                'expect': expect}
        return {'schema_version': PREPARED_SCHEMA_VERSION, 'description': description, 'events': rec.events,
                'prepared': info}

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.send(PREPARE_REQ)
    rec.now = PREPARED_DELAY_MS
    rec.recv(prepare_answer(len(basic)))
    for a, n in p_blocks():
        rec.send(p_read_req(a, n))
        rec.recv(p_read_ans(a, basic[a:a + n]), PROTO_CHUNK)
    out['success.json'] = doc(
        'success', 'A prepared read: the radio answers the prepare request with its size of %d bytes after %d ms, '
        'inside the wait of %d ms; only then are the blocks read up to that size.'
        % (len(basic), PREPARED_DELAY_MS, PREPARE_WAIT_MS), rec, 'ok', PREPARED_DELAY_MS)

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.send(PREPARE_REQ)
    rec.tick(PREPARE_WAIT_MS)
    out['missing_answer.json'] = doc(
        'missing_answer', 'The radio never answers the prepare request: the wait of %d ms ends with machine-failed '
        'at the step prepare, and no block request is sent.' % PREPARE_WAIT_MS, rec, 'machine-failed', None)

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.send(PREPARE_REQ)
    rec.now = PREPARE_WAIT_MS
    rec.recv(prepare_answer(len(basic)))
    out['late_answer.json'] = doc(
        'late_answer', 'The radio answers the prepare request 5 ms after the wait of %d ms: the run ends with '
        'machine-failed at the step prepare, and no block request is sent.' % PREPARE_WAIT_MS, rec,
        'machine-failed', PREPARE_WAIT_MS + 5)
    return out


# ---- the timing scenarios (conformance/toyclone/timing/, SPEC R10, capabilities P23 and P24, schema 0.3.9)
# Made-up cable behaviors that the declared timing and retry of the sequences clone_read_timed and clone_write_timed
# answer: a first answer that comes late, a lost block answer, an ident answer that repeats itself, and a write
# session whose backup read loses a block answer (nothing on the write path is repeated). Each transcript is what the
# session of the named sequence sees; the plain sequences see the same bytes and fail as the scenario says.
TIMING_SCHEMA_VERSION = '1.0.0'
TIMING_SLOW_MS = 900     # the first answer comes this long after the request (above the 500 ms of the ident step)
TIMING_LOST_BLOCK = 1    # the index of the block whose answer is lost
TIMING_COPIES = 2        # extra copies of the ident answer


def timing_fixtures(images):
    """-> {'<scenario>.json': transcript} of the timing scenarios."""
    basic = image_bytes(images['image_a_basic'])
    edit = image_bytes(images['image_a_edit'])
    image = 'toyclone/files/image_a_basic.tcimg'
    blocks = p_blocks()
    out = {}

    def doc(name, description, rec, **info):
        info.update(image=image, scenario=name)
        return {'schema_version': TIMING_SCHEMA_VERSION, 'description': description, 'events': rec.events,
                'timing': info}

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.send(IDENT_REQ)
    rec.now = TIMING_SLOW_MS
    rec.recv(IDENT_ANS)
    for a, n in blocks:
        rec.send(p_read_req(a, n))
        rec.recv(p_read_ans(a, basic[a:a + n]), PROTO_CHUNK)
    out['slow_first_answer.json'] = doc(
        'slow_first_answer', 'A clone read whose first answer comes %d ms after the ident request: the sequence '
        'clone_read_timed waits for it, the plain clone_read times out at its 500 ms.' % TIMING_SLOW_MS, rec,
        sequence='clone_read_timed', plain_sequence='clone_read', slow_ms=TIMING_SLOW_MS)

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.send(IDENT_REQ)
    rec.recv(IDENT_ANS)
    for i, (a, n) in enumerate(blocks):
        rec.send(p_read_req(a, n))
        if i == TIMING_LOST_BLOCK:
            rec.send(p_read_req(a, n))
        rec.recv(p_read_ans(a, basic[a:a + n]), PROTO_CHUNK)
    out['lost_block_answer.json'] = doc(
        'lost_block_answer', 'A clone read in which the answer to block %d is lost: the sequence clone_read_timed '
        'drains the line and sends the same request again once; the plain clone_read times out.' % TIMING_LOST_BLOCK,
        rec, sequence='clone_read_timed', plain_sequence='clone_read', lost_block=TIMING_LOST_BLOCK,
        window_ms=20, pause_ms=50)

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.send(IDENT_REQ)
    rec.recv(IDENT_ANS)
    for i, (a, n) in enumerate(blocks):
        rec.send(p_read_req(a, n))
        if i == 0:
            for _ in range(TIMING_COPIES):
                rec.recv(IDENT_ANS)
        rec.recv(p_read_ans(a, basic[a:a + n]), PROTO_CHUNK)
    out['repeated_start_answer.json'] = doc(
        'repeated_start_answer', 'A clone read whose radio sends its ident answer %d more times after the first: '
        'the sequence clone_read_timed drops the copies and sends the frames of a clean read; the plain clone_read '
        'ends with unexpected-answer.' % TIMING_COPIES, rec, sequence='clone_read_timed',
        plain_sequence='clone_read', copies=TIMING_COPIES)

    rec = Recorder()
    rec.events.append({'control': dict(DRIVER_LINE)})
    rec.send(IDENT_REQ)
    rec.recv(IDENT_ANS)
    for i, (a, n) in enumerate(blocks):
        rec.send(p_read_req(a, n))
        if i == TIMING_LOST_BLOCK:
            break
        rec.recv(p_read_ans(a, basic[a:a + n]), PROTO_CHUNK)
    out['write_lost_backup.json'] = doc(
        'write_lost_backup', 'A clone write whose backup read loses the answer to block %d: the sequence '
        'clone_write_timed declares a block-read retry, but nothing on the write path is repeated, so the run ends '
        'with timeout after one request for that block and no write frame.' % TIMING_LOST_BLOCK, rec,
        sequence='clone_write_timed', edit='toyclone/files/image_a_edit.tcimg', lost_block=TIMING_LOST_BLOCK)
    assert edit != basic
    return out


# ---- the generation scenarios (conformance/toyclone/generation/, SPEC R8, R10, capability P29, schema 0.3.11)
# Made-up radios of the two protocol generations of toyclone and the variant query of the identify exchange. Generation 1
# is the command set the kit has always spoken (firmware below 2.00); generation 2 starts at 2.00 with its own ident
# request TC2? (answered TCOK2 <model> <firmware>) and its own end frame TC2END. The minimum firmware is 0.90. The
# identify exchange asks TCVAR? of a TC1B only: the declared error reply TCVAR ERR 7 means the sub-model TC1C. Each
# transcript is what one session sees; the scenarios that end below the minimum show the sessions that are refused.
GENERATION_SCHEMA_VERSION = '1.0.0'
GENERATION_MINIMUM = '0.90'
IDENT_G2_REQ, END_G2_REQ = b'TC2?\r\n', b'TC2END\r\n'
VARIANT_REQ, VARIANT_ERR = b'TCVAR?\r\n', b'TCVAR ERR 7\r\n'
FIRMWARE_AT = 8        # the firmware field of the image header: offset and size
FIRMWARE_SIZE = 8


def g2_ident_answer(model, firmware):
    return ('TCOK2 %s %s\r\n' % (model, firmware)).encode()


def with_firmware(data, firmware):
    out = bytearray(data)
    out[FIRMWARE_AT:FIRMWARE_AT + FIRMWARE_SIZE] = ascii_field(firmware, FIRMWARE_SIZE, 0x20)
    return bytes(out)


def generation_fixtures(images):
    """-> {'<scenario>.json': transcript} of the generation scenarios."""
    basic = image_bytes(images['image_a_basic'])
    b_basic = image_bytes(images['image_b_basic'])
    out = {}

    def doc(name, description, rec, **info):
        info.update(scenario=name)
        return {'schema_version': GENERATION_SCHEMA_VERSION, 'description': description, 'events': rec.events,
                'generation': info}

    def identify(model, firmware, query=None):
        rec = d_session()
        rec.send(IDENT_REQ)
        rec.recv(g2_ident_answer(model, firmware))
        if query is not None:
            rec.send(VARIANT_REQ)
            rec.recv(query)
        return rec

    def read_g2(radio):
        rec = d_read(radio)
        for e in rec.events:
            if e.get('send') == IDENT_REQ.hex():
                e['send'] = IDENT_G2_REQ.hex()
            if e.get('recv') == IDENT_ANS.hex():
                e['recv'] = g2_ident_answer('TC1A', FIRMWARE_G2).hex()
        return rec

    FIRMWARE_G2 = '2.10'
    image = 'toyclone/files/image_a_basic.tcimg'
    f_edit = 'toyclone/files/image_a_edit.tcimg'
    g1 = {'model': 'TC1A', 'firmware': '1.01', 'size': len(basic)}
    g2 = dict(g1, firmware=FIRMWARE_G2)
    out['read_g1.json'] = doc(
        'read_g1', 'A clone read of a generation 1 radio (firmware 1.01): the ident TC?, answered TCOK TC1A, and the '
        'block frames; no frame of generation 2.', d_read(basic), image=image, firmware='1.01', identity=g1,
        expect='ok')
    out['read_g2.json'] = doc(
        'read_g2', 'A clone read of a generation 2 radio (firmware %s): its own ident TC2?, answered TCOK2 TC1A %s, '
        'and the block frames.' % (FIRMWARE_G2, FIRMWARE_G2), read_g2(with_firmware(basic, FIRMWARE_G2)), image=image,
        firmware=FIRMWARE_G2, identity=g2, expect='ok')
    out['identify_g2.json'] = doc(
        'identify_g2', 'An identity read of a generation 2 radio: the ident TC?, answered TCOK2 TC1A %s, which names '
        'the firmware; TC1A has no variant query.' % FIRMWARE_G2, identify('TC1A', FIRMWARE_G2), image=image,
        identity=g2, expect='ok')
    out['identify_variant.json'] = doc(
        'identify_variant', 'An identity read of a TC1B: the ident, then the variant query TCVAR?, answered with the '
        'declared error reply TCVAR ERR 7, which selects the sub-model TC1C.',
        identify('TC1B', FIRMWARE_G2, VARIANT_ERR), image='toyclone/files/image_b_basic.tcimg',
        identity={'model': 'TC1C', 'firmware': FIRMWARE_G2, 'size': len(b_basic)}, expect='ok')
    low = '0.50'
    out['identify_below_minimum.json'] = doc(
        'identify_below_minimum', 'An identity read of a radio whose answer names the firmware %s, below the minimum '
        '%s: refused with firmware-below-minimum.' % (low, GENERATION_MINIMUM), identify('TC1A', low), image=image,
        identity=dict(g1, firmware=low), expect='firmware-below-minimum', minimum=GENERATION_MINIMUM)
    out['write_below_minimum.json'] = doc(
        'write_below_minimum', 'A live write of image_a_edit to a radio whose backup holds the firmware %s, below the '
        'minimum %s: the backup read ends the session and nothing is written, so no write-path frame is sent.'
        % (low, GENERATION_MINIMUM), d_read(with_firmware(basic, low)), image=image, edit=f_edit, firmware=low,
        identity=dict(g1, firmware=low), expect='firmware-below-minimum', minimum=GENERATION_MINIMUM)
    return out


# ---- the differential gate corpus (conformance/toyclone/gate/corpus.json, ADR 0012)
# Frames are built from the protocol facts above and the made-up live commands; the decisions come from the reference
# twin over packs/toyclone/spec/protocol.json. The Rust gate replays the corpus in the integration tier of the pack (packs/toyclone/tests/integration).
GATE_SEED = 0x7C1A
LIVE_KEYS = ('VOL', 'SQL', 'BL')
GATE_CONFIGS = [
    {'name': 'read', 'path': 'read', 'opt_ins': [], 'target': None, 'bounds': {'image_length': PROTO_IMAGE_SIZE}},
    {'name': 'read_opt_in', 'path': 'read', 'opt_ins': ['tc_diagnostics'], 'target': None,
     'bounds': {'image_length': PROTO_IMAGE_SIZE}},
    {'name': 'read_without_bound', 'path': 'read', 'opt_ins': [], 'target': None, 'bounds': {}},
    {'name': 'write', 'path': 'write', 'opt_ins': [], 'target': None, 'bounds': {'image_length': PROTO_IMAGE_SIZE}},
    {'name': 'write_opt_in', 'path': 'write', 'opt_ins': ['tc_diagnostics'], 'target': None,
     'bounds': {'image_length': PROTO_IMAGE_SIZE}},
    {'name': 'write_target', 'path': 'write', 'opt_ins': [], 'target': 'TC1B',
     'bounds': {'image_length': PROTO_IMAGE_SIZE}},
    {'name': 'write_bound', 'path': 'write', 'opt_ins': [], 'target': 'TC1A', 'bounds': {'image_length': 1024}},
]
GATE_CLASSES = ('random', 'mutated', 'boundary', 'wrong_mode', 'broken_framing')


class Lcg:
    """A 64-bit linear congruential generator (Knuth's MMIX constants): the same numbers on every Python."""

    def __init__(self, seed):
        self.state = seed

    def next(self, n):
        self.state = (self.state * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (self.state >> 33) % n

    def pick(self, seq):
        return seq[self.next(len(seq))]


def live(text):
    return text.encode('ascii') + b'\r'


def admitted_seeds():
    """Frames the toyclone machines send: ident, block reads and writes of the plan, end, live get and set forms."""
    seeds = [IDENT_REQ, END_REQ, b'TCDIAG?\r\n', RATE_REQ]
    seeds += [p_read_req(a, n) for a, n in p_blocks()]
    seeds += [p_write_req(a, bytes((a + i) & 0xFF for i in range(n))) for a, n in p_blocks()[:2]]
    seeds += [live(k + '?') for k in LIVE_KEYS]
    seeds += [live('VOL 7'), live('SQL 3'), live('BL 1'), live('BL 2')]
    return seeds


def gate_frames():
    """(class, frame) pairs, in a fixed order."""
    rng = Lcg(GATE_SEED)
    out = []
    for _ in range(24):
        if rng.next(3) == 0:
            out.append(('random', bytes(rng.next(256) for _ in range(1 + rng.next(10)))))
        else:
            key = rng.pick(LIVE_KEYS + ('XX', 'LCK', 'TC'))
            sep = rng.pick(('?', ' ', ' ', ''))
            value = str(rng.next(40)) if sep == ' ' else ''
            term = rng.pick(('\r', '\r', '\r\n', ''))
            out.append(('random', (key + sep + value + term).encode('ascii')))
    seeds = admitted_seeds()
    for _ in range(30):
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
    out += [('mutated', f) for f in seeds]
    edge = PROTO_IMAGE_SIZE
    for a, n in ((0, 1), (0, 256), (edge - 256, 256), (edge - 255, 256), (edge - 1, 1), (edge, 1), (0, 0),
                 (0, 257), (1024 - 256, 256), (1024 - 255, 256)):
        out.append(('boundary', p_read_req(a, n)))
    for a, n in ((0, 1), (edge - 4, 4), (edge - 3, 4), (1024 - 4, 4), (1024 - 3, 4), (0, 256), (0, 257)):
        out.append(('boundary', p_write_req(a, bytes(n))))
    for text in ('VOL 0', 'VOL 31', 'VOL 32', 'SQL 0', 'SQL 9', 'SQL 10', 'BL 0', 'BL 2', 'BL 3', 'BL 9', 'BL 10'):
        out.append(('boundary', live(text)))
    for kind in (0x41, 0x57, 0x53, 0x15):
        out.append(('wrong_mode', p_seal(p_head(kind, 0, 16))))
    for kind in (0x52, 0x41, 0x58):
        out.append(('wrong_mode', p_seal(p_head(kind, 0, 4) + bytes(4))))
    for text in ('VOX 7', 'BLL 1', 'SQ 3', 'vol 7'):
        out.append(('wrong_mode', live(text)))
    read, write = p_read_req(0, 16), p_write_req(0, bytes(4))
    broken = [read[:-1] + bytes([read[-1] ^ 1]), read + b'\x00', read[:-1], write[:-1] + bytes([write[-1] ^ 0xFF]),
              write[:-2] + write[-1:], p_seal(p_head(0x57, 0, 5) + bytes(4)), b'VOL 7', b'VOL 7\r\r', b'VOL 7a\r',
              b'VOL \r', b'TC?\r', b'TCEND\n']
    out += [('broken_framing', f) for f in broken]
    out += padded_gate_frames()
    return out


# The made-up padded request framing tc_padded_request of the toyclone protocol (schema 0.3.22, capability P38): 32
# bytes, the valid length in byte 1, padding of PAD_BYTE up to the last byte, a trailing sum8 over everything before it.
PAD_SIZE = 32
PAD_BYTE = 0xA5


def pad_valid_read(address):
    """The valid bytes of a padded read request: kind 0x50, valid length 4, address."""
    return bytes([0x50, 4]) + address.to_bytes(2, 'big')


def pad_valid_write(address, data):
    """The valid bytes of a padded block write: kind 0x51, valid length, address, data length, data."""
    return bytes([0x51, 5 + len(data)]) + address.to_bytes(2, 'big') + bytes([len(data)]) + data


def pad_frame(valid, vlen=None, pad=PAD_BYTE, size=PAD_SIZE, coverage='padded', fix=True):
    """A padded frame: valid bytes (length field set to `vlen`, default the true length), padding, checksum."""
    body = bytearray(valid)
    body[1] = len(valid) if vlen is None else vlen
    frame = bytearray(body) + bytes([pad]) * (size - 1 - len(body)) + b'\x00'
    if fix:
        end = size - 1 if coverage == 'padded' else len(body)
        frame[-1] = sum(frame[:end]) & 0xFF
    return bytes(frame)


def padded_gate_frames():
    """Padded cases, appended after every other case, under the existing classes only."""
    out = []
    read, write = pad_valid_read(0x0010), pad_valid_write(0x0020, bytes(range(1, 9)))
    good_read, good_write = pad_frame(read), pad_frame(write)
    out += [('mutated', good_read), ('boundary', good_write)]
    out += [('mutated', pad_frame(pad_valid_read(a))) for a in (0, 1734, 1735)]
    out += [('boundary', pad_frame(pad_valid_write(a, bytes(n)))) for a, n in
            ((0, 1), (1730, 4), (1731, 4), (1022, 4), (1024 - 8, 8), (1024 - 7, 8), (0, 16), (0, 17))]
    out += [('mutated', pad_frame(pad_valid_read(a))) for a in (1727, 1728, 1734)]
    cmd_in_pad = bytearray(good_read)
    cmd_in_pad[4:4 + len(p_read_req(0, 16))] = p_read_req(0, 16)
    cmd_in_pad[-1] = sum(cmd_in_pad[:-1]) & 0xFF
    end_in_pad = bytearray(good_read)
    end_in_pad[4:4 + len(END_REQ)] = END_REQ
    end_in_pad[-1] = sum(end_in_pad[:-1]) & 0xFF
    out += [('wrong_mode', pad_frame(read, pad=0x00)),
            ('wrong_mode', pad_frame(read, pad=0xA5)[:4] + b'\xa6' + pad_frame(read, pad=0xA5)[5:-1]
             + bytes([(sum(pad_frame(read)[:-1]) + 1) & 0xFF])),
            ('wrong_mode', pad_frame(read, coverage='unpadded')),
            ('wrong_mode', pad_frame(write, coverage='unpadded')),
            ('wrong_mode', read), ('wrong_mode', write),
            ('wrong_mode', bytes(cmd_in_pad)), ('wrong_mode', bytes(end_in_pad)),
            ('wrong_mode', pad_frame(read, pad=0x41))]
    for vlen in (3, 5, 2, 1, 0, 31, 32, 255):
        out.append(('broken_framing', pad_frame(read, vlen=vlen)))
    out += [('broken_framing', pad_frame(write, vlen=len(write) - 1)),
            ('broken_framing', pad_frame(write, vlen=len(write) + 1)),
            ('broken_framing', good_read[:-1] + bytes([good_read[-1] ^ 1])),
            ('broken_framing', good_write[:-1] + bytes([good_write[-1] ^ 0xFF])),
            ('broken_framing', good_read[:-1]), ('broken_framing', good_read + b'\x00'),
            ('broken_framing', good_write[:-1]), ('broken_framing', good_write + bytes([PAD_BYTE])),
            ('broken_framing', pad_frame(read, size=PAD_SIZE - 1)), ('broken_framing', pad_frame(read, size=PAD_SIZE + 1)),
            ('broken_framing', pad_frame(read, fix=False))]
    out += [('mutated', good_write), ('mutated', good_read)]
    return out


def gate_corpus():
    proto = json.loads((ROOT / 'packs' / 'toyclone' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    gates = [(c['name'], protocol_gate.Gate(proto, c['path'], c['opt_ins'], c['target'], c['bounds']))
             for c in GATE_CONFIGS]
    cases = []
    for cls, frame in gate_frames():
        for name, gate in gates:
            cases.append({'class': cls, 'config': name, 'frame': frame.hex(), 'twin': gate.check(frame)})
    return {
        'comment': 'Differential gate corpus of the made-up toyclone protocol (ADR 0012). Made by tools/make_fixtures.py '
                   'with a fixed seed; the decisions are those of the reference twin tools/protocol_gate.py, which '
                   'implements no refinement. Without a refinement the Rust gate must decide exactly the same; with '
                   'one, every Rust admit is a twin admit with the same entry.',
        'protocol': 'packs/toyclone/spec/protocol.json',
        'seed': GATE_SEED,
        'classes': list(GATE_CLASSES),
        'configs': GATE_CONFIGS,
        'cases': cases,
    }


# ---- the differential vendor corpus (conformance/toyclone/gate/vendor_corpus.json, ADR 0015)
# Made-up vendor control requests against the made-up vendor_control table of packs/toyclone/spec/protocol.json, each
# under several path and opt-in configurations, with the twin's decision. rigpack-conformance replays it in Rust.
VENDOR_SEED = 0x7C1B
VENDOR_CONFIGS = [
    {'name': 'read', 'path': 'read', 'opt_ins': []},
    {'name': 'read_bridge_opt_in', 'path': 'read', 'opt_ins': ['tc_bridge_diag']},
    {'name': 'read_frame_opt_in', 'path': 'read', 'opt_ins': ['tc_diagnostics']},
    {'name': 'write', 'path': 'write', 'opt_ins': []},
    {'name': 'write_bridge_opt_in', 'path': 'write', 'opt_ins': ['tc_bridge_diag']},
]
VENDOR_CLASSES = ('listed', 'unlisted', 'edge_of_range', 'out_of_range', 'wrong_direction', 'length_bound', 'denied',
                  'opt_in', 'random')


def v_out(request, value, index, data=b''):
    return {'direction': 'out', 'request': request, 'value': value, 'index': index, 'data': data.hex()}


def v_in(request, value, index, length):
    return {'direction': 'in', 'request': request, 'value': value, 'index': index, 'length': length}


def vendor_requests():
    """(class, request) pairs, in a fixed order."""
    out = [('listed', r) for r in (v_out(49, 192, 0), v_out(49, 250, 0), v_out(50, 0x018, 0), v_out(51, 3, 0),
                                   v_out(53, 0, 0, b'\x01\x02'), v_in(52, 0, 0, 2))]
    out += [('unlisted', r) for r in (v_out(54, 0, 0), v_out(48, 192, 0), v_out(70, 1, 1, b'\x00'), v_in(200, 0, 0, 8),
                                      v_in(0, 0, 0, 0))]
    out += [('edge_of_range', r) for r in (v_out(49, 1000, 0), v_out(49, 1, 0), v_out(50, 1023, 0), v_out(51, 0, 0),
                                           v_in(52, 0, 1, 1), v_out(53, 0, 0, bytes(4)), v_out(53, 0, 0, bytes(1)))]
    out += [('out_of_range', r) for r in (v_out(49, 1001, 0), v_out(50, 1024, 0), v_out(51, 4, 0), v_out(49, 192, 1),
                                          v_in(52, 0, 2, 1), v_in(52, 1, 0, 1), v_out(53, 1, 0, bytes(2)))]
    out += [('wrong_direction', r) for r in (v_in(49, 192, 0, 0), v_in(51, 1, 0, 0), v_out(52, 0, 0, bytes(2)),
                                             v_in(53, 0, 0, 2), v_in(60, 0, 0, 0))]
    out += [('length_bound', r) for r in (v_out(49, 192, 0, b'\x00'), v_in(52, 0, 0, 0), v_in(52, 0, 0, 3),
                                          v_out(53, 0, 0), v_out(53, 0, 0, bytes(5)), v_in(52, 0, 0, 65535))]
    out += [('denied', r) for r in (v_out(49, 0, 0), v_out(60, 0, 0), v_out(60, 65535, 65535, bytes(3)),
                                    v_out(60, 7, 1, bytes(1)))]
    out += [('opt_in', r) for r in (v_in(52, 0, 0, 1), v_in(52, 0, 1, 2))]
    rng = Lcg(VENDOR_SEED)
    for _ in range(24):
        request = rng.pick((49, 50, 51, 52, 53, 60, 61))
        value = rng.pick((0, 1, 3, 192, 1000, 1001, 65535, rng.next(65536)))
        index = rng.pick((0, 0, 1, 2, rng.next(65536)))
        if rng.next(3) == 0:
            out.append(('random', v_in(request, value, index, rng.pick((0, 1, 2, 3, 64)))))
        else:
            out.append(('random', v_out(request, value, index, bytes(rng.next(256) for _ in range(rng.pick((0, 0, 1, 4, 5)))))))
    return out


def vendor_corpus():
    proto = json.loads((ROOT / 'packs' / 'toyclone' / 'spec' / 'protocol.json').read_text(encoding='utf-8'))
    gates = [(c['name'], protocol_gate.Gate(proto, c['path'], c['opt_ins'])) for c in VENDOR_CONFIGS]
    cases = []
    for cls, r in vendor_requests():
        length = len(bytes.fromhex(r['data'])) if r['direction'] == 'out' else r['length']
        for name, gate in gates:
            twin = gate.check_vendor(r['direction'], r['request'], r['value'], r['index'], length)
            cases.append({'class': cls, 'config': name, 'request': r, 'twin': twin})
    return {
        'comment': 'Differential vendor-request corpus of the made-up toyclone bridge (ADR 0015). Made by '
                   'tools/make_fixtures.py with a fixed seed; the decisions are those of the reference twin '
                   'tools/protocol_gate.py. The Rust gate must decide every case exactly the same.',
        'protocol': 'packs/toyclone/spec/protocol.json',
        'seed': VENDOR_SEED,
        'classes': list(VENDOR_CLASSES),
        'configs': VENDOR_CONFIGS,
        'cases': cases,
    }


# ---------------------------------------------------------------------------------------------- table edit cases (R21)
# The expected bytes are made here, on the description of the image, from the rules of the made-up dictionary:
# `channels` is a slot table (liveness: the used bitmap); the scan list and the skip bitmap name slots. A delete
# drops the slot from both and leaves the record as a stale slot; a move carries both to the new slot.

def py_add(im, c, at=None):
    im = dict(im, channels=dict(im['channels']), used=list(im['used']))
    slot = at if at is not None else min(i for i in range(SLOTS) if i not in im['used'])
    im['channels'][slot] = c
    im['used'] = sorted(im['used'] + [slot])
    return im, slot


def py_delete(im, slot):
    im = dict(im, used=[u for u in im['used'] if u != slot], skip=[k for k in im['skip'] if k != slot])
    gone = sum(1 for x in im['scan'] if x == slot)
    im['scan'] = [x for x in im['scan'] if x != slot]
    if gone:
        im['scan_tail'] = bytes(gone) + im['scan_tail']
    return im


def py_move(im, f, t):
    im = dict(im, channels=dict(im['channels']))
    im['channels'][t] = im['channels'].get(f, chan())
    im['used'] = sorted([u for u in im['used'] if u != f] + [t])
    im['skip'] = sorted(t if k == f else k for k in im['skip'])
    im['scan'] = [t if x == f else x for x in im['scan']]
    return im


def edit_cases(images):
    """-> {relative path: bytes} of conformance/toyclone/edits/."""
    out = {}
    base = images['image_a_basic']
    new = chan(rx=145700000, offset_khz=600, mode=0, high_power=True, tone_mode=2, tone=4, name='Added 1')

    def case(name, text, covers, edits, result, im=None, base_name='image_a_basic', findings=None):
        d = {'name': name, 'description': text, 'base': 'files/%s.tcimg' % base_name, 'edits': edits,
             'covers': covers, 'schema_version': SCHEMA_VERSION}
        if findings is None:
            out['toyclone/edits/%s.tcimg' % name] = image_bytes(result)
            d['outcome'] = {'kind': 'bytes', 'file': '%s.tcimg' % name}
        else:
            d['outcome'] = {'kind': 'refused', 'findings': findings}
        out['toyclone/edits/%s.json' % name] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False)
                                                 + '\n').encode('utf-8')

    im, slot = py_add(base, new)
    case('slot_add_lowest', 'An entry added to the lowest free slot (6) sets its used bit.', ['add', 'slot'],
         [{'op': 'add', 'table': 'tc.channels', 'entry': channel_doc('a', slot, new)}], im)
    im, slot = py_add(base, new, at=20)
    case('slot_add_stale', 'An entry added to a stale slot (20) replaces the stale record.', ['add', 'slot', 'stale'],
         [{'op': 'add', 'table': 'tc.channels', 'at': 20, 'entry': channel_doc('a', 20, new)}], im)
    case('slot_delete_drop', 'Deleting slot 1 clears its used bit, drops it from the scan list and keeps the stale '
         'record.', ['delete', 'slot', 'drop'], [{'op': 'delete', 'table': 'tc.channels', 'index': 1}],
         py_delete(base, 1))
    case('slot_delete_skip', 'Deleting slot 3 drops it from the skip bitmap.', ['delete', 'slot', 'drop', 'bitmap'],
         [{'op': 'delete', 'table': 'tc.channels', 'index': 3}], py_delete(base, 3))
    case('slot_move_scan', 'Moving slot 1 to the free slot 12 carries its scan list entry; the old record stays '
         'as a stale slot.', ['move', 'slot', 'follow'], [{'op': 'move', 'table': 'tc.channels', 'from': 1, 'to': 12}],
         py_move(base, 1, 12))
    case('slot_move_skip', 'Moving slot 3 to the free slot 7 carries its skip bit.', ['move', 'slot', 'follow', 'bitmap'],
         [{'op': 'move', 'table': 'tc.channels', 'from': 3, 'to': 7}], py_move(base, 3, 7))
    full = images['image_a_full']
    fz = len(image_bytes(full))
    case('slot_add_full', 'A table whose 100 slots are all used has no free slot.', ['add', 'slot', 'table-full'],
         [{'op': 'add', 'table': 'tc.channels', 'entry': channel_doc('a', 0, new)}], None, base_name='image_a_full',
         findings=[{'code': 'table-full', 'severity': 'error', 'offset': OFF_CH, 'region': 'tc_image.channels'}])
    assert fz == layout_geometry('a')['size']
    return out


def api_edit_cases(images):
    """-> {relative path: bytes} of conformance/toyclone/api_edits/ (api_edit_case.schema.json): the calls of the edit API
    of the shells. The expected files come from the image description above, not from the Rust code."""
    out = {}
    base = images['image_a_basic']

    def case(name, text, covers, call, result, base_name='image_a_basic', findings=None, error=None):
        # the cases of the edit API additions (schema 1.1.0, ADR 0043) declare the minor that introduced their words
        version = '1.1.0' if call['fn'] in ('channels_add', 'channels_duplicate', 'channels_move',
                                            'channels_set_many') else SCHEMA_VERSION
        d = {'name': name, 'description': text, 'base': 'files/%s.tcimg' % base_name, 'call': call,
             'covers': covers, 'schema_version': version}
        if error is not None:
            d['outcome'] = {'kind': 'error', 'error': error}
        elif findings is None:
            out['toyclone/api_edits/%s.tcimg' % name] = image_bytes(result)
            d['outcome'] = {'kind': 'bytes', 'file': '%s.tcimg' % name}
        else:
            d['outcome'] = {'kind': 'refused', 'findings': findings}
        out['toyclone/api_edits/%s.json' % name] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False)
                                                     + '\n').encode('utf-8')

    # a live entry: the given fields change, the others stay
    im = dict(base, channels=dict(base['channels']))
    im['channels'][1] = dict(base['channels'][1], name='Relay 8', tone_mode=TONE_MODES.index('off'))
    case('set_in_place', 'Two fields of the live slot 1 change; the rest of the slot and of the file stays.',
         ['set-in-place'],
         {'fn': 'channels_set', 'list': 'tc.channels', 'slot': 1, 'values': {'name': 'Relay 8', 'tone_mode': 'off'}},
         im)
    # a free slot: the entry is the given values and the defaults of the dictionary
    added = chan(rx=145700000, high_power=True, name='Added 2')
    im, _ = py_add(base, added, at=6)
    case('set_create', 'Slot 6 is free: the entry is made from the values and the defaults, and its used bit is set.',
         ['set-create'],
         {'fn': 'channels_set', 'list': 'tc.channels', 'slot': 6,
          'values': {'name': 'Added 2', 'rx_hz': 145700000, 'high_power': True}}, im)
    case('delete_two', 'Deleting the slots 1 and 3 drops them from the scan list and the skip bitmap in one step.',
         ['delete'], {'fn': 'channels_delete', 'list': 'tc.channels', 'slots': [1, 3]},
         py_delete(py_delete(base, 3), 1))
    case('setting_range', 'The squelch setting (range 0 to 9) is set to 5.', ['setting-range'],
         {'fn': 'settings_set', 'setting': 'squelch', 'value': 5}, dict(base, squelch=5))
    case('setting_dangling', 'A scan list that names slot 99, which is not live, is refused.',
         ['dangling-reference'], {'fn': 'settings_set', 'setting': 'scan_list', 'value': [0, 1, 99]}, None,
         findings=[{'code': 'dangling-reference', 'severity': 'error', 'offset': OFF_SET + 5,
                    'region': 'tc_image.settings'}])
    case('set_create_full', 'A table whose 100 slots are all used has no free slot for a new entry.',
         ['set-create', 'table-full'],
         {'fn': 'channels_set', 'list': 'tc.channels', 'slot': SLOTS,
          'values': {'name': 'Added 3', 'rx_hz': 145700000}}, None, base_name='image_a_full',
         findings=[{'code': 'table-full', 'severity': 'error', 'offset': OFF_CH, 'region': 'tc_image.channels'}])
    # the edit API additions (ADR 0043 decision 5): add, duplicate, move and a bulk set
    new_values = {'name': 'Added 2', 'rx_hz': 145700000, 'high_power': True}
    im, _ = py_add(base, added)
    case('add_lowest', 'An entry added without a place takes the lowest free slot (6), made from the values and the '
         'defaults.', ['add'], {'fn': 'channels_add', 'list': 'tc.channels', 'values': new_values}, im)
    im, _ = py_add(base, added, at=12)
    case('add_at', 'An entry added at the free slot 12 sets its used bit.', ['add'],
         {'fn': 'channels_add', 'list': 'tc.channels', 'values': new_values, 'at': 12}, im)
    case('add_full', 'A table whose 100 slots are all used has no free slot for an added entry.',
         ['add', 'table-full'], {'fn': 'channels_add', 'list': 'tc.channels', 'values': new_values}, None,
         base_name='image_a_full',
         findings=[{'code': 'table-full', 'severity': 'error', 'offset': OFF_CH, 'region': 'tc_image.channels'}])
    case('add_used_slot', 'A place that is in use is a request error.', ['add', 'out-of-range'],
         {'fn': 'channels_add', 'list': 'tc.channels', 'values': new_values, 'at': 1}, None, error='request')
    im, _ = py_add(base, base['channels'][1])
    case('duplicate_lowest', 'A copy of slot 1 goes to the lowest free slot (6); the references keep naming slot 1.',
         ['duplicate'], {'fn': 'channels_duplicate', 'list': 'tc.channels', 'slot': 1}, im)
    case('move_follow', 'Moving slot 1 to the free slot 12 carries its scan list entry; the references that follow '
         'name the new slot.', ['move'], {'fn': 'channels_move', 'list': 'tc.channels', 'slot': 1, 'to': 12},
         py_move(base, 1, 12))
    case('move_used_slot', 'Moving an entry to a slot that is in use is a request error.', ['move', 'out-of-range'],
         {'fn': 'channels_move', 'list': 'tc.channels', 'slot': 1, 'to': 3}, None, error='request')
    im = dict(base, channels=dict(base['channels']))
    im['channels'][1] = dict(base['channels'][1], name='Relay 8')
    im['channels'][3] = dict(base['channels'][3], tone_mode=TONE_MODES.index('off'))
    case('set_many_two', 'Two live slots change in one step.', ['set-many'],
         {'fn': 'channels_set_many', 'list': 'tc.channels',
          'items': [{'slot': 1, 'values': {'name': 'Relay 8'}}, {'slot': 3, 'values': {'tone_mode': 'off'}}]}, im)
    # file-only notes (F31): a note set that grows the file, a note clear that shrinks it, a note changed in place
    def notes_case(name, text, call, notes, im=None, covers=None):
        data = notes_bytes(im or images['image_a_basic'], notes)
        out['toyclone/api_edits/%s.tcn' % name] = data
        d = {'name': name, 'description': text, 'base': 'files/notes_basic.tcn', 'call': call,
             'covers': covers or ['note-set' if name != 'note_clear' else 'note-clear'],
             'outcome': {'kind': 'bytes', 'file': '%s.tcn' % name},
             'schema_version': '1.1.0' if covers else SCHEMA_VERSION}
        out['toyclone/api_edits/%s.json' % name] = (json.dumps(d, indent=1, sort_keys=True, ensure_ascii=False)
                                                     + '\n').encode('utf-8')

    notes_case('note_set_grow', 'Slot 5 has no note: setting one adds an entry, so the file grows; the image stays.',
               {'fn': 'channels_set', 'list': 'tc.channels', 'slot': 5, 'values': {'note': 'Nets on the 40 m band'}},
               [(3, 'Hilltop relay'), (1, 'Net 20:00'), (5, 'Nets on the 40 m band'), (40, 'Summit')])
    notes_case('note_clear', 'An empty note removes the entry of slot 3, so the file shrinks; the image stays.',
               {'fn': 'channels_set', 'list': 'tc.channels', 'slot': 3, 'values': {'note': ''}},
               [(1, 'Net 20:00'), (40, 'Summit')])
    notes_case('note_set_change', 'A new text for slot 1 changes the file by the difference in byte length.',
               {'fn': 'channels_set', 'list': 'tc.channels', 'slot': 1, 'values': {'note': 'Net 20:00 (Sundays)'}},
               [(3, 'Hilltop relay'), (1, 'Net 20:00 (Sundays)'), (40, 'Summit')])
    notes_case('note_duplicate', 'A copy of slot 3 goes to slot 6 and carries its note.',
               {'fn': 'channels_duplicate', 'list': 'tc.channels', 'slot': 3},
               [(3, 'Hilltop relay'), (1, 'Net 20:00'), (6, 'Hilltop relay'), (40, 'Summit')],
               im=py_add(base, base['channels'][3])[0], covers=['duplicate'])
    notes_case('note_move', 'Moving slot 3 to the free slot 12 carries its note.',
               {'fn': 'channels_move', 'list': 'tc.channels', 'slot': 3, 'to': 12},
               [(1, 'Net 20:00'), (12, 'Hilltop relay'), (40, 'Summit')], im=py_move(base, 3, 12), covers=['move'])
    return out


def ui_e2e_cases(images):
    """-> {relative path: bytes} of conformance/toyclone/ui_e2e/ (ui_e2e_case.schema.json): the ordered edits that the
    end-to-end test of the UI shell makes through the page, the expected edited image and the expected lossless document of
    that image. Both come from the image description above, not from the Rust code."""
    out = {}
    base = images['image_a_basic']
    name, new_name, squelch = 'channel_and_setting', 'Edit 1', 7
    im = dict(base, channels=dict(base['channels']), squelch=squelch)
    im['channels'][1] = dict(base['channels'][1], name=new_name)
    data, _plain, lossless, _secrets = expected_for_image(im, name)
    case = {'name': name,
            'description': 'The name of slot 1 and the squelch setting are edited in turn; the saved file and the '
                           'exported lossless document are the expected ones.',
            'base': 'files/image_a_basic.tcimg',
            'edits': [{'fn': 'channels_set', 'list': 'tc.channels', 'slot': 1, 'values': {'name': new_name}},
                      {'fn': 'settings_set', 'setting': 'squelch', 'value': squelch}],
            'outcome': {'image': '%s.tcimg' % name, 'document': '%s.lossless.json' % name},
            'covers': ['set-in-place', 'setting-range'], 'schema_version': SCHEMA_VERSION}
    out['toyclone/ui_e2e/%s.json' % name] = (json.dumps(case, indent=1, sort_keys=True, ensure_ascii=False)
                                             + '\n').encode('utf-8')
    out['toyclone/ui_e2e/%s.tcimg' % name] = data
    out['toyclone/ui_e2e/%s.lossless.json' % name] = (json.dumps(lossless, indent=1, sort_keys=True, ensure_ascii=False)
                                                      + '\n').encode('utf-8')
    return out


# ---------------------------------------------------------------------------------------------- convert and template cases
# Cases of the F18 and F19 tests: merge into a template, build from defaults, convert. The expected bytes come from the
# image description above (not from the Rust code); the expected notes are written down here, field by field.

DEFAULT_FIELDS = {   # field key -> default (the facts of packs/toyclone/spec/fields.json, written down a second time)
    'tc.header.magic': 'TCIM', 'tc.header.firmware': '1.01', 'tc.header.beep': True, 'tc.header.backlight': 'low',
    'tc.header.serial': 0, 'tc.header.build': 0, 'tc.bitmaps.used': [], 'tc.bitmaps.skip': [],
    'tc.settings.squelch': 3, 'tc.settings.step': 12500, 'tc.settings.scan_list': [], 'tc.settings.timeout': 600,
    'tc.settings.title': '', 'tc.channel_a.rx': 0, 'tc.channel_a.offset': 0, 'tc.channel_a.mode': 'FM',
    'tc.channel_a.high_power': False, 'tc.channel_a.scramble': False, 'tc.channel_a.busy_lock': False,
    'tc.channel_a.tone_mode': 'off', 'tc.channel_a.tone': 'none', 'tc.channel_a.name': None,
}
DEFAULT_FIELDS_B = {'tc.channel_b.group': 0, 'tc.channel_b.talkback': False, 'tc.channel_b.priority': 0,
                    'tc.channel_b.dtmf': '', 'tc.channel_b.label': ''}
DEFAULT_FIELDS_CONTAINER = {'tc.container_header.magic': 'TOYC', 'tc.container_header.version': 1,
                            'tc.container_header.tool_version': 'TCW 2.1.0', 'tc.container_info.load_len': 0,
                            'tc.container_info.save_count': 0, 'tc.container_info.state': 'new_file'}


def note(code, path, frm, to, text):
    return {'code': code, 'path': path, 'from': frm, 'to': to, 'text': text}


def default_notes(layout, model, container):
    """The `defaulted` notes of a build from defaults, sorted by path."""
    rows = {}
    fields = dict(DEFAULT_FIELDS)
    if layout == 'b':
        fields.update(DEFAULT_FIELDS_B)
    if container:
        fields.update(DEFAULT_FIELDS_CONTAINER)
    for key, v in fields.items():
        rows[key] = note('defaulted', key, None, v, '%s: the default of the spec is used' % key)
    rows['tc.settings.lock_code'] = note('defaulted', 'tc.settings.lock_code', None, None,
                                         'tc.settings.lock_code: the default of the spec is used')
    models = ['tc.header.model_code'] + (['tc.container_header.model_code'] if container else [])
    for key in models:
        rows[key] = note('defaulted', key, None, model, '%s: the parameter model is used' % key)
    fills = ['tc_image.spare', 'tc_image.vendor'] if layout == 'a' else ['tc_image.spare_b', 'tc_image.vendor_b']
    if container:
        fills.append('tc_container.blob')
    for key in fills:
        rows[key] = note('defaulted', key, None, '0x00', '%s: filled with 0x00' % key)
    return [rows[k] for k in sorted(rows)]


def default_image(layout, model, **kw):
    args = dict(firmware='1.01', beep=True, backlight=1, serial=0, build=0, lock=0, squelch=3, step_hz=12500,
                scan=[], timeout_s=600, title='')
    args.update(kw)
    return image(layout, model, args.pop('channels', {}), args.pop('used', set()), **args)


def copy_channels(im, extra=None):
    c = dict(im['channels'])
    c.update(extra or {})
    return c


def case_files(files, kind, name, spec, inputs, expected, notes, refused=None):
    """One case directory: case.json, the input files, the expected bytes and the expected notes."""
    base = 'toyclone/%s/%s/' % (kind, name)
    spec = dict(spec)
    if refused is not None:
        spec['refused'] = refused
    else:
        spec['expect'] = 'expected.bin'
        spec['notes'] = 'expected.notes.json'
        files[base + 'expected.bin'] = expected
        files[base + 'expected.notes.json'] = (json.dumps(notes, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')
    for fname, data in inputs.items():
        if isinstance(data, (dict, list)):
            data = (json.dumps(data, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')
        files[base + fname] = data
    files[base + 'case.json'] = (json.dumps(spec, indent=1, sort_keys=True) + '\n').encode('utf-8')


def convert_fixtures(images, blob):
    files = {}
    a_basic, b_basic = images['image_a_basic'], images['image_b_basic']
    a_bytes = image_bytes(a_basic)
    c_a = container_bytes(a_basic, 1, 'TCW 2.1.0', blob, *CONTAINER_INFO['container_a'])
    c_b = container_bytes(b_basic, 2, 'TCW 2.2.0', blob, *CONTAINER_INFO['container_b'])
    ga = layout_geometry('a')

    # ---- merge into a template (F19, REQ-6, REQ-7)
    edited = copy_channels(a_basic, {2: dict(a_basic['channels'][2], name='Peak 9°C')})
    case_files(files, 'template', 'merge_edit_a', {'op': 'merge', 'template': 'template.tcimg', 'document': 'document.json'},
               {'template.tcimg': a_bytes,
                'document.json': {'channels': [{}, {}, {'name': 'Peak 9°C'}], 'settings': {'squelch': 7}}},
               image_bytes(dict(a_basic, channels=edited, squelch=7)), [])
    vendor = bytes([0xAB] * 12)
    case_files(files, 'template', 'merge_unknown_hex_wins', {'op': 'merge', 'template': 'template.tcimg', 'document': 'document.json'},
               {'template.tcimg': a_bytes,
                'document.json': {'unknown_hex': [unknown_entry('vendor', ga['vendor'], vendor, False)]}},
               image_bytes(dict(a_basic, vendor=vendor)), [])
    case_files(files, 'template', 'merge_keeps_template_unknown_hex', {'op': 'merge', 'template': 'template.tcimg', 'document': 'document.json'},
               {'template.tcimg': a_bytes, 'document.json': {'settings': {'title': 'Other'}}},
               image_bytes(dict(a_basic, title='Other')), [])
    _, _, lossless, _ = expected_for_image(a_basic, 'image_a_basic')
    case_files(files, 'template', 'merge_own_lossless_export', {'op': 'merge', 'template': 'template.tcimg', 'document': 'document.json'},
               {'template.tcimg': a_bytes, 'document.json': lossless}, a_bytes, [])
    case_files(files, 'template', 'merge_container_b', {'op': 'merge', 'template': 'template.tcx', 'document': 'document.json'},
               {'template.tcx': c_b, 'document.json': {'settings': {'title': 'Edited'}}},
               container_bytes(dict(b_basic, title='Edited'), 2, 'TCW 2.2.0', blob, *CONTAINER_INFO['container_b']), [])
    # a short slot table whose entries carry their slot is refused before the merge (R5.11, ADR 0053); one without
    # the key keeps the positional merge (merge_edit_a)
    for name, doc in (('refused_short_table_keyed', {'channels': [{'index': 5, 'name': 'Peak 9°C'}]}),
                      ('refused_short_table_one_keyed', {'channels': [{'name': 'Peak 9°C'}, {'index': 5, 'name': 'x'}]})):
        case_files(files, 'template', name, {'op': 'merge', 'template': 'template.tcimg', 'document': 'document.json'},
                   {'template.tcimg': a_bytes, 'document.json': doc}, None, None, refused=['apply'])
    for name, doc, words in (('refused_layout', {'layout': 'b'}, ['layout variant', 'b', 'a']),
                             ('refused_model', {'header': {'model_code': 'TC1B'}}, ['model', 'TC1B', 'TC1A']),
                             ('refused_size', {'source': {'file': {'size': 3334}}}, ['image size', '3334', '1734'])):
        case_files(files, 'template', name, {'op': 'merge', 'template': 'template.tcimg', 'document': 'document.json'},
                   {'template.tcimg': a_bytes, 'document.json': doc}, None, None, refused=words)

    # ---- build from defaults (F19, REQ-8)
    def defaults_case(name, fmt, model, doc, data, layout, container):
        case_files(files, 'template', name,
                   {'op': 'defaults', 'pack': 'toyclone', 'format': fmt, 'model': model, 'params': {'model': model},
                    'document': 'document.json'},
                   {'document.json': doc}, data, default_notes(layout, model, container))

    defaults_case('defaults_image_a_empty', 'tc_image', 'TC1A', {}, image_bytes(default_image('a', 'TC1A')), 'a', False)
    two = {0: chan(rx=446006250, mode=1, tone_mode=1, tone=3, name='Home'),
           1: chan(rx=145500000, offset_khz=600, mode=0, high_power=True, name='Relay 7')}
    defaults_case('defaults_image_a_two_channels', 'tc_image', 'TC1A',
                  {'channels': [{'rx_hz': 446006250, 'mode': 'NFM', 'name': 'Home', 'tone_mode': 'tone', 'tone': '74.4'},
                                {'rx_hz': 145500000, 'offset_khz': 600, 'mode': 'FM', 'high_power': True, 'name': 'Relay 7'}],
                   'settings': {'title': 'Home base'}},
                  image_bytes(default_image('a', 'TC1A', channels=two, title='Home base')), 'a', False)
    defaults_case('defaults_image_b', 'tc_image', 'TC1B',
                  {'channels': [{'rx_hz': 446006250, 'name': 'Base', 'group': 3, 'dtmf': '*123#', 'label': 'Tür1'}]},
                  image_bytes(default_image('b', 'TC1B', channels={0: chan(rx=446006250, name='Base', group=3, dtmf='*123#', label='Tür1')})),
                  'b', False)
    defaults_case('defaults_container_a', 'tc_container', 'TC1A', {},
                  container_bytes(default_image('a', 'TC1A'), 1, 'TCW 2.1.0', bytes(BLOB)), 'a', True)

    # ---- conversion (F18, REQ-10, REQ-11)
    def mode_note(i):
        return note('enum-unmapped', 'channels[%d].mode' % i, 7, None,
                    'channels[%d].mode: no value of enum tc.mode for it; the default or the template\'s value is used' % i)

    lock_missing = note('field-missing', 'settings.lock_code', None, None, 'settings.lock_code: the rule does not map this field')
    # tc_container -> tc_image over the defaults: what the rule carries, the rest is default
    carried = dict(a_basic, lock=0, resid16=0, byte17=0, scan_tail=b'', spare=bytes(16), vendor=bytes(12),
                   channels=copy_channels(a_basic, {9: dict(a_basic['channels'][9], mode=0)}))
    case_files(files, 'convert', 'container_to_image_defaults',
               {'op': 'convert', 'source': 'source.tcx', 'target_pack': 'toyclone', 'target_format': 'tc_image',
                'base': {'defaults': {'model': 'TC1A', 'params': {'model': 'TC1A'}}}},
               {'source.tcx': c_a}, image_bytes(carried),
               [mode_note(9), lock_missing] + default_notes('a', 'TC1A', False))
    # tc_image -> tc_container over a template (the container of layout b): the carried fields win, the rest stays
    merged = {}
    for i in range(SLOTS):
        c, s = dict(b_basic['channels'].get(i, chan())), a_basic['channels'].get(i, chan())
        c.update({k: s[k] for k in ('rx', 'offset_khz', 'high_power', 'scramble', 'busy_lock', 'tone_mode', 'tone')})
        if s['mode'] < len(MODES):
            c['mode'] = s['mode']
        if s['name'] is not None:
            c['name'] = s['name']
        merged[i] = c
    over = dict(b_basic, firmware='1.01', beep=True, backlight=1, serial=20260307, build=4242, used=a_basic['used'],
                skip=a_basic['skip'], squelch=3, step_hz=7500, scan=[0, 1, 40], scan_tail=b'', timeout_s=600,
                title='Home base', channels=merged)
    case_files(files, 'convert', 'image_to_container_template',
               {'op': 'convert', 'source': 'source.tcimg', 'target_pack': 'toyclone', 'target_format': 'tc_container',
                'base': {'template': 'template.tcx'}},
               {'source.tcimg': a_bytes, 'template.tcx': c_b},
               container_bytes(over, 2, 'TCW 2.2.0', blob, *CONTAINER_INFO['container_b']), [mode_note(9), lock_missing])
    # tc_image -> tc_image over a template with the caller parameter offset_scale (F26): the channel offsets are scaled
    a_empty = images['image_a_empty']
    scale = 2
    scaled = {}
    for i in range(SLOTS):
        c, s = dict(a_empty['channels'].get(i, chan())), a_basic['channels'].get(i, chan())
        c.update({k: s[k] for k in ('rx', 'high_power', 'scramble', 'busy_lock', 'tone_mode', 'tone')})
        c['offset_khz'] = s['offset_khz'] * scale
        if s['mode'] < len(MODES):
            c['mode'] = s['mode']
        if s['name'] is not None:
            c['name'] = s['name']
        scaled[i] = c
    carried_scaled = dict(a_empty, firmware='1.01', beep=True, backlight=1, serial=20260307, build=4242,
                          used=a_basic['used'], skip=a_basic['skip'], squelch=3, step_hz=7500, scan=[0, 1, 40],
                          scan_tail=b'', timeout_s=600, title='Home base', channels=scaled)
    scaled_inputs = {'source.tcimg': a_bytes, 'template.tcimg': image_bytes(a_empty)}
    scaled_base = {'template': 'template.tcimg'}
    case_files(files, 'convert', 'image_scaled_param_template',
               {'op': 'convert', 'source': 'source.tcimg', 'target_pack': 'toyclone', 'target_format': 'tc_image',
                'base': dict(scaled_base, params={'offset_scale': scale})},
               scaled_inputs, image_bytes(carried_scaled), [mode_note(9), lock_missing])
    case_files(files, 'convert', 'image_scaled_param_missing',
               {'op': 'convert', 'source': 'source.tcimg', 'target_pack': 'toyclone', 'target_format': 'tc_image',
                'base': scaled_base},
               scaled_inputs, None, None, refused=['image_scaled', 'offset_scale', 'required'])
    case_files(files, 'convert', 'image_scaled_param_out_of_range',
               {'op': 'convert', 'source': 'source.tcimg', 'target_pack': 'toyclone', 'target_format': 'tc_image',
                'base': dict(scaled_base, params={'offset_scale': 9})},
               scaled_inputs, None, None, refused=['image_scaled', 'offset_scale', 'range'])
    # toypacket image -> toyclone image over the defaults of model TC1B: every note code
    tp = make_fixtures_toypacket.image_bytes(make_fixtures_toypacket.fixture_images()['image_a_basic'])
    chans = {0: chan(rx=446006000, mode=1, name='Home', group=2, label='Loca'),
             1: chan(rx=145500000, mode=0, name='Rel', group=1, label='Fern'),
             2: chan(rx=433500000, mode=0, name='T?r1', group=3)}
    tp_notes = [
        note('entry-dropped', 'channels[3]', None, None, 'channels[3]: left out by the filter channels[].power'),
        mode_note(2),
        note('text-charset', 'channels[2].name', 'Tür1', 'T?r1', 'channels[2].name: characters the target cannot hold are replaced or removed'),
        note('text-truncated', 'channels[0].label', 'Local', 'Loca', 'channels[0].label: the text is longer than the target holds and is cut'),
        note('text-truncated', 'channels[1].label', 'Fernzone', 'Fern', 'channels[1].label: the text is longer than the target holds and is cut'),
        note('out-of-range', 'settings.squelch', 11, 9, 'settings.squelch: 11 is outside the target range; 9 is used'),
    ]
    tp_notes += [note('field-missing', p, None, None, '%s: the rule does not map this field' % p)
                 for p in ('channels[].dwell_ms', 'settings.language', 'settings.pin', 'zones[].depth',
                           'zones[].first_channel', 'zones[].locked', 'zones[].members')]
    case_files(files, 'convert', 'toypacket_image_to_image_defaults',
               {'op': 'convert', 'source': 'source.tpimg', 'target_pack': 'toyclone', 'target_format': 'tc_image',
                'base': {'defaults': {'model': 'TC1B', 'params': {'model': 'TC1B'}}}},
               {'source.tpimg': tp},
               image_bytes(default_image('b', 'TC1B', channels=chans, squelch=9, title='Base')),
               tp_notes + default_notes('b', 'TC1B', False))
    # a value that means not set (ADR 0052, the rule container_unset): the timeout 0 of the source is its not-set value
    # (unset_value 0), so the step of the target (unset_value 31875, raw 255) takes 31875 without a note, and the
    # squelch (no unset_value) takes no value and keeps its default or the template's value, with one out-of-range
    # note. The squelch 0 of the source has no unset_value: it is below the minimum 5 of the target timeout and is
    # clamped.
    unset_source = container_bytes(dict(a_empty, squelch=0, timeout_s=0), 1, 'TCW 2.1.0', blob,
                                   *CONTAINER_INFO['container_a'])
    squelch_note = note('out-of-range', 'settings.squelch', 0, None,
                        'settings.squelch: the source value is not set and the target has no value for that; '
                        'the default or the template\'s value is used')
    timeout_note = note('out-of-range', 'settings.timeout_s', 0, 5,
                        'settings.timeout_s: 0 is outside the target range; 5 is used')
    case_files(files, 'convert', 'container_unset_template',
               {'op': 'convert', 'source': 'source.tcx', 'target_pack': 'toyclone', 'target_format': 'tc_container',
                'base': {'template': 'template.tcx'}},
               {'source.tcx': unset_source, 'template.tcx': c_b},
               container_bytes(dict(b_basic, step_hz=31875, timeout_s=5), 2, 'TCW 2.2.0', blob,
                               *CONTAINER_INFO['container_b']), [squelch_note, timeout_note])
    case_files(files, 'convert', 'container_unset_defaults',
               {'op': 'convert', 'source': 'source.tcx', 'target_pack': 'toyclone', 'target_format': 'tc_container',
                'base': {'defaults': {'model': 'TC1A', 'params': {'model': 'TC1A'}}}},
               {'source.tcx': unset_source},
               container_bytes(default_image('a', 'TC1A', step_hz=31875, timeout_s=5), 1, 'TCW 2.1.0', bytes(BLOB)),
               [squelch_note, timeout_note] + default_notes('a', 'TC1A', True))
    return files


# ---------------------------------------------------------------------------------------------- apply cases (ADR 0053)

APPLY_NOTE_TEXT = {
    'ignored': {'tail': 'a tail key is ignored', 'live': 'a liveness list is ignored',
                'source': 'the facts of the source file are ignored'},
    'firmware-differs': 'the firmware differs from the base',
    'secret-set': 'a secret in clear is set',
}
SLOT_TABLES = [('channels', 'slots.used')]


def apply_fixtures(images, blob):
    """The cases of conformance/toyclone/apply/: a configuration over a base file, the expected bytes and notes or the
    words that a refusal names. The expected bytes come from the builders of this file, not from the code under test."""
    files = {}
    A, B = images['image_a_basic'], images['image_b_basic']

    def plain_of(im):
        return json.loads(json.dumps(config_form(image_doc(im, 0, 'tc_image', image_bytes(im))[0], SLOT_TABLES)))

    def case(name, base_name, base_bytes, config, expect=None, notes=(), refused=None):
        case_files(files, 'apply', name, {'base': base_name, 'config': 'config.json'},
                   {base_name: base_bytes, 'config.json': config}, expect, list(notes), refused)

    def chan_doc(im, i):
        return channel_doc(im['layout'], i, im['channels'].get(i, chan()))

    def entry(cfg, i):
        return next(e for e in cfg['channels'] if e['index'] == i)

    ab = image_bytes(A)
    # 01 an entry with slot 5 lands on slot 5; slot 0 stays
    cfg = plain_of(A)
    entry(cfg, 5).update(name='Net 40x', rx_hz=7150000)
    chans = dict(A['channels'])
    chans[5] = dict(chans[5], name='Net 40x', rx=7150000)
    case('01_slot_in_place', 'base.tcimg', ab, cfg, image_bytes(dict(A, channels=chans)))
    # 02 a live base entry that the configuration does not name is deleted: the slot stays as a stale slot
    cfg = plain_of(A)
    cfg['channels'] = [e for e in cfg['channels'] if e['index'] != 4]
    case('02_unnamed_entry_deleted', 'base.tcimg', ab, cfg, image_bytes(dict(A, used=sorted(set(A['used']) - {4}))))
    # 03 a table that the configuration lacks stays as it is
    cfg = plain_of(A)
    del cfg['channels']
    case('03_absent_table_unchanged', 'base.tcimg', ab, cfg, ab)
    # 04 the undecoded bits of an entry stay with its place
    bb = image_bytes(B)
    cfg = plain_of(B)
    entry(cfg, 0)['name'] = 'Bask'
    chans = dict(B['channels'])
    chans[0] = dict(chans[0], name='Bask')
    case('04_undecoded_bits_stay', 'base.tcimg', bb, cfg, image_bytes(dict(B, channels=chans)))
    # 05 an entry for a slot that is not live makes the slot live
    cfg = plain_of(A)
    fresh = chan(rx=433000000, mode=0, name='Fresh')
    cfg['channels'].append(channel_doc('a', 7, fresh))
    chans = dict(A['channels'])
    chans[7] = fresh
    case('05_new_slot_goes_live', 'base.tcimg', ab, cfg,
         image_bytes(dict(A, channels=chans, used=sorted(set(A['used']) | {7}))))
    # 06 a new entry that lacks a field key is refused, and the error names the key
    cfg = plain_of(A)
    e = channel_doc('a', 7, fresh)
    del e['tone']
    cfg['channels'].append(e)
    case('06_new_entry_lacks_key', 'base.tcimg', ab, cfg, refused=['tone'])
    # 07 an unknown key is an error that names it
    cfg = plain_of(A)
    entry(cfg, 0)['bogus'] = 1
    case('07_unknown_key', 'base.tcimg', ab, cfg, refused=['bogus'])
    # 08 the envelope: pack, model and layout are named and equal the base
    cfg = plain_of(A)
    del cfg['layout']
    case('08a_no_layout', 'base.tcimg', ab, cfg, refused=['layout'])
    cfg = plain_of(A)
    cfg['layout'] = 'b'
    case('08b_other_layout', 'base.tcimg', ab, cfg, refused=['layout'])
    cfg = plain_of(A)
    cfg['radio'] = 'TC-9'
    case('08c_other_model', 'base.tcimg', ab, cfg, refused=['radio'])
    cfg = plain_of(A)
    del cfg['pack']
    case('08d_no_pack', 'base.tcimg', ab, cfg, refused=['pack'])
    # 09 a change that leaves a reference without a target is refused
    cfg = plain_of(A)
    cfg['settings']['scan_list'] = [0, 1, 50]
    case('09_reference_without_target', 'base.tcimg', ab, cfg, refused=['scan_list'])
    # 10 a reference to a slot that the same configuration makes live is accepted
    cfg = plain_of(A)
    cfg['channels'].append(channel_doc('a', 7, fresh))
    cfg['settings']['scan_list'] = [0, 1, 7]
    chans = dict(A['channels'])
    chans[7] = fresh
    case('10_reference_to_new_entry', 'base.tcimg', ab, cfg,
         image_bytes(dict(A, channels=chans, used=sorted(set(A['used']) | {7}), scan=[0, 1, 7], scan_tail=bytes([17]))))
    # 11 a delete whose referrer the same configuration changes is accepted; without that change the delete policy
    # decides (the skip list drops the slot)
    cfg = plain_of(A)
    cfg['channels'] = [e for e in cfg['channels'] if e['index'] != 3]
    cfg['slots']['skip'] = [9]
    case('11a_delete_with_referrer_changed', 'base.tcimg', ab, cfg,
         image_bytes(dict(A, used=sorted(set(A['used']) - {3}), skip=[9])))
    cfg = plain_of(A)
    cfg['channels'] = [e for e in cfg['channels'] if e['index'] != 3]
    del cfg['slots']
    case('11b_delete_policy_without_referrer', 'base.tcimg', ab, cfg,
         image_bytes(dict(A, used=sorted(set(A['used']) - {3}), skip=[9])))
    # 12 settings: a redacted secret keeps the base secret; a list of another length is refitted with its tail
    cfg = plain_of(A)
    cfg['settings']['squelch'] = 5
    cfg['settings']['scan_list'] = [0, 1]
    case('12_settings_and_refitted_list', 'base.tcimg', ab, cfg,
         image_bytes(dict(A, squelch=5, scan=[0, 1], scan_tail=bytes([0, 17]))))
    # 13 a secret in clear in a settable place is set, with a note
    cfg = plain_of(A)
    cfg['settings']['lock_code'] = 4321
    case('13_secret_in_clear_is_set', 'base.tcimg', ab, cfg, image_bytes(dict(A, lock=4321)),
         [note('secret-set', 'settings.lock_code', None, None, APPLY_NOTE_TEXT['secret-set'])])
    # 14 a configuration that changes nothing gives the bytes of the base
    case('14_nothing_changes', 'base.tcimg', ab, plain_of(A), ab)
    # 15 an absent key keeps the base value; a value that means not set (ADR 0052) is written as an edit writes it
    cfg = plain_of(A)
    cfg['channels'] = [dict(e, **{'name': e['name']}) if e['index'] != 2 else {'index': 2, 'offset_khz': 0}
                       for e in cfg['channels']]
    chans = dict(A['channels'])
    chans[2] = dict(chans[2], offset_khz=0)
    case('15_unset_value_and_absent_keys', 'base.tcimg', ab, cfg, image_bytes(dict(A, channels=chans)))
    # 7c, 7f the configuration form of an export with unchanged values: tail keys and the source section are ignored
    cfg = plain_of(A)
    cfg['source']['file'] = {'size': len(ab), 'sha256': sha(ab)}
    cfg['settings']['scan_list_tail_hex'] = '1100000000'
    case('07f_full_export_unchanged', 'base.tcimg', ab, cfg, ab,
         [note('ignored', 'source.file', None, None, APPLY_NOTE_TEXT['ignored']['source']),
          note('ignored', 'settings.scan_list_tail_hex', None, None, APPLY_NOTE_TEXT['ignored']['tail'])])
    # the liveness list is a form of an export made before the configuration form: apply asks for a fresh export
    cfg = plain_of(A)
    cfg['slots']['used'] = A['used']
    case('07f2_liveness_list_refused', 'base.tcimg', ab, cfg, refused=['slots.used'])
    # 7e a field that a structure region holds is not set: a changed value is refused, an equal one has no effect
    cfg = plain_of(A)
    cfg['header']['magic'] = 'XXXX'
    case('07e1_header_magic_refused', 'base.tcimg', ab, cfg, refused=['header.magic'])
    cfg = plain_of(A)
    cfg['header']['serial'] = 1
    case('07e2_header_value_refused', 'base.tcimg', ab, cfg, refused=['header.serial'])
    gain, step = 100000, 250
    lk_slots = linked_slots({0, 2, 3}, ['Alfa', 'Brav', 'Mike', 'Zulu'])
    lk = linked_bytes('TC1B', gain, step, 'Linked one', lk_slots)
    lk_doc = expected_for_linked('TC1B', gain, step, 'Linked one', lk_slots, lk)[1]
    lk_cfg = config_form(lk_doc)
    lk_cfg['slots'][0]['next'] = 9
    case('07e3_link_refused', 'base.tcl', lk, lk_cfg, refused=['slots.0.next'])
    zn = zones_bytes('TC1A', *ZONES_FIXTURES_APPLY['zones_names'])
    zn_cfg = config_form(expected_for_zones('TC1A', *ZONES_FIXTURES_APPLY['zones_names'], zn)[1])
    zn_cfg['header']['pin'] = 1111
    case('07e4_secret_in_structure_header_refused', 'base.tcz', zn, zn_cfg, refused=['header.pin'])
    zn_cfg = config_form(expected_for_zones('TC1A', *ZONES_FIXTURES_APPLY['zones_names'], zn)[1])
    zn_cfg['header']['pin'] = {'redacted': True}
    case('07e5_redacted_secret_in_structure_header', 'base.tcz', zn, zn_cfg, zn)
    # 7d a field of a decoded region outside settings: the banner values
    ban = banner_bytes(A, -3, 0)
    ban_cfg = config_form(expected_for_banner(A, -3, 0)[1], SLOT_TABLES)
    ban_cfg['banner']['trim'] = ban_cfg['banner']['trim'] + 1
    case('07d_decoded_region_outside_settings', 'base.tcb', ban, ban_cfg, banner_bytes(A, -1, 0))
    # 7h a firmware that differs is a note, and the bytes stay
    cfg = plain_of(A)
    cfg['header']['firmware'] = '1.99'
    case('07h_firmware_differs', 'base.tcimg', ab, cfg, ab,
         [note('firmware-differs', 'header.firmware', None, None, APPLY_NOTE_TEXT['firmware-differs'])])
    # 7g a container file: a setting is set
    cont = container_bytes(A, 1, 'TCW 2.1.0', blob, *CONTAINER_INFO['container_a'])
    doc = expected_for_container(A, 1, 'TCW 2.1.0', blob, 'container_a', *CONTAINER_INFO['container_a'])[1]
    cfg = config_form(doc, SLOT_TABLES)
    cfg['settings']['squelch'] = 6
    case('07g_container_setting', 'base.tcx', cont, cfg,
         container_bytes(dict(A, squelch=6), 1, 'TCW 2.1.0', blob, *CONTAINER_INFO['container_a']))
    return files


ZONES_FIXTURES_APPLY = {'zones_names': (0, [(0, [0, 1, 2, 0]), (1, [1, 1, 2, 2]), (2, [2, 1, 0, 0])])}


def build_fixtures():
    """-> {relative path: bytes} of every conformance file of toyclone."""
    files = {}

    def put_json(path, obj):
        files[path] = (json.dumps(obj, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')

    def put_fixture(name, ext, data, plain, lossless, secrets, detect, findings):
        base = 'toyclone/files/' + name
        files[base + ext] = data
        put_json(base + '.plain.json', config_form(plain, [('channels', 'slots.used')]))
        put_json(base + '.lossless.json', lossless)
        put_json(base + '.secrets.json', secrets)
        put_json(base + '.detect.json', detect)
        put_json(base + '.findings.json', findings)

    images = fixture_images()
    for name, im in images.items():
        data, plain, lossless, sec = expected_for_image(im, name)
        found = []
        if im['model'] == 'TC1C':
            found.append(finding('unverified-model', 'model_status', 4, 'tc_image', 'model code is not verified'))
        put_fixture(name, '.tcimg', data, plain, lossless, sec, detect_doc(data, 'tc_image', im['layout'], im['model']),
                    findings_doc(name, 'tc_image', name, 'none', found))
    blob = blob_pattern(BLOB)
    conts = {
        'container_a': (images['image_a_basic'], 1, 'TCW 2.1.0'),
        'container_b': (images['image_b_basic'], 2, 'TCW 2.2.0'),
    }
    for name, (im, version, tool) in conts.items():
        data, plain, lossless, sec = expected_for_container(im, version, tool, blob, name, *CONTAINER_INFO[name])
        put_fixture(name, '.tcx', data, plain, lossless, sec, detect_doc(data, 'tc_container', im['layout'], im['model']),
                    findings_doc(name, 'tc_container', name, 'none', []))

    # the notes files (F31): a file-only table of notes behind the image; the file grows and shrinks with the notes
    for name, (image_name, notes) in NOTES_FIXTURES.items():
        im = images[image_name]
        data, plain, lossless, sec = expected_for_notes(im, notes)
        put_fixture(name, '.tcn', data, plain, lossless, sec, detect_doc(data, 'tc_notes', im['layout'], im['model']),
                    findings_doc(name, 'tc_notes', name, 'none', []))

    # the banner files (F30, F36): a negative odd half step with a zero-special value at raw 0, and a positive even
    # half step with a zero-special value at a non-zero raw value
    banners = {'banner_a': (images['image_a_basic'], -3, 0), 'banner_b': (images['image_b_basic'], 4, 3)}
    for name, (im, trim, hold) in banners.items():
        data, plain, lossless, sec = expected_for_banner(im, trim, hold)
        crc = zlib.crc32(data[BAN_HDR:] + banner_suffix())
        assert data[4:12] == ('%08X' % crc).encode('ascii')
        put_fixture(name, '.tcb', data, plain, lossless, sec, detect_doc(data, 'tc_banner', im['layout'], im['model']),
                    findings_doc(name, 'tc_banner', name, 'none', []))

    # ---- the linked files (F32, F35): copies with an authoritative side, a prefix copy, first characters, links
    gain, step = 100000, 250
    labels = ['Alfa', 'Brav', 'Mike', 'Zulu']
    live_slots = {0, 2, 3}
    reg_slots = linked_slots(live_slots, labels)
    # an unusual order of the live slots: a link of the ring is stale in one file and the other model keeps its links
    keep_slots = linked_slots({1, 3}, ['Echo', 'Foxt', 'Golf', 'Hote'], [(0, 0, 9), (7, 5, 2), (0, 0, 9), (4, 3, 2)])
    stale_slots = [dict(s) for s in reg_slots]
    stale_slots[0]['next'] = 9
    stale_slots[3]['slot'] = 7
    linked = {
        'linked_g': ('TC1A', 'Linked one', reg_slots, {}, None, []),
        'linked_h': ('TC1B', 'Kept links', keep_slots, {}, None, []),
        'linked_copy_diff': ('TC1A', 'Copies', reg_slots,
                             {'words_orig': (gain ^ 0xFF, step), 'head': b'Zed!', 'tags': b'AlBrXxZu'}, None, None),
        'linked_stale': ('TC1A', 'Stale links', stale_slots, {}, None, None),
    }
    for name, (model, note, slots, over, _, found) in linked.items():
        data = linked_bytes(model, gain, step, note, slots, **over)
        stored = None
        if name == 'linked_copy_diff':
            stored = [{'region': 'tc_linked.words', 'offset': 0, 'hex': data[8:16].hex()},
                      {'region': 'tc_linked.block_head', 'offset': 0, 'hex': data[36:40].hex()},
                      {'region': 'tc_linked.tags', 'offset': 4, 'hex': data[76:78].hex()}]
            found = [lk_finding('tc_linked_copy', 8, 'tc_linked.words', 'differs from its authoritative side'),
                     lk_finding('tc_linked_copy', 36, 'tc_linked.block_head', 'differs from its authoritative side'),
                     lk_finding('tc_linked_copy', 76, 'tc_linked.tags', 'differs from its authoritative side')]
        if name == 'linked_stale':
            stored = [{'region': 'tc_linked.slots', 'offset': 1, 'hex': '09'},
                      {'region': 'tc_linked.slots', 'offset': 27, 'hex': '07'}]
            found = [lk_finding('tc_links', 41, 'tc_linked.slots', 'differs from the regenerated value'),
                     lk_finding('tc_links', 67, 'tc_linked.slots', 'differs from the regenerated value')]
        data, plain, lossless, sec = expected_for_linked(model, gain, step, note, slots, data, stored)
        put_fixture(name, '.tcl', data, plain, lossless, sec, detect_doc(data, 'tc_linked', 'main', model),
                    findings_doc(name, 'tc_linked', name, 'none', found))

    # ---- record order (F29): layout c of the image stores its first five channel records in reverse (made up).
    # The model code is not listed (the layout is told by its size), so the file has the unknown-model finding.
    rev_channels = {
        0: chan(rx=446006250, mode=1, tone_mode=1, tone=2, name='First', group=3, talkback=True, priority=5,
                dtmf='*123#', label='Tür1', resid=0xA),
        1: chan(rx=145600000, offset_khz=600, mode=0, high_power=True, name='Second', group=15, label='R2'),
        2: chan(rx=433000000, mode=0, name='Third', label='Gipf'),
        4: chan(rx=144300000, mode=3, name='Fifth', priority=7, resid=1),
        5: chan(rx=145000000, mode=0, name='Sixth', group=2, dtmf='555', label='stay'),
        7: chan(rx=430100000, mode=2, name='Eighth', label='H8'),
    }
    c_im = image('c', 'TC1X', rev_channels, {0, 1, 2, 4, 5, 7}, skip={1}, firmware='1.01', beep=True, backlight=2,
                 serial=4711, build=12, lock=55, squelch=4, step_hz=12500, scan=[0, 1, 4], timeout_s=90,
                 title='Reversed', spare=bytes(20))
    data, plain, lossless, sec = expected_for_image(c_im, 'image_c_reversed')
    put_fixture('image_c_reversed', '.tcimg', data, plain, lossless, sec, detect_doc(data, 'tc_image', 'c', 'TC1X'),
                findings_doc('image_c_reversed', 'tc_image', 'image_c_reversed', 'none',
                             [finding('unknown-model', 'model_unknown', 4, 'tc_image', 'model code not listed')]))

    # the zones files (schema 0.1.16): the region code of the header chooses the coding of band and levels
    ZONES_FIXTURES = {
        'zones_names': (0, [(0, [0, 1, 2, 0]), (1, [1, 1, 2, 2]), (2, [2, 1, 0, 0])]),
        'zones_offset': (1, [(0, [0, 1, 2, 3]), (5, [10, 20, 30, 40]), (200, [250, 251, 252, 255])]),
        'zones_names_offset': (2, [(0, [0, 1, 2, 0]), (1, [1, 1, 2, 2]), (2, [2, 1, 0, 0])]),
        # a raw-fallback value: stored 7, 255 and 3 plus 100 are not in the table (declared as raw values), so the document
        # shows the numbers
        'zones_raw': (2, [(0, [0, 1, 2, 0]), (7, [1, 1, 2, 3]), (255, [2, 1, 0, 0])]),
    }
    for name, (region, zones) in ZONES_FIXTURES.items():
        data = zones_bytes('TC1A', region, zones)
        data, plain, lossless, sec = expected_for_zones('TC1A', region, zones, data)
        put_fixture(name, '.tcz', data, plain, lossless, sec, detect_doc(data, 'tc_zones', 'main', 'TC1A'),
                    findings_doc(name, 'tc_zones', name, 'none', []))

    # ---- check mutants
    def mutant(case, ext, fmt, base, data, mutation, found):
        files['toyclone/check/' + case + ext] = data
        put_json('toyclone/check/' + case + '.findings.json', findings_doc(case, fmt, base, mutation, found))

    def edit(data, at, value):
        b = bytearray(data)
        b[at:at + len(value)] = value
        return bytes(b)

    a = image_bytes(images['image_a_basic'])
    b = image_bytes(images['image_b_basic'])
    ga, gb = layout_geometry('a'), layout_geometry('b')
    mutant('zero_region_nonzero', '.tcimg', 'tc_image', 'image_a_basic', edit(a, ga['reserved'] + 3, b'\x7e'),
           'a non-zero byte in the reserved zero region',
           [finding('unknown-bytes', 'zero_range_nonzero', ga['reserved'] + 3, 'tc_image.reserved', 'non-zero byte')])
    at = OFF_CH + 2 * 16 + 6
    mutant('enum_out_of_range', '.tcimg', 'tc_image', 'image_a_basic', edit(a, at, bytes([(a[at] & ~7) | 5])),
           'the mode code of channel 2 is 5, outside the table',
           [finding('value', 'field_enum', at, 'tc_image.channels', 'mode code 5', 'channels.2.mode')])
    # a value that means not set (ADR 0052): the offset of channel 2 (range 5 to 50000, unset_value 0)
    unset_at = OFF_CH + 2 * 16 + 4
    mutant('unset_value_stored', '.tcimg', 'tc_image', 'image_a_basic', edit(a, unset_at, struct.pack('<H', 0)),
           'the offset of channel 2 is stored as 0, the value that means not set', [])
    mutant('unset_value_range_exceeded', '.tcimg', 'tc_image', 'image_a_basic', edit(a, unset_at, struct.pack('<H', 10001)),
           'the offset of channel 2 is 50005, above its range and not the value that means not set',
           [finding('value', 'field_range', unset_at, 'tc_image.channels', 'offset 50005', 'channels.2.offset_khz')])
    # a stale slot (not in the used bitmap) keeps a leftover mode code outside the enum: the channel regions declare
    # in_use (schema 0.1.15), so only the used slot reports
    stale_at = OFF_CH + 20 * 16 + 6
    in_use_data = edit(edit(a, stale_at, bytes([(a[stale_at] & ~7) | 5])), at, bytes([(a[at] & ~7) | 5]))
    mutant('enum_in_unused_slot', '.tcimg', 'tc_image', 'image_a_basic', in_use_data,
           'the mode code of the used channel 2 and of the stale slot 20 is 5, outside the table',
           [finding('value', 'field_enum', at, 'tc_image.channels', 'mode code 5', 'channels.2.mode')])
    mutant('truncated', '.tcimg', 'tc_image', 'image_a_basic', a[:-10], 'the last 10 bytes are cut off',
           [finding('structure', 'size', len(a) - 10, 'tc_image', 'missing bytes')])
    mutant('trailing_bytes', '.tcimg', 'tc_image', 'image_a_basic', a + bytes(5), 'five bytes appended',
           [finding('structure', 'size', len(a), 'tc_image', 'trailing bytes')])
    c_a = container_bytes(images['image_a_basic'], 1, 'TCW 2.1.0', blob, *CONTAINER_INFO['container_a'])
    bad = bytearray(c_a)
    bad[-1] ^= 0xFF
    mutant('bad_checksum', '.tcx', 'tc_container', 'container_a', bytes(bad), 'the last byte of the checksum is flipped',
           [finding('bad-checksum', 'tc_checksum', len(c_a) - 2, 'tc_container.checksum', 'sum differs')])
    ban = banner_bytes(images['image_a_basic'], -3, 0)
    mutant('bad_banner_crc', '.tcb', 'tc_banner', 'banner_a', edit(ban, 4, bytes([ban[4] ^ 0x01])),
           'the first digit of the banner CRC text is changed',
           [finding('structure', 'tc_banner', 4, 'tc_banner.banner', 'banner text differs')])
    lk = linked_bytes('TC1A', gain, step, 'Linked one', reg_slots)
    mutant('linked_copy_differs', '.tcl', 'tc_linked', 'linked_g', edit(lk, 38, b'#'),
           'the third byte of the block head is changed',
           [lk_finding('tc_linked_copy', 38, 'tc_linked.block_head', 'differs from its authoritative side')])
    zn = zones_bytes('TC1A', *ZONES_FIXTURES['zones_names'])
    mutant('zones_undeclared_selector', '.tcz', 'tc_zones', 'zones_names', edit(zn, 8, bytes([9])),
           'the region code is 9, which no case of the band and levels names',
           [finding('value', 'field_enum', ZONES_BASE + i * ZONE_SIZE + off, 'tc_zones.body',
                    '%s: the selector tc.zn_header.region holds 9, which no case of its value_select names' % key)
            for i in range(3) for off, key in ((0, 'tc.zn_zone.band'), (1, 'tc.zn_zone.levels'))])
    mutant('linked_stale_links', '.tcl', 'tc_linked', 'linked_g', edit(lk, 58, b'\x55'),
           'the previous link of the third slot is changed',
           [lk_finding('tc_links', 58, 'tc_linked.slots', 'differs from the regenerated value')])
    # the note text of a linked file may end in zero bytes instead of spaces: a build writes spaces, and the check
    # reports the canonical form as a note of its report, not as a finding (ADR 0050)
    mutant('linked_note_padding_zero', '.tcl', 'tc_linked', 'linked_g', edit(lk, 34, b'\x00\x00'),
           'the two padding bytes of the note text are zero bytes instead of spaces',
           [])
    mutant('unknown_firmware', '.tcimg', 'tc_image', 'image_a_basic', edit(a, 8, ascii_field('9.99', 8, 0x20)),
           'the firmware string is 9.99',
           [finding('unknown-version', 'known_version', 8, 'tc_image.header', 'firmware 9.99 not known')])
    mutant('skip_without_used', '.tcimg', 'tc_image', 'image_a_basic', edit(a, OFF_BMP + 13 + 7, bytes([a[OFF_BMP + 13 + 7] | 0x10])),
           'slot 59 is in the skip bitmap but not in the used bitmap',
           [finding('bitmap-inconsistent', 'tc_bitmap', OFF_BMP + 13 + 7, 'tc_image.bitmaps', 'skipped, not used')])
    used70 = OFF_BMP + 70 // 8
    mutant('used_but_empty', '.tcimg', 'tc_image', 'image_b_basic', edit(b, used70, bytes([b[used70] | (1 << (70 % 8))])),
           'slot 70 is in the used bitmap but holds the placeholder name',
           [finding('bitmap-inconsistent', 'tc_bitmap', used70, 'tc_image.bitmaps', 'used, empty')])
    c_b = container_bytes(images['image_b_basic'], 2, 'TCW 2.2.0', blob, *CONTAINER_INFO['container_b'])
    mutant('container_version', '.tcx', 'tc_container', 'container_b', with_checksum(edit(c_b, 4, struct.pack('<H', 9))),
           'the container version is 9 (checksum fixed)',
           [finding('unknown-version', 'known_version', 4, 'tc_container.header', 'version 9 not known')])
    mirror_at = OFF_MIRROR + 5
    mutant('container_mirror_differs', '.tcx', 'tc_container', 'container_a',
           with_checksum(edit(c_a, mirror_at, bytes([c_a[mirror_at] ^ 0x01]))),
           'a byte of the settings mirror differs from the settings of the embedded image (checksum fixed)',
           [finding('structure', 'tc_copy', mirror_at, 'tc_container.settings_mirror', 'copy differs')])
    mutant('load_length_wrong', '.tcx', 'tc_container', 'container_a',
           container_bytes(images['image_a_basic'], 1, 'TCW 2.1.0', blob, *CONTAINER_INFO['container_a'], load=9999),
           'the stored load length is 9999, the embedded image has 1734 bytes (checksum fixed)',
           [finding('bad-load-length', 'tc_load_length', CON_HDR, 'tc_container.info', 'load length differs')])
    mutant('settings_copy_differs', '.tcimg', 'tc_image', 'image_a_basic', edit(a, OFF_COPY + 5, bytes([a[OFF_COPY + 5] ^ 0x01])),
           'a byte of the settings copy differs from the settings',
           [finding('structure', 'tc_copy', OFF_COPY + 5, 'tc_image.settings_copy', 'copy differs')])
    mutant('unseen_vendor_content', '.tcimg', 'tc_image', 'image_a_basic', edit(a, ga['vendor'], bytes([0, 0, 9, 9] + [0] * 8)),
           'the vendor area holds content that no file had before',
           [finding('known-undecoded', 'unknown_range_nonzero', ga['vendor'] + 2, 'tc_image.vendor', 'unseen content')])
    mutant('unknown_model', '.tcimg', 'tc_image', 'image_a_basic', edit(a, 4, b'TC9Z'), 'the model code is TC9Z',
           [finding('unknown-model', 'model_unknown', 4, 'tc_image', 'model code not listed')])
    mutant('container_image_zero_nonzero', '.tcx', 'tc_container', 'container_a',
           with_checksum(edit(c_a, IMG_BASE + ga['reserved'] + 1, b'\x01')),
           'a non-zero byte in the reserved zero region of the embedded image (checksum fixed)',
           [finding('unknown-bytes', 'zero_range_nonzero', IMG_BASE + ga['reserved'] + 1, 'tc_image.reserved', 'non-zero byte')])
    mutant('b_vendor_and_enum', '.tcimg', 'tc_image', 'image_b_basic',
           edit(edit(b, OFF_CH + 1 * 32 + 7, bytes([9])), gb['reserved'], b'\x01'),
           'tone code 9 of channel 1 and a non-zero byte in the reserved region (layout b)',
           [finding('value', 'field_enum', OFF_CH + 32 + 7, 'tc_image.channels_b', 'tone code 9'),
            finding('unknown-bytes', 'zero_range_nonzero', gb['reserved'], 'tc_image.reserved_b', 'non-zero byte')])

    # ---- normalisation cases (F16): the made-up vendor program accepts only some steps
    allowed = [5000, 6250, 10000, 12500, 20000, 25000]

    def nearest(x):
        return min(allowed, key=lambda a: (abs(a - x), a))

    for name, x, text in (('step_between', 7500, 'a step between two allowed values'),
                          ('step_allowed', 6250, 'a step that is allowed'),
                          ('step_tie', 8125, 'a step exactly between two allowed values: the smaller one'),
                          ('step_above', 30000, 'a step above the largest allowed value')):
        to = nearest(x)
        put_json('toyclone/normalisation/%s.json' % name, {
            'rule': 'writer_step', 'target': 'TC Writer (made up)', 'description': text,
            'document': {'settings': {'step_hz': x}}, 'expected': {'settings': {'step_hz': to}},
            'notes': [] if to == x else ['settings.step_hz: %d -> %d' % (x, to)],
            'schema_version': SCHEMA_VERSION})
    for name, seq in proto_fixtures(images).items():
        put_json('toyclone/proto/%s.json' % name, seq)
    put_json('toyclone/mirror/get.json', mirror_fixture())
    put_json('toyclone/gate/corpus.json', gate_corpus())
    put_json('toyclone/gate/vendor_corpus.json', vendor_corpus())
    for rel, doc in driver_fixtures(images).items():
        put_json('toyclone/driver/' + rel, doc)
    for name, data in preserve_inputs(images).items():
        files['toyclone/preserve/inputs/' + name] = data
    for name, data in verify_inputs(images).items():
        files['toyclone/verify/inputs/' + name] = data
    for rel, doc in live_set_fixtures(images).items():
        put_json('toyclone/live_set/' + rel, doc)
    for rel, doc in restore_fixtures(images).items():
        put_json('toyclone/restore/' + rel, doc)
    for name, data in restore_inputs(images).items():
        files['toyclone/restore/inputs/' + name] = data
    for rel, doc in purge_fixtures(images).items():
        put_json('toyclone/purge/' + rel, doc)
    for rel, doc in prepared_fixtures(images).items():
        put_json('toyclone/prepared/' + rel, doc)
    for rel, doc in timing_fixtures(images).items():
        put_json('toyclone/timing/' + rel, doc)
    for rel, doc in generation_fixtures(images).items():
        put_json('toyclone/generation/' + rel, doc)
    for rel, doc in radio_started_fixtures(images).items():
        put_json('toyclone/radio_started/' + rel, doc)
    files.update(edit_cases(images))
    files.update(api_edit_cases(images))
    files.update(make_fixtures_toypacket.lookup_cases('toyclone', {
        'admitted': IDENT_REQ.hex(), 'denied': live('XX 7').hex(), 'opt_in': b'TCDIAG?\r\n'.hex(),
        'not_admitted': 'c07a6dc1723c37b0'}, 'ident'))
    files.update(make_fixtures_toypacket.port_cases('toyclone'))
    files.update(ui_e2e_cases(images))
    files.update(make_fixtures_toypacket.build_fixtures())
    files.update(make_fixtures_toypacket.schema_cases('toyclone', files))
    # a value that means not set (ADR 0052): the offset of channel 0 (range 5 to 50000, unset_value 0) holds 50005. The
    # exports of the fixtures hold 0 and 600 there and are valid; only a number that is neither inside the range nor
    # the value that means not set is refused, by the anyOf of the field.
    doc = json.loads(files['toyclone/files/image_a_basic.plain.json'].decode('utf-8'))
    doc['channels'][0]['offset_khz'] = 50005
    files['toyclone/schema/unset_value_outside.json'] = (json.dumps(
        {'name': 'unset_value_outside', 'format': 'tc_image', 'lossless': False, 'document': doc, 'mutated': '50005',
         'description': 'A number field holds a value above its range that is not its value that means not set.',
         'violations': [{'path': '/channels/0/offset_khz', 'keyword': 'anyOf'}],
         'schema_version': make_fixtures_toypacket.SCHEMA_CASE_VERSION},
        indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')
    files.update(convert_fixtures(images, blob))
    files.update(apply_fixtures(images, blob))
    files.update(make_fixtures_captures.fixtures(sys.modules[__name__]))
    files.update(make_fixtures_pcapng.fixtures(files))
    return files


def manifest(files):
    rows = {p: {'size': len(d), 'sha256': sha(d)} for p, d in sorted(files.items())}
    obj = {
        'comment': 'Synthetic conformance data, generated by tools/make_fixtures.py. Every file is made up. '
                   'tools/make_fixtures.py --check regenerates it and compares.',
        'generator': 'tools/make_fixtures.py',
        'files': rows,
    }
    return (json.dumps(obj, indent=1, sort_keys=True) + '\n').encode('utf-8')


def generate():
    files = build_fixtures()
    out = dict(files)
    out['MANIFEST.json'] = manifest(files)
    return out


def write_tree(files, dest):
    dest = pathlib.Path(dest)
    for rel, data in files.items():
        p = dest / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(data)


def read_tree(root):
    root = pathlib.Path(root)
    return {p.relative_to(root).as_posix(): p.read_bytes() for p in sorted(root.rglob('*')) if p.is_file()}


def compare(expected, actual):
    """Problems between the generated files and a tree on disk."""
    problems = []
    for rel in sorted(set(expected) | set(actual)):
        if rel not in actual:
            problems.append('missing: ' + rel)
        elif rel not in expected:
            problems.append('not generated: ' + rel)
        elif expected[rel] != actual[rel]:
            problems.append('differs: ' + rel)
    return problems


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split('\n')[0])
    ap.add_argument('--check', action='store_true', help='regenerate in a temporary directory and compare')
    ap.add_argument('--out', default=str(ROOT / 'conformance'), help='directory to write (default: conformance/)')
    args = ap.parse_args(argv)
    files = generate()
    if args.check:
        with tempfile.TemporaryDirectory() as tmp:
            write_tree(files, tmp)
            fresh = read_tree(tmp)
        problems = compare(fresh, read_tree(args.out) if pathlib.Path(args.out).is_dir() else {})
        for p in problems:
            print(p)
        if problems:
            print('conformance/ is not what tools/make_fixtures.py generates: run it and commit the result')
            return 1
        print('conformance: %d files, all as generated' % len(fresh))
        return 0
    out = pathlib.Path(args.out)
    if out.is_dir():
        # remove generated files that are no longer generated, so that the tree equals the generator's output
        for rel in set(read_tree(out)) - set(files) - {'MANIFEST.json'}:
            (out / rel).unlink()
    write_tree(files, out)
    print('wrote %d files to %s' % (len(files) + 1, out))
    return 0


if __name__ == '__main__':
    sys.exit(main())
