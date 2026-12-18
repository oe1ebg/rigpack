"""The ten edit functions (ADR 0030, 0031, 0043) over inputs made in memory: results, refusals, errors."""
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
    assert set(got) - {"limits"} == shape("channels_get") and got["count"] == len(got["entries"])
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
    # `effects` is at run time only: the dictionary shape follows with the ADR 0048 schema follow-up
    assert set(d) == shape("channels_delete") | {"data", "effects"} and d["applied"] is True
    assert isinstance(d["data"], bytes) and d["effects"] == []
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


# ---- field dependency rules (schema 0.1.12): the toyclone timeout is locked while the squelch is 0 ----

def quiet():
    """The toyclone image with the squelch set to 0: (file, the result of the set)."""
    data, doc = lossless("toyclone")
    r = rk.settings_set(doc, "squelch", 0, template=data)
    assert r["applied"] is True
    return data, r


def test_a_setting_whose_condition_does_not_hold_is_refused_with_field_not_editable():
    data, r = quiet()
    doc = r["document"]
    before = copy.deepcopy(doc)
    got = rk.settings_set(doc, "timeout_s", 100, template=data)
    assert doc == before
    assert got["applied"] is False and got["document"] is None and "data" not in got
    assert got["effects"] == []
    (f,) = got["findings"]
    assert f["code"] == "field-not-editable" and f["severity"] == "error"
    assert "timeout_s" in f["message"] and "squelch" in f["message"] and "100" not in f["message"]


def test_an_applied_edit_reports_its_side_effects_and_settings_get_reports_the_lock():
    data, r = quiet()
    assert r["effects"] == [{"target": "title", "action": "set", "old": "Home base", "new": "OFF", "cause": "squelch"}]
    locked = rk.settings_get(r["document"], "timeout_s", template=data)["settings"][0]
    assert locked["editable"] is False and locked["blocked_by"] == "squelch"
    assert locked["condition"]["field"] == "squelch" and locked["effects"] == []
    free = rk.settings_get(lossless("toyclone")[1], "timeout_s", template=data)["settings"][0]
    assert free["editable"] is True and free["blocked_by"] is None
    squelch = rk.settings_get(r["document"], "squelch", template=data)["settings"][0]
    assert squelch["condition"] is None and [e["target"] for e in squelch["effects"]] == ["timeout_s", "title"]
    assert squelch["effects"][0]["action"] == "reset" and squelch["effects"][1]["value"] == "OFF"
    # the condition field changes back: the setting is editable again
    again = rk.settings_set(r["document"], "squelch", 4, template=data)
    after = rk.settings_get(again["document"], "timeout_s", template=data)["settings"][0]
    assert after["editable"] is True and after["blocked_by"] is None
    assert rk.channels_get(lossless("toyclone")[1], "tc.channels", template=data)["locked"] == []


# ---- add, duplicate, move and set-many (ADR 0043 decision 5) ----

def test_add_duplicate_move_and_set_many_have_the_dictionary_shapes_and_return_bytes():
    data, doc = lossless("toyclone")
    before = copy.deepcopy(doc)
    r = rk.channels_add(doc, "tc.channels", {"name": "Relay 9", "rx_hz": 145700000}, template=data)
    assert set(r) == shape("channels_add") | {"data"} and r["applied"] is True and isinstance(r["data"], bytes)
    assert r["slot"] == 6 and "name" in r["changed"]
    at = rk.channels_add(doc, "tc.channels", {"name": "Relay 9", "rx_hz": 145700000}, at=12, template=data)
    assert at["slot"] == 12
    d = rk.channels_duplicate(doc, "tc.channels", 1, template=data)
    assert set(d) == shape("channels_duplicate") | {"data"} and d["from"] == 1 and d["slot"] == 6
    m = rk.channels_move(doc, "tc.channels", 1, 12, template=data)
    assert set(m) == shape("channels_move") | {"data"} and (m["from"], m["to"]) == (1, 12)
    items = [{"slot": 1, "values": {"name": "A"}}, {"slot": 3, "values": {"name": "B"}}]
    many = rk.channels_set_many(doc, "tc.channels", items, template=data)
    assert set(many) == shape("channels_set_many") | {"data"} and [e["slot"] for e in many["entries"]] == [1, 3]
    assert doc == before, "the input document is not changed"


def test_the_new_functions_validate_their_arguments():
    data, doc = lossless("toyclone")
    for call in (
        lambda: rk.channels_add(doc, "nope", {}, template=data),
        lambda: rk.channels_add(doc, "tc.channels", {"name": "A", "rx_hz": 1}, at=1, template=data),
        lambda: rk.channels_add(doc, "tc.channels", {"name": "A", "rx_hz": 1}, at=500, template=data),
        lambda: rk.channels_duplicate(doc, "tc.channels", 7, template=data),
        lambda: rk.channels_move(doc, "tc.channels", 1, 3, template=data),
        lambda: rk.channels_set_many(doc, "tc.channels", [], template=data),
        lambda: rk.channels_set_many(doc, "tc.channels", [{"slot": 1, "values": {"name": "A"}}] * 2, template=data),
        lambda: rk.channels_set_many(doc, "tc.channels", "x", template=data),
    ):
        with pytest.raises(rk.RequestError):
            call()
    for call in (
        lambda: rk.channels_add(doc, "tc.channels", {}, at="x", template=data),
        lambda: rk.channels_duplicate(doc, "tc.channels", "1", template=data),
        lambda: rk.channels_move(doc, "tc.channels", 1, "3", template=data),
    ):
        with pytest.raises(TypeError):
            call()


def test_the_presentation_data_is_in_the_columns_and_settings_only_when_declared():
    data, doc = lossless("toyclone")
    cols = {c["key"]: c for c in rk.channels_get(doc, "tc.channels", template=data)["columns"]}
    assert cols["rx_hz"]["display_unit"] == "MHz" and cols["rx_hz"]["display_format"] == {
        "divisor": 1000000, "decimals": 4}
    assert not {"label", "display_unit", "display_format", "group", "order"} & set(cols["tone"])
    settings = {s["key"]: s for s in rk.settings_get(doc, template=data)["settings"]}
    assert settings["squelch"]["group"] == settings["step_hz"]["group"]
    assert "label" not in settings["lock_code"]


def test_a_list_and_its_member_column_carry_their_limits():
    lists = rk.channel_lists("toypacket")["lists"]
    assert lists[0]["limits"] == {"minimum": 1} and lists[1]["limits"] == {"capacity": 6}


def test_a_delete_that_clears_a_reference_reports_the_effects_of_its_referrer():
    base = toypacket_image("image_d_lists")
    doc = rk.export(base, lossless=True)
    done = rk.channels_delete(doc, "tp.lists", [2], template=base)
    assert done["applied"] is True
    assert done["effects"] == [{"target": "home", "action": "set", "old": 3, "new": 255, "cause": "home_list"}]
    assert rk.export(done["data"], lossless=True)["index"]["home"] == 255
    # the delete of a list that no clearing reference names fires nothing
    assert rk.channels_delete(doc, "tp.lists", [7], template=base)["effects"] == []
    # the home channel is locked while the file holds 7 channels: the delete is refused
    lock = toypacket_image("image_d_lock")
    refused = rk.channels_delete(rk.export(lock, lossless=True), "tp.lists", [2], template=lock)
    assert refused["applied"] is False and refused["document"] is None and "data" not in refused
    assert refused["effects"] == [] and [f["code"] for f in refused["findings"]] == ["field-not-editable"]

