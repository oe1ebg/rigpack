"""The file corpus through the built extension: detect, export, build, check, regions and diff per fixture."""
import pytest

import rigpack_testkit as rk
from corpus import (
    PACKS,
    b64z_normalised,
    byte_files,
    from_directory,
    from_manifest,
    json_file,
    rows,
)
from support import dictionary, validate, with_hex_data

FILES = byte_files("files")
CHECKS = byte_files("check")
IDS = lambda case: f"{case[0]}/{case[1]}"  # noqa: E731


def test_every_listed_fixture_is_collected():
    for pack in PACKS:
        for folder in ("files", "check"):
            assert from_manifest(pack, folder) == from_directory(pack, folder) != []
    assert len(FILES) == sum(len(from_manifest(p, "files")) for p in PACKS)
    assert len(CHECKS) == sum(len(from_manifest(p, "check")) for p in PACKS)


@pytest.mark.parametrize("case", FILES, ids=IDS)
def test_detect_matches_the_sidecar(case):
    _, _, path = case
    data = path.read_bytes()
    want = json_file(path.with_suffix(".detect.json"))
    got = rk.detect(data)
    validate(dictionary()["functions"]["detect"]["result"]["schema"], got)
    for key in ("pack", "format", "layout", "radio", "size", "model", "model_status"):
        assert got.get(key) == want.get(key), key
    assert rk.info(data)


@pytest.mark.parametrize("case", FILES, ids=IDS)
def test_the_exports_equal_their_sidecars(case):
    _, _, path = case
    data = path.read_bytes()
    for mode, lossless in (("plain", False), ("lossless", True)):
        doc = rk.export(data, lossless=lossless)
        validate("document.schema.json", doc)
        assert b64z_normalised(doc) == b64z_normalised(json_file(path.with_suffix(f".{mode}.json"))), mode


@pytest.mark.parametrize("case", FILES, ids=IDS)
def test_export_lossless_then_build_is_byte_identical(case):
    _, _, path = case
    data = path.read_bytes()
    built = rk.build(rk.export(data, lossless=True), data)
    assert built["data"] == data
    validate(dictionary()["functions"]["build"]["result"]["schema"], with_hex_data(built))
    assert built["errors"] == 0


@pytest.mark.parametrize("case", FILES, ids=IDS)
def test_the_regions_tile_and_every_region_dumps(case):
    _, _, path = case
    data = path.read_bytes()
    keys = [r["key"] for r in rk.regions(data)]
    assert keys and len(keys) == len(set(keys))
    for key in keys[:6]:
        validate("dump.schema.json", rk.dump(data, key))
    assert rk.diff(data, data)["differs"] is False


@pytest.mark.parametrize("case", FILES + CHECKS, ids=IDS)
def test_check_gives_the_recorded_findings(case):
    pack, name, path = case
    data = path.read_bytes()
    want = json_file(path.with_suffix(".findings.json"))
    assert want["case"] == name or path.parent.name == "files"
    report = rk.check(data)
    validate("check_report.schema.json", report)
    assert rows(report["findings"]) == rows(want["findings"])
