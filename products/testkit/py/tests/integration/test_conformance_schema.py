"""The generated document schemas (ADR 0033 WP6) through the wheel: the plain and the lossless export of every fixture
validates, every invalid case of `<pack>/schema/` is refused with exactly its violations, and the jsonschema library
(draft 2020-12) agrees on the valid or refused outcome at the same paths."""
import json

import pytest
from jsonschema import Draft202012Validator

import rigpack_testkit as rk
from corpus import CORPUS, PACKS, byte_files, json_file

FILES = [(p, n, path) for p, n, path in byte_files("files")]
CASES = sorted((pack, f.stem) for pack in PACKS for f in (CORPUS / pack / "schema").glob("*.json"))


def pointer(parts):
    return "".join("/" + str(p).replace("~", "~0").replace("/", "~1") for p in parts)


def library_paths(schema, doc):
    """The paths at which the jsonschema library refuses `doc`."""
    return sorted({pointer(e.absolute_path) for e in Draft202012Validator(schema).iter_errors(doc)})


def our_paths(result):
    """Our violations at the paths the library uses: it names the object, not the property, of a refused property."""
    out = set()
    for v in result["violations"]:
        path = v["path"]
        if v["keyword"] == "additionalProperties":
            path = path.rsplit("/", 1)[0]
        out.add(path)
    return sorted(out)


@pytest.mark.parametrize("pack,name,path", FILES)
@pytest.mark.parametrize("lossless", [False, True])
def test_every_fixture_export_validates_in_both_implementations(pack, name, path, lossless):
    doc = rk.export(path.read_bytes(), lossless=lossless)
    r = rk.validate_document(doc, lossless=lossless)
    assert r["valid"] is True, (name, r["violations"])
    schema = rk.document_schema(doc["source"]["format"], lossless=lossless, pack=doc["pack"], layout=doc["layout"])
    assert library_paths(schema, doc) == []


@pytest.mark.parametrize("pack,name", CASES)
def test_every_invalid_case_is_refused_with_exactly_its_violations(pack, name):
    case = json_file(CORPUS / pack / "schema" / (name + ".json"))
    r = rk.validate_document(case["document"], lossless=case["lossless"], format=case["format"])
    assert sorted((v["path"], v["keyword"]) for v in r["violations"]) == sorted(
        (v["path"], v["keyword"]) for v in case["violations"]
    )
    if case["mutated"]:
        assert case["mutated"] not in json.dumps(r)
    schema = rk.document_schema(case["format"], lossless=case["lossless"], pack=pack, layout=case["document"]["layout"])
    assert library_paths(schema, case["document"]) == our_paths(r)


def test_there_are_cases_for_every_pack():
    assert {p for p, _ in CASES} == set(PACKS)
    assert len(CASES) >= 16
