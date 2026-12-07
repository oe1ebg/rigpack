"""The `events` list of an identify over the fake GATT peer (ADR 0037), on a made-up transcript written here: one
identity read with two unsolicited frames, and the same read without them.
"""
import json

import pytest

from rigpack_testkit import _testkit

fake = _testkit._fake

EXCHANGE = [
    {"send": "a5000e50017a500000000674702d707731fd"},
    {"recv": "a50004d0017a00f4", "at": 5},
    {"send": "a5000850037a00000000007a"},
    {"recv": "a500037f01052d", "at": 10},
    {"recv": "a50011d0037a000154503141312e303120202020", "at": 15},
    {"recv": "5a", "at": 20},
    {"send": "a5000850027a000000000079"},
    {"recv": "a500037f022851", "at": 25},
    {"recv": "a50004d0027a00f5", "at": 30},
]
EVENTS = [
    {"session": "identify", "id": "link_alert", "at_ms": 10, "hex": "a500037f01052d"},
    {"session": "identify", "id": "level_note", "at_ms": 25, "hex": "a500037f022851"},
]


@pytest.mark.parametrize("quiet", [False, True])
def test_an_identify_returns_the_events_that_arrived(tmp_path, quiet):
    frames = {e["hex"] for e in EVENTS}
    exchange = [e for e in EXCHANGE if not (quiet and e.get("recv") in frames)]
    path = tmp_path / "identify.json"
    path.write_text(json.dumps({"schema_version": "0.1.0", "kind": "packet", "events": exchange}), encoding="utf-8")
    result, _, _ = fake.identify("toypacket", gatt=[str(path)])
    assert result["events"] == ([] if quiet else EVENTS)
