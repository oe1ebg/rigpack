"""The port cases of the corpus (`<pack>/ports/<case>.json`, ADR 0031 step 2) through the wheel: the same calls and
expected results or error kinds that the Rust runner replays through the link module."""
import pytest

import rigpack_testkit as rk
from corpus import CORPUS, PACKS, json_file, port_cases, port_cases_in_manifest

CASES = port_cases()
FUNCTIONS = {"classify_ports", "link_settings"}


def load(pack, name):
    return json_file(CORPUS / pack / "ports" / (name + ".json"))


def call(case):
    c = case["call"]
    return getattr(rk, c["fn"])(*c["args"])


def test_the_cases_listed_in_the_manifest_are_the_cases_of_the_directories_and_cover_both_functions():
    assert CASES == port_cases_in_manifest() != []
    assert {p for p, _ in CASES} == set(PACKS)
    cases = [load(*c) for c in CASES]
    assert {c["call"]["fn"] for c in cases} == FUNCTIONS
    covers = {t for c in cases for t in c["covers"]}
    for tag in ("class-programming", "class-excluded", "offered", "first-pack-wins", "unclassified", "request-error",
                "link-settings", "unsupported", "unknown-pack"):
        assert tag in covers, tag


@pytest.mark.parametrize("pack,name", CASES)
def test_a_port_case_gives_the_recorded_outcome(pack, name):
    case = load(pack, name)
    assert set(case["kit"]) <= set(PACKS)
    expect = case["expect"]
    if expect["kind"] == "error":
        with pytest.raises(rk.RigpackError) as e:
            call(case)
        assert e.value.kind == expect["error"]
    else:
        assert call(case) == expect["result"]
