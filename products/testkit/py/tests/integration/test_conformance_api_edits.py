"""The api edit cases of the corpus (`<pack>/api_edits/<case>.json`, SPEC R21, ADR 0030) through the wheel: the same
calls and expected files that the Rust runner and the JS integration test replay."""
import copy

import pytest

import rigpack_testkit as rk
from corpus import CORPUS, PACKS, api_edit_cases, api_edit_cases_in_manifest, json_file

CASES = api_edit_cases()


def load(pack, name):
    return json_file(CORPUS / pack / "api_edits" / (name + ".json"))


def run(call, document, base):
    fn = call["fn"]
    if fn == "channels_set":
        return rk.channels_set(document, call["list"], call["slot"], call["values"], template=base)
    if fn == "channels_delete":
        return rk.channels_delete(document, call["list"], call["slots"], template=base)
    if fn == "channels_add":
        return rk.channels_add(document, call["list"], call["values"], at=call.get("at"), template=base)
    if fn == "channels_duplicate":
        return rk.channels_duplicate(document, call["list"], call["slot"], at=call.get("at"), template=base)
    if fn == "channels_move":
        return rk.channels_move(document, call["list"], call["slot"], call["to"], template=base)
    if fn == "channels_set_many":
        return rk.channels_set_many(document, call["list"], call["items"], template=base)
    assert fn == "settings_set", fn
    return rk.settings_set(document, call["setting"], call["value"], template=base)


def test_the_cases_listed_in_the_manifest_are_the_cases_of_the_directories_and_cover_every_kind():
    assert CASES == api_edit_cases_in_manifest() != []
    assert {p for p, _ in CASES} == set(PACKS)
    assert len(CASES) == 71
    for pack in PACKS:
        own = [load(p, n) for p, n in CASES if p == pack]
        assert {c["call"]["fn"] for c in own} >= {
            "channels_set", "channels_delete", "settings_set", "channels_add", "channels_duplicate",
            "channels_move", "channels_set_many"}
        assert any(c["outcome"]["kind"] == "refused" for c in own)


@pytest.mark.parametrize("pack,name", CASES)
def test_an_api_edit_case_gives_the_recorded_outcome(pack, name):
    case = load(pack, name)
    base = (CORPUS / pack / case["base"]).read_bytes()
    document = rk.export(base, lossless=True)
    before = copy.deepcopy(document)
    outcome = case["outcome"]
    if outcome["kind"] == "error":
        with pytest.raises(getattr(rk, outcome["error"].capitalize() + "Error")):
            run(case["call"], document, base)
        assert document == before
        return
    got = run(case["call"], document, base)
    assert document == before, "the input document is not changed"
    if outcome["kind"] == "bytes":
        assert got["applied"] is True and got["findings"] == []
        expected = (CORPUS / pack / "api_edits" / outcome["file"]).read_bytes()
        assert isinstance(got["data"], bytes) and got["data"] == expected
        if "effects" in outcome:
            effects = got["effects"] if "effects" in got else [x for e in got["entries"] for x in e["effects"]]
            assert effects == outcome["effects"]
        # the document of the result is the document of the result file (its `source` facts still name the input)
        drop = lambda d: {k: v for k, v in d.items() if k != "source"}  # noqa: E731
        assert drop(got["document"]) == drop(rk.export(got["data"], lossless=True))
    else:
        assert got["applied"] is False and got["document"] is None and "data" not in got
        keys = ("code", "severity", "offset", "region")
        assert [tuple(f[k] for k in keys) for f in got["findings"]] == [
            tuple(f[k] for k in keys) for f in outcome["findings"]
        ]


def test_the_dependency_cases_of_toypacket_cover_a_refusal_an_applied_edit_and_side_effects():
    covers = {c for p, n in CASES if p == "toypacket" for c in load(p, n)["covers"]}
    assert {"dependency-refused", "dependency-applied", "dependency-effects"} <= covers


def test_channels_get_of_a_notes_file_lists_the_note_column_and_an_image_does_not():
    base = (CORPUS / "toyclone" / "files" / "notes_basic.tcn").read_bytes()
    got = rk.channels_get(rk.export(base, lossless=True), "tc.channels", template=base)
    column = next(c for c in got["columns"] if c["key"] == "note")
    assert column["type"] == "string" and column["read_only"] is False and column["range"]["max"] > 0
    assert {e["slot"]: e["note"] for e in got["entries"] if e["note"]} == {
        1: "Net 20:00", 3: "Hilltop relay", 40: "Summit"}
    assert all(isinstance(e["note"], str) for e in got["entries"])
    image = (CORPUS / "toyclone" / "files" / "image_a_basic.tcimg").read_bytes()
    plain = rk.channels_get(rk.export(image, lossless=True), "tc.channels", template=image)
    assert not any(c["key"] == "note" for c in plain["columns"])


def test_the_list_and_get_functions_give_the_limits_of_toypacket():
    lists = rk.channel_lists("toypacket")["lists"]
    assert lists[0]["limits"] == {"minimum": 1} and lists[1]["limits"] == {"capacity": 6}

    def get(name, chosen):
        data = (CORPUS / "toypacket" / "files" / name).read_bytes()
        return rk.channels_get(rk.export(data, lossless=True), chosen, template=data)

    for name, limits in [("image_a_basic.tpimg", {"capacity": 8, "minimum": 1}),
                         ("image_b_wide.tpimg", {"capacity": 3, "minimum": 1}),
                         ("image_c_narrow.tpimg", {"minimum": 1})]:
        assert get(name, "tp.channels")["limits"] == limits, name
    columns = get("image_d_lists.tpimg", "tp.lists")["columns"]
    members = next(c for c in columns if c["key"] == "members")
    assert members["limits"] == {"capacity": 6, "minimum": 1}


def condition(field, value):
    return {"field": field, "op": "ne", "value": value, "values": None}


def test_the_columns_and_settings_that_name_entries_carry_their_references():
    def lossless(pack, name):
        base = (CORPUS / pack / "files" / name).read_bytes()
        return base, rk.export(base, lossless=True)

    def column(name, list_key, key):
        base, document = lossless("toypacket", name)
        got = rk.channels_get(document, list_key, template=base)
        return next(c for c in got["columns"] if c["key"] == key)

    crew = column("image_d_tagged.tpimg", "tp.crews", "crew")["references"]
    member = {"base": 0, "none": [], "target_key": "target"}
    assert crew == [
        {**member, "list": "tp.marks", "tag": {"key": "kind", "value": 0}},
        {**member, "list": "tp.spots", "tag": {"key": "kind", "value": 1},
         "eligible": [condition("name", "Sp1")]},
    ]
    members = column("image_d_lists.tpimg", "tp.lists", "members")["references"]
    names = {"name_key": "name", "substitute_key": "freq_khz"}
    assert members == [
        {"list": "tp.channels", "base": 1, "none": [0], **names, "eligible": [condition("name", "Air")]}
    ]
    priority = column("image_d_lists.tpimg", "tp.lists", "priority")["references"]
    assert priority == [
        {"list": "tp.channels", "base": 1, "none": [0], **names, "eligible": [condition("mode", "AM")]}
    ]
    assert "references" not in column("image_d_lists.tpimg", "tp.lists", "name")
    base, document = lossless("toyclone", "image_a_basic.tcimg")
    got = rk.settings_get(document, "scan_list", template=base)["settings"][0]
    assert got["references"] == [{"list": "tc.channels", "base": 0, "none": []}]


def test_add_duplicate_and_bulk_set_refuse_an_ineligible_target():
    base = (CORPUS / "toypacket" / "files" / "image_d_lists.tpimg").read_bytes()
    document = rk.export(base, lossless=True)
    values = {"name": "Aaa", "members": [1], "priority": 3}
    results = [
        rk.channels_add(document, "tp.lists", values, template=base),
        # the list with id 7 holds an AM priority channel, which its copy would name anew
        rk.channels_duplicate(document, "tp.lists", 7, template=base),
        rk.channels_set(document, "tp.lists", 1, values, template=base),
        rk.channels_set_many(
            document, "tp.lists",
            [{"slot": 2, "values": {"priority": 1}}, {"slot": 5, "values": {"priority": 3}}], template=base),
    ]
    for result in results:
        assert result["applied"] is False and result["document"] is None
        assert [f["code"] for f in result["findings"]] == ["ineligible-target"]


def test_the_teams_list_is_read_with_the_references_of_its_members_and_its_lead():
    data = (CORPUS / "toypacket" / "files" / "image_d_teams.tpimg").read_bytes()
    got = rk.channels_get(rk.export(data, lossless=True), "tp.teams", template=data)
    references = {c["key"]: c.get("references") for c in got["columns"]}
    assert references["members"] == [{"list": "tp.marks", "base": 0, "none": []}]
    assert references["lead"] == [{"list": "tp.marks", "base": 0, "none": [255]}]
    assert got["count"] == 2
