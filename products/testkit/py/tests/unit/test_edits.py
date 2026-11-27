"""The six edit functions (ADR 0030, 0031) over inputs made in memory: results, refusals, errors."""
import copy

import pytest

import rigpack_testkit as rk
from support import dictionary, toyclone_image, toypacket_image

PACKS = {
    "toyclone": (toyclone_image(), "tc.channels"),
    "toypacket": (toypacket_image(), None),
}


def shape(name):
    ref = dictionary()["functions"][name]["result"]["type"].lstrip("$")
    return set(dictionary()["shapes"][ref]["keys"])


def lossless(pack):
    data = PACKS[pack][0]
    return data, rk.export(data, lossless=True)


def first_list(pack):
    return rk.channel_lists(pack)["lists"][0]["list"]


@pytest.mark.parametrize("pack", sorted(PACKS))
def test_channel_lists_and_the_get_functions_have_the_dictionary_shapes(pack):
    lists = rk.channel_lists(pack)
    assert set(lists) == shape("channel_lists") and lists["pack"] == pack and lists["lists"]
    data, doc = lossless(pack)
    got = rk.channels_get(doc, first_list(pack), template=data)
    assert set(got) == shape("channels_get") and got["count"] == len(got["entries"])
    everything = rk.settings_get(doc, template=data)
    assert set(everything) == shape("settings_get") and everything["setting"] is None
    key = everything["settings"][0]["key"]
    one = rk.settings_get(doc, key, template=data)
    assert one["settings"] == [everything["settings"][0]] and one["setting"] == key


def test_channels_set_changes_only_the_slot_and_returns_the_file_as_bytes():
    data, doc = lossless("toyclone")
    before = copy.deepcopy(doc)
    r = rk.channels_set(doc, "tc.channels", 1, {"name": "Relay 8", "tone_mode": "off"}, template=data)
    assert doc == before
    assert set(r) == shape("channels_set") | {"data"}
    assert r["applied"] is True and isinstance(r["data"], bytes) and r["data"] != data
    assert r["document"] != doc
    assert rk.check(r["data"])["ok"] is True


def test_channels_delete_and_settings_set_return_bytes_when_applied():
    data, doc = lossless("toyclone")
    d = rk.channels_delete(doc, "tc.channels", [1], template=data)
    assert set(d) == shape("channels_delete") | {"data"} and d["applied"] is True
    assert isinstance(d["data"], bytes)
    pdata, pdoc = lossless("toypacket")
    name = rk.settings_get(pdoc, template=pdata)["settings"][0]["key"]
    old = rk.settings_get(pdoc, name, template=pdata)
    s = rk.settings_set(pdoc, name, old["settings"][0]["value"], template=pdata)
    assert set(s) == shape("settings_set") | {"data"} and s["applied"] is True
    assert s["data"] == pdata


def test_a_refused_edit_has_no_document_and_no_data():
    data, doc = lossless("toyclone")
    r = rk.settings_set(doc, "scan_list", [0, 1, 99], template=data)
    assert r["applied"] is False and r["document"] is None and "data" not in r
    assert r["findings"] and set(r["findings"][0]) >= {"code", "severity", "offset", "region"}


def test_unknown_names_raise_request_and_a_non_document_raises_document():
    data, doc = lossless("toyclone")
    with pytest.raises(rk.RequestError):
        rk.channel_lists("nosuch")
    with pytest.raises(rk.RequestError):
        rk.channels_get(doc, "nope", template=data)
    with pytest.raises(rk.RequestError):
        rk.settings_get(doc, "nope", template=data)
    with pytest.raises(rk.RequestError):
        rk.settings_set(doc, "nope", 1, template=data)
    with pytest.raises(rk.DocumentError):
        rk.channels_get({"not": "a document"}, "tc.channels")
    with pytest.raises(rk.DocumentError):
        rk.channels_delete([], "tc.channels", [1])


def test_redacted_secrets_without_a_template_are_refused_and_bad_arguments_are_type_errors():
    data, doc = lossless("toyclone")
    with pytest.raises(rk.DocumentError):
        rk.channels_get(doc, "tc.channels")
    with pytest.raises(TypeError):
        rk.channels_get(doc, "tc.channels", template="text")
    with pytest.raises(TypeError):
        rk.channels_delete(doc, "tc.channels", "1", template=data)
