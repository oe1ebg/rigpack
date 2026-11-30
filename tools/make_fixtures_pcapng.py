"""Made-up pcapng fixtures of a toyclone session (SPEC R11, capability P50): conformance/toyclone/capture_export/.

The folder holds the transcript of a generated toyclone driver session (its events are taken from the generated driver
fixtures), its pcapng, a wire log that ends inside a block in the middle of the session, and the expected results.
The pcapng is written here, in Python, from the conventions that crates/rigpack-io/src/pcapng.rs documents; the Rust
code is never called, so the writer and this generator check each other.

Conventions (a second time, on purpose): little endian; one section header (the description as its comment), one
interface description (link type 147 for a stream transcript, 148 for a packet one, if_tsresol 3), then one enhanced
packet per event. A send is outbound (epb_flags 2), a recv inbound (1); the time of a recv or a tick is its own, any other
event carries the time of the last recv or tick before it (0 at the start). A tick, a disconnect and a control are
packets of length 0 with the comment `timeout`, `disconnect` or `control <json>`. Option order of a packet: epb_flags,
the comments, the end.

Files:
  session.transcript.json  the transcript (JSON)
  session.pcapng           its pcapng
  session.cut.pcapng       the same session as a wire log that was cut off inside a block
  expected.json            the event count, the number of complete events of the cut log and the cut offset
"""
import json
import pathlib
import struct

LINK_STREAM, LINK_PACKET = 147, 148
SOURCE = 'toyclone/driver/success/01-backup.json'
VERSIONS = pathlib.Path(__file__).resolve().parents[1] / 'spec' / 'schema' / 'versions.json'
DESCRIPTION = 'toyclone backup session (synthetic)'


def pad4(b):
    return b + b'\0' * (-len(b) % 4)


def option(code, value):
    return struct.pack('<HH', code, len(value)) + pad4(value)


END = b'\0\0\0\0'


def block(kind, body):
    total = len(body) + 12
    return struct.pack('<II', kind, total) + body + struct.pack('<I', total)


def section_header(description=None):
    body = struct.pack('<IHHq', 0x1A2B3C4D, 1, 0, -1)
    if description is not None:
        body += option(1, description.encode('utf-8')) + END
    return block(0x0A0D0D0A, body)


def interface_block(kind):
    link = LINK_PACKET if kind == 'packet' else LINK_STREAM
    return block(1, struct.pack('<HHI', link, 0, 0) + option(9, b'\x03') + END)


def control_comment(control):
    return 'control ' + json.dumps(control, sort_keys=True, separators=(',', ':'))


def packet_block(event, time, redactions=()):
    flags, comment, data = None, None, b''
    if 'send' in event:
        flags, data = 2, bytes.fromhex(event['send'])
    elif 'recv' in event:
        flags, data = 1, bytes.fromhex(event['recv'])
    elif 'tick' in event:
        comment = 'timeout'
    elif 'disconnect' in event:
        comment = 'disconnect'
    else:
        comment = control_comment(event['control'])
    body = struct.pack('<IIIII', 0, time >> 32, time & 0xFFFFFFFF, len(data), len(data)) + pad4(data)
    if flags is not None:
        body += option(2, struct.pack('<I', flags))
    if comment is not None:
        body += option(1, comment.encode('utf-8'))
    for r in redactions:
        text = 'redacted %s %s %d %d' % (r['key'], r['kind'], r['offset'], r['size'])
        body += option(1, text.encode('utf-8'))
    return block(6, body + END)


def pcapng(transcript):
    """-> (bytes, [(start, end) of every block])."""
    parts = [section_header(transcript.get('description')), interface_block(transcript.get('kind', 'stream'))]
    last = 0
    for i, event in enumerate(transcript['events']):
        if 'recv' in event:
            last = event['at']
        elif 'tick' in event:
            last = event['tick']
        spans = [r for r in transcript.get('redactions', []) if r['event'] == i]
        parts.append(packet_block(event, last, spans))
    out, at = [], 0
    for p in parts:
        out.append((at, at + len(p)))
        at += len(p)
    return b''.join(parts), out


def put_json(obj):
    return (json.dumps(obj, indent=1, sort_keys=True, ensure_ascii=False) + '\n').encode('utf-8')


def fixtures(files):
    """-> {relative path under conformance/: bytes}; `files` are the fixtures made so far."""
    source = json.loads(files[SOURCE])
    version = json.loads(VERSIONS.read_text(encoding='utf-8'))['schemas']['transcript.schema.json']['version']
    transcript = {'schema_version': version, 'description': DESCRIPTION, 'events': source['events']}
    data, spans = pcapng(transcript)
    n = len(transcript['events'])
    k = n // 2                     # the cut falls inside the packet block of event k (neither the first nor the last)
    start, end = spans[2 + k]
    assert 0 < k < n - 1 and end - start > 12
    cut = start + (end - start) // 2
    base = 'toyclone/capture_export/'
    expected = {
        'description': 'The made-up toyclone session of session.transcript.json as pcapng, and the same session as a wire '
                       'log cut off inside the packet block of event `complete_events_of_cut` (counted from 0).',
        'event_count': n, 'kind': 'stream', 'complete_events_of_cut': k, 'cut_offset': start,
        'cut_length': cut, 'full_length': len(data),
    }
    return {
        base + 'session.transcript.json': put_json(transcript),
        base + 'session.pcapng': data,
        base + 'session.cut.pcapng': data[:cut],
        base + 'expected.json': put_json(expected),
    }
