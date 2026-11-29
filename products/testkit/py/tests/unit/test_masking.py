"""Keyed masking (ADR 0033 WP5, schema 0.1.13) through the wheel: the seeds of a plain build come from os.urandom."""
import copy

import rigpack_testkit as rk
import pytest
from support import mp

CALLSIGN_AT, PASSCODE_AT = slice(16, 20), slice(26, 28)


def plain_document():
    return {
        "radio": "TP-1", "pack": "toypacket", "layout": "main",
        "source": {"format": "tp_masked"},
        "header": {"magic": "TPMK", "model": "TP1A"},
        "settings": {"callsign": "OE1ABC", "passcode": "sesame", "gain": 7},
    }


def fixture():
    return mp.masked_bytes(*mp.MASKED_FIXTURES["masked_a"])


def test_the_masked_fixture_exports_plain_without_the_seed_and_lossless_with_it():
    data = fixture()
    plain = rk.export(data)
    assert plain["settings"]["callsign"] == "OE1ABC"
    assert "callsign_seed" not in plain["settings"] and "passcode_seed" not in plain["settings"]
    assert plain["settings"]["passcode"] == {"redacted": True}
    lossless = rk.export(data, lossless=True)
    assert lossless["settings"]["callsign_seed"] == data[CALLSIGN_AT].hex()
    assert lossless["settings"]["passcode_seed"] == data[PASSCODE_AT].hex()
    assert rk.check(data)["findings"] == []


def test_the_lossless_round_trip_gives_the_masked_fixture_back():
    data = fixture()
    doc = rk.export(data, lossless=True)
    assert rk.build(doc, data)["data"] == data


def test_two_plain_builds_store_different_seeds_and_the_same_plain_values():
    a = rk.build(plain_document())["data"]
    b = rk.build(plain_document())["data"]
    assert len(a) == 29 and a[CALLSIGN_AT] != b[CALLSIGN_AT]
    pa, pb = rk.export(a), rk.export(b)
    for p in (pa, pb):
        p.pop("source")
    assert pa == pb and pa["settings"]["callsign"] == "OE1ABC"


def test_an_applied_settings_edit_stores_a_fresh_seed_and_keeps_the_values():
    data = fixture()
    doc = rk.export(data, lossless=True)
    before = copy.deepcopy(doc)
    r = rk.settings_set(doc, "gain", 3, template=data)
    assert doc == before and r["applied"] is True
    assert r["data"][CALLSIGN_AT] != data[CALLSIGN_AT]
    after = rk.export(r["data"])
    assert after["settings"]["gain"] == 3 and after["settings"]["callsign"] == "OE1ABC"
    keys = [s["key"] for s in rk.settings_get(doc, template=data)["settings"]]
    assert "callsign" in keys and not any(k.endswith("_seed") for k in keys)


def test_a_bad_lossless_seed_is_refused_and_the_message_does_not_show_it():
    data = fixture()
    doc = rk.export(data, lossless=True)
    doc["settings"]["callsign_seed"] = "abcd"
    with pytest.raises(Exception) as e:
        rk.build(doc, data)
    assert "callsign_seed" in str(e.value) and "abcd" not in str(e.value)
