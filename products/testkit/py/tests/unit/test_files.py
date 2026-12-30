"""The file functions over inputs made in memory: every function, its schema and its errors."""
import copy

import pytest

import rigpack_testkit as rk
from support import (
    check_regions,
    dictionary,
    everything,
    mutated,
    toyclone_container,
    toyclone_image,
    toypacket_container,
    toypacket_image,
    unredacted,
    validate,
    with_hex_data,
    without_data,
)

FILES = everything()


@pytest.fixture(params=sorted(FILES))
def file(request):
    return FILES[request.param]


def schema_of(name):
    return dictionary()["functions"][name]["result"]["schema"]


def test_detect_names_the_format_and_follows_its_schema(file):
    d = rk.detect(file)
    validate(schema_of("detect"), d)
    assert d["pack"] in {"toyclone", "toypacket"}


def test_the_bytes_arguments_take_bytes_bytearray_and_memoryview():
    data = toyclone_image()
    want = rk.detect(data)
    assert rk.detect(bytearray(data)) == want
    assert rk.detect(memoryview(data)) == want
    with pytest.raises(TypeError):
        rk.detect("text")
    with pytest.raises(TypeError):
        rk.detect(12)


def test_check_follows_its_schema_and_strict_counts_every_finding(file):
    report = rk.check(file)
    validate(schema_of("check"), report)
    assert report["ok"] is True
    strict = rk.check(file, strict=True)
    validate(schema_of("check"), strict)
    assert strict["ok"] is (not strict["findings"])


def test_check_reports_errors_of_a_broken_file():
    data = toyclone_container()
    report = rk.check(data[:-1] + bytes([data[-1] ^ 1]))
    validate(schema_of("check"), report)
    assert report["ok"] is False
    assert any(f["severity"] == "error" for f in report["findings"])


def test_check_takes_a_document(file):
    doc = rk.export(file)
    import json

    report = rk.check(json.dumps(doc).encode("utf-8"))
    validate(schema_of("check"), report)
    assert report["format"] is None


def test_info_follows_its_schema(file):
    validate(schema_of("info"), rk.info(file))


def test_export_follows_the_document_schema_in_both_modes(file):
    for lossless in (False, True):
        doc = rk.export(file, lossless=lossless)
        validate("document.schema.json", doc)
    assert rk.export(file) == rk.export(file, lossless=False)


def test_a_lossless_export_builds_the_same_bytes(file):
    doc = rk.export(file, lossless=True)
    built = rk.build(doc, file)
    assert built["data"] == file
    validate(schema_of("build"), with_hex_data(built))
    assert built["bytes"] == len(file)


def test_build_from_a_document_alone_and_with_a_document_as_template():
    data = toypacket_image()
    doc = unredacted(rk.export(data, lossless=True))
    plain = unredacted(rk.export(data))
    again = rk.build(plain, to=doc["source"]["format"], force=True)
    validate(schema_of("build"), with_hex_data(again))
    merged = rk.build(plain, doc, force=True)
    validate(schema_of("build"), with_hex_data(merged))
    assert rk.detect(merged["data"]) == rk.detect(data)


def test_build_refuses_a_document_with_check_errors_unless_forced():
    data = toyclone_image()
    doc = rk.export(data, lossless=True)
    doc["settings"]["squelch"] = 99
    with pytest.raises(rk.RefusedError) as e:
        rk.build(doc, data)
    assert e.value.kind == "refused"
    forced = rk.build(doc, data, force=True)
    assert forced["errors"] > 0 and forced["data"]
    validate(schema_of("build"), with_hex_data(forced))


def test_build_errors():
    data = toyclone_image()
    doc = rk.export(data, lossless=True)
    with pytest.raises(rk.RigpackError):
        rk.build({"radio": "TC-1"})
    with pytest.raises(rk.RequestError):
        rk.build(object())
    with pytest.raises(rk.RigpackError):
        rk.build(doc, to="no-such-format", force=True)
    with pytest.raises(TypeError):
        rk.build(doc, 5)


def test_build_with_a_redacted_document_and_no_template_is_refused_as_a_document_error():
    doc = rk.export(toyclone_image(), lossless=True)
    with pytest.raises(rk.DocumentError):
        rk.build(doc)


def test_convert_by_template_and_by_defaults():
    source = toypacket_image()
    template = toyclone_image("image_a_empty")
    out = rk.convert(source, "toyclone", "tc_image", template=template, force=True)
    validate(schema_of("convert"), without_data(out))
    assert out["pack"] == "toyclone" and out["format"] == "tc_image" and out["data"]
    assert rk.detect(out["data"])["pack"] == "toyclone"
    by_model = rk.convert(source, "toyclone", "tc_image", model="TC1A", params={"model": "TC1A"}, force=True)
    validate(schema_of("convert"), without_data(by_model))
    doc_in = rk.convert(
        unredacted(rk.export(source, lossless=True)),
        "toyclone",
        "tc_image",
        template=unredacted(rk.export(template, lossless=True)),
        force=True,
    )
    assert doc_in["pack"] == "toyclone"


def test_convert_over_a_template_takes_the_rule_parameters():
    source = toyclone_image("image_a_basic")
    template = toyclone_image("image_a_empty")
    out = rk.convert(source, "toyclone", "tc_image", template=template, params={"offset_scale": 2}, force=True)
    assert rk.export(out["data"])["channels"][1]["offset_khz"] == 1200
    with pytest.raises(rk.RequestError, match="offset_scale"):
        rk.convert(source, "toyclone", "tc_image", template=template, force=True)
    with pytest.raises(rk.RequestError, match="offset_scale"):
        rk.convert(source, "toyclone", "tc_image", template=template, params={"offset_scale": 9}, force=True)


def test_convert_takes_the_pack_options_of_the_target():
    source = toypacket_image()
    ok = rk.convert(source, "toyclone", "tc_image", model="TC1A", params={"model": "TC1A"}, force=True, options={"region": "a"})
    assert ok["pack"] == "toyclone"
    with pytest.raises(rk.RequestError, match="colour"):
        rk.convert(source, "toyclone", "tc_image", model="TC1A", params={"model": "TC1A"}, force=True, options={"colour": "a"})
    with pytest.raises(rk.RequestError, match="region"):
        rk.convert(source, "toyclone", "tc_image", model="TC1A", params={"model": "TC1A"}, force=True, options={"region": "z"})
    with pytest.raises(TypeError):
        rk.convert(source, "toyclone", "tc_image", model="TC1A", options={"region": 2})


def test_convert_errors():
    source = toypacket_image()
    with pytest.raises(rk.RequestError):
        rk.convert(source, "toyclone", "tc_image")
    with pytest.raises(rk.RequestError):
        rk.convert(source, "toyclone", "tc_image", template=toyclone_image(), model="TC1A")
    with pytest.raises(rk.RequestError):
        rk.convert(source, "toyclone", "tc_image", model="TC1A", params=[1])
    with pytest.raises(rk.RigpackError):
        rk.convert(source, "no-pack", "tc_image", model="TC1A")


def test_diff_follows_its_schema_and_sees_a_change():
    a, b = toyclone_image("image_a_basic"), toyclone_image("image_a_edit")
    same = rk.diff(a, a)
    validate(schema_of("diff"), same)
    assert same["differs"] is False
    changed = rk.diff(a, b)
    validate(schema_of("diff"), changed)
    assert changed["differs"] is True
    with pytest.raises(rk.RequestError):
        rk.diff(a, toypacket_image())


def test_dump_gives_hex_or_decoded_values(file):
    rows = rk.regions(file)
    check_regions(rows)
    key = rows[0]["key"]
    raw = rk.dump(file, key)
    validate(schema_of("dump"), raw)
    assert raw["region"] == key
    for row in rows:
        try:
            decoded = rk.dump(file, row["key"], decoded=True)
        except rk.RigpackError:
            continue
        validate(schema_of("dump"), decoded) if "hex" in decoded else None
        break


def test_dump_unknown_region_is_a_request_error():
    with pytest.raises(rk.RequestError) as e:
        rk.dump(toyclone_image(), "no-such-region")
    assert e.value.kind == "request"


def test_yaml_round_trips_every_document(file):
    for lossless in (False, True):
        doc = rk.export(file, lossless=lossless)
        text = rk.document_to_yaml(doc)
        assert isinstance(text, str)
        assert rk.document_from_yaml(text) == doc


def test_yaml_errors():
    with pytest.raises(rk.DocumentError):
        rk.document_from_yaml("[")
    with pytest.raises(rk.RequestError):
        rk.document_to_yaml({"a": b"bytes"})
    with pytest.raises(rk.RequestError):
        rk.document_to_yaml({1: 2})
    with pytest.raises(rk.RequestError):
        rk.document_to_yaml({"a": 2**70})
    with pytest.raises(rk.RequestError):
        rk.document_to_yaml({"a": float("nan")})


def test_plain_data_converts_both_ways():
    doc = {"radio": "x", "n": 3, "f": 1.5, "b": True, "z": None, "t": (1, 2), "l": [1, {"k": "v"}], "big": 2**63}
    back = rk.document_from_yaml(rk.document_to_yaml(doc))
    assert back["n"] == 3 and back["f"] == 1.5 and back["b"] is True and back["z"] is None
    assert back["t"] == [1, 2] and back["l"] == [1, {"k": "v"}] and back["big"] == 2**63


def test_parse_errors_carry_offset_and_region():
    data = toypacket_container()
    with pytest.raises(rk.ParseError) as e:
        rk.info(mutated(data, 10))
    assert e.value.kind == "parse"
    assert isinstance(e.value.offset, int) and isinstance(e.value.region, str)
    image = toyclone_image()
    with pytest.raises(rk.ParseError) as e:
        rk.export(mutated(image, 98))
    assert e.value.region.startswith("tc_image")


def test_unknown_format_errors():
    for call in (rk.detect, rk.info, rk.regions, rk.export):
        with pytest.raises(rk.UnknownFormatError) as e:
            call(b"\x00" * 7)
        assert e.value.kind == "unknown_format"
    with pytest.raises(rk.UnknownFormatError):
        rk.detect(toyclone_image()[:100])


def test_every_error_is_a_rigpack_error_and_a_plain_exception():
    with pytest.raises(rk.RigpackError):
        rk.detect(b"")
    with pytest.raises(Exception):
        rk.detect(b"")


def test_the_results_are_independent_copies():
    data = toyclone_image()
    a = rk.export(data)
    b = copy.deepcopy(a)
    a["settings"]["title"] = "changed"
    assert rk.export(data) == b


def test_build_returns_the_rewritten_note_of_a_wrong_load_length_in_both_forms():
    data = toyclone_container()
    doc = rk.export(data, lossless=True)
    doc["container"]["load_len"] = 9999
    want = [{"code": "rewritten", "path": "container.load_len", "from": 9999, "to": 1734}]

    def slim(notes):
        return [{k: n[k] for k in ("code", "path", "from", "to")} for n in notes]

    assert slim(rk.build(doc, data)["notes"]) == want
    bare = rk.build(unredacted(doc))
    assert slim(bare["notes"]) == want
    assert "1234" not in str(bare["notes"])
    clean = rk.export(data, lossless=True)
    assert rk.build(clean, data)["notes"] == []



def test_a_yaml_error_quotes_no_number_or_key():
    mark = "97531864209753186420975318642097531864209"
    for text in (f"radio: x\nn: {mark}\n", f"radio: x\n{mark}: 1\n{mark}: 2\n"):
        with pytest.raises(Exception) as e:
            rk.document_from_yaml(text)
        assert mark not in str(e.value)


MARK = "ZQXMARK"


@pytest.mark.parametrize(
    "edit, place",
    [
        (lambda d: d["channels"][3].update(name=MARK * 2), "channels[3]"),
        (lambda d: d["channels"][2].update(mode=MARK), "channels[2]"),
        (lambda d: d["settings"].update(squelch=MARK), "squelch"),
        (lambda d: d["settings"].update(squelch=97531864209), "squelch"),
        (lambda d: d["settings"].update(lock_code=MARK), "lock_code"),
        (lambda d: d["settings"].update(lock_code=97531864209), "lock_code"),
    ],
)
def test_a_build_refusal_names_the_place_and_never_quotes_the_value(edit, place):
    data = toyclone_image()
    doc = unredacted(rk.export(data, lossless=True))
    edit(doc)
    with pytest.raises(rk.RigpackError) as e:
        rk.build(doc, data, force=True)
    text = f"{e.value} {e.value!r}"
    assert place in text
    assert MARK not in text and "97531864209" not in text
