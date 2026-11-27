"""The lookup cases of the corpus (`<pack>/lookup/<case>.json`, ADR 0031) through the wheel: the same calls and expected
results or error kinds that the Rust runner replays through the lookup module."""
import pytest

import rigpack_testkit as rk
from corpus import CORPUS, PACKS, json_file, lookup_cases, lookup_cases_in_manifest

CASES = lookup_cases()
FUNCTIONS = {"dict_lookup", "dict_search", "spec_version", "command_describe"}


def load(pack, name):
    return json_file(CORPUS / pack / "lookup" / (name + ".json"))


def call(case):
    c = case["call"]
    fn = getattr(rk, c["fn"])
    result = fn(*c["args"], **c["options"])
    if c["fn"] == "spec_version":
        # the list of packs is reduced to the pack of the case
        result = dict(result, packs=[p for p in result["packs"] if p["id"] == case["pack"]])
    return result


def test_the_cases_listed_in_the_manifest_are_the_cases_of_the_directories_and_cover_every_function():
    assert CASES == lookup_cases_in_manifest() != []
    assert {p for p, _ in CASES} == set(PACKS)
    cases = [load(*c) for c in CASES]
    assert {c["call"]["fn"] for c in cases} == FUNCTIONS
    covers = {t for c in cases for t in c["covers"]}
    for tag in ("lookup-hit", "lookup-miss", "search-words", "limit-clamp", "pack-filter", "unknown-pack",
                "spec-version", "describe-key", "describe-admitted", "describe-denied", "unknown-key"):
        assert tag in covers, tag


@pytest.mark.parametrize("pack,name", CASES)
def test_a_lookup_case_gives_the_recorded_outcome(pack, name):
    case = load(pack, name)
    assert case["pack"] == pack
    expect = case["expect"]
    if expect["kind"] == "error":
        with pytest.raises(rk.RigpackError) as e:
            call(case)
        assert e.value.kind == expect["error"]
    else:
        assert call(case) == expect["result"]
