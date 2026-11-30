"""`document_schema` and `validate_document` (ADR 0033 WP6): the schema of a format, a valid and an invalid document, the
errors, and the rule that no result repeats a value of the document."""
import copy
import json

import pytest

import rigpack_testkit as rk
from support import toyclone_image, toypacket_image, validate


def refs(node):
    """Every `$ref` of a schema."""
    if isinstance(node, dict):
        for k, v in node.items():
            if k == "$ref":
                yield v
            else:
                yield from refs(v)
    elif isinstance(node, list):
        for v in node:
            yield from refs(v)


def export(data, lossless=False):
    return rk.export(data, lossless=lossless)


def test_the_schema_is_self_contained_draft_2020_12_and_names_its_origin():
    s = rk.document_schema("tc_image", pack="toyclone")
    assert s["$schema"] == "https://json-schema.org/draft/2020-12/schema"
    assert all(r.startswith("#") for r in refs(s))
    note = s["x-rigpack"]
    assert (note["pack"], note["format"], note["mode"]) == ("toyclone", "tc_image", "plain")
    assert note["layout"] == ["a", "b", "c"]
    assert note["spec_version"]
    validate("cli_results.schema.json#/$defs/schema", s)


def test_two_calls_give_the_same_schema():
    a = json.dumps(rk.document_schema("tc_image", lossless=True), sort_keys=True)
    b = json.dumps(rk.document_schema("tc_image", lossless=True), sort_keys=True)
    assert a == b


def test_plain_refuses_the_lossless_keys_and_lossless_accepts_them():
    plain = rk.document_schema("tp_image", pack="toypacket")
    lossless = rk.document_schema("tp_image", lossless=True, pack="toypacket")
    assert "unknown_hex" not in plain["properties"]
    assert "unknown_hex" in lossless["properties"]
    assert plain["additionalProperties"] is False


def test_one_layout_gives_the_exact_schema():
    s = rk.document_schema("tc_image", layout="b")
    assert s["x-rigpack"]["layout"] == "b"
    assert s["properties"]["layout"] == {"const": "b"}


@pytest.mark.parametrize("data", [toyclone_image(), toypacket_image()])
@pytest.mark.parametrize("lossless", [False, True])
def test_an_export_validates(data, lossless):
    r = rk.validate_document(export(data, lossless), lossless=lossless)
    validate("document_validation.schema.json", r)
    assert r["valid"] is True and r["violations"] == [] and r["truncated"] is False
    assert r["mode"] == ("lossless" if lossless else "plain")


def test_a_defect_gives_one_violation_with_its_path_and_keyword():
    doc = export(toyclone_image())
    bad = copy.deepcopy(doc)
    bad["settings"]["squelch"] = "loud"
    r = rk.validate_document(bad)
    assert r["valid"] is False
    assert [(v["path"], v["keyword"]) for v in r["violations"]] == [("/settings/squelch", "type")]
    bad = copy.deepcopy(doc)
    del bad["settings"]["squelch"]
    bad["settings"]["extra"] = 1
    r = rk.validate_document(bad)
    assert [(v["path"], v["keyword"]) for v in r["violations"]] == [
        ("/settings", "required"),
        ("/settings/extra", "additionalProperties"),
    ]


def test_a_secret_of_the_wrong_form_is_named_by_its_path_and_never_repeated():
    doc = export(toyclone_image())
    doc["settings"]["lock_code"] = "hunter2-secret-value"
    r = rk.validate_document(doc)
    assert [(v["path"], v["keyword"]) for v in r["violations"]] == [("/settings/lock_code", "anyOf")]
    assert "hunter2" not in json.dumps(r)


def test_the_format_and_the_pack_can_be_given_and_the_errors_have_their_kinds():
    doc = export(toypacket_image())
    assert rk.validate_document(doc, pack="toypacket", format="tp_image")["valid"] is True
    no_format = copy.deepcopy(doc)
    del no_format["source"]
    with pytest.raises(rk.DocumentError):
        rk.validate_document(no_format)
    # the format is named, so the document is checked; it lacks `source`, which its schema requires
    r = rk.validate_document(no_format, format="tp_image")
    assert [(v["path"], v["keyword"]) for v in r["violations"]] == [("", "required")]
    with pytest.raises(rk.RigpackError) as e:
        rk.validate_document(doc, format="no_such_format")
    assert e.value.kind == "request"
    with pytest.raises(rk.RigpackError) as e:
        rk.validate_document(doc, pack="no_such_pack")
    assert e.value.kind == "request"
    with pytest.raises(rk.RigpackError) as e:
        rk.document_schema("no_such_format")
    assert e.value.kind == "request"
    with pytest.raises(rk.RigpackError) as e:
        rk.document_schema("tc_image", layout="zz")
    assert e.value.kind == "request"
    with pytest.raises(rk.RigpackError) as e:
        rk.document_schema("tc_image", pack="toypacket")
    assert e.value.kind == "request"
