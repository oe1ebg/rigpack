"""Unit tier for tools/make_fixtures_pcapng.py (data-free: the fixtures are made up and generated in memory)."""
import json
import pathlib
import struct
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import make_fixtures_pcapng as pc  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
BASE = 'toyclone/capture_export/'


def source():
    return {pc.SOURCE: (ROOT / 'conformance' / pc.SOURCE).read_bytes()}


@pytest.fixture(scope='module')
def files():
    return pc.fixtures(source())


def blocks(data):
    out, at = [], 0
    while at < len(data):
        kind, total = struct.unpack_from('<II', data, at)
        assert total % 4 == 0 and struct.unpack_from('<I', data, at + total - 4)[0] == total
        out.append((at, kind, total))
        at += total
    return out


def test_generation_is_deterministic(files):
    assert files == pc.fixtures(source())
    assert set(files) == {BASE + n for n in ('session.transcript.json', 'session.pcapng', 'session.cut.pcapng', 'expected.json')}


def test_the_pcapng_has_the_documented_block_layout(files):
    data = files[BASE + 'session.pcapng']
    transcript = json.loads(files[BASE + 'session.transcript.json'])
    layout = blocks(data)
    assert [b[1] for b in layout[:2]] == [0x0A0D0D0A, 1]
    assert all(b[1] == 6 for b in layout[2:])
    assert len(layout) == 2 + len(transcript['events'])
    assert data[8:12] == bytes.fromhex('4d3c2b1a')
    link = struct.unpack_from('<H', data, layout[1][0] + 8)[0]
    assert link == 147


def test_a_send_is_outbound_and_a_recv_inbound(files):
    data = files[BASE + 'session.pcapng']
    events = json.loads(files[BASE + 'session.transcript.json'])['events']
    for (at, _, total), event in zip(blocks(data)[2:], events):
        captured = struct.unpack_from('<I', data, at + 20)[0]
        if 'send' in event or 'recv' in event:
            assert data[at + 28:at + 28 + captured] == bytes.fromhex(event.get('send') or event.get('recv'))
            code, length, flags = struct.unpack_from('<HHI', data, at + 28 + (captured + 3) // 4 * 4)
            assert (code, length, flags) == (2, 4, 2 if 'send' in event else 1)
        else:
            assert captured == 0


def test_the_cut_falls_inside_a_packet_block_that_is_neither_first_nor_last(files):
    data = files[BASE + 'session.pcapng']
    cut = files[BASE + 'session.cut.pcapng']
    expected = json.loads(files[BASE + 'expected.json'])
    assert data.startswith(cut) and len(cut) == expected['cut_length'] < len(data)
    layout = blocks(data)
    packets = layout[2:]
    inside = [i for i, (at, _, total) in enumerate(packets) if at < len(cut) < at + total]
    assert inside == [expected['complete_events_of_cut']]
    assert 0 < inside[0] < len(packets) - 1
    assert packets[inside[0]][0] == expected['cut_offset']
    assert expected['event_count'] == len(packets) == len(json.loads(files[BASE + 'session.transcript.json'])['events'])
