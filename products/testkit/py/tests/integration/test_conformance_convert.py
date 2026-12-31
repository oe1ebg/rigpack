"""The convert cases of the corpus (`<pack>/convert/<case>/`) through the built extension."""
import pytest

import rigpack_testkit as rk
from corpus import CORPUS, PACKS, convert_cases, convert_cases_in_manifest, json_file
from support import validate, without_data

CASES = convert_cases()

# the one error kind of each refused case: a rule parameter or a pack option is a request error, a document that
# the pack refuses is a document error
REFUSED_KIND = {
    "image_scaled_param_missing": rk.RequestError,
    "image_scaled_param_out_of_range": rk.RequestError,
    "numbered_region_a_refused": rk.DocumentError,
    "numbered_unknown_region_refused": rk.RequestError,
}


def test_every_listed_case_is_collected():
    assert CASES == convert_cases_in_manifest() != []
    assert {p for p, _ in CASES} <= set(PACKS)


@pytest.mark.parametrize("case", CASES, ids=lambda c: f"{c[0]}/{c[1]}")
def test_the_converted_file_and_its_notes_are_as_recorded(case):
    pack, name = case
    folder = CORPUS / pack / "convert" / name
    spec = json_file(folder / "case.json")
    assert spec["op"] == "convert"
    source = (folder / spec["source"]).read_bytes()
    base = spec["base"]
    if "defaults" in base:
        extra = {"model": base["defaults"]["model"], "params": base["defaults"].get("params")}
    else:
        extra = {"template": (folder / base["template"]).read_bytes(), "params": base.get("params")}
    if "options" in spec:
        extra["options"] = spec["options"]
    if "rule" in spec:
        extra["rule"] = spec["rule"]
    if "refused" in spec:
        kind = REFUSED_KIND[name]
        with pytest.raises(kind) as refusal:
            rk.convert(source, spec["target_pack"], spec["target_format"], force=True, **extra)
        assert type(refusal.value) is kind
        assert all(word in str(refusal.value) for word in spec["refused"])
        return
    got = rk.convert(source, spec["target_pack"], spec["target_format"], force=True, **extra)
    assert got["data"] == (folder / spec["expect"]).read_bytes()
    assert got["notes"] == json_file(folder / spec["notes"])
    validate("convert.schema.json", without_data(got))
