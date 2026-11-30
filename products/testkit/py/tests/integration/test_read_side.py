"""The side reads and the prepared read mode through the fake radios and the shell's path (`_testkit._fake`).

The cases are the diagnostic, record and prepared scenarios of the corpus (schema 0.3.20, P40, P41, P46). A diagnostic read
saves its blob in the named backup folder; a record read saves nothing; the results validate against `machine_results`.
"""
import json

import pytest

import rigpack_testkit as rk
from rigpack_testkit import _testkit
from corpus import CORPUS, json_file
from support import validate

fake = _testkit._fake
PACKET = CORPUS / "toypacket"
DIAGNOSTIC = sorted(p.name for p in (PACKET / "diagnostic").iterdir() if p.is_dir())
RECORD = sorted(p.name for p in (PACKET / "record").iterdir() if p.is_dir())
PREPARED = sorted(p.stem for p in (CORPUS / "toyclone" / "prepared").glob("*.json"))


def transcripts(kind, scenario):
    return [str(p) for p in sorted((PACKET / kind / scenario).glob("*.json"))]


def meta(kind, scenario):
    return json_file(PACKET / kind / scenario / f"01-{kind}.json")["driver"]


def model_of(driver):
    return rk.detect((CORPUS / driver["image"]).read_bytes())["model"]


def test_the_fake_export_set_is_the_old_set_plus_the_side_reads_and_device_info():
    old = {"ports", "read", "write", "restore", "identify"}
    assert {n for n in dir(fake) if not n.startswith("_")} == old | {"read_diagnostic", "read_record", "device_info"}


def test_every_side_read_scenario_is_collected():
    assert DIAGNOSTIC == ["region_1", "region_2", "size_over_max", "size_zero", "undeclared_region"]
    assert RECORD == ["record_1_0", "record_2_1", "undeclared_id", "undeclared_sub"]


@pytest.mark.parametrize("scenario", [s for s in DIAGNOSTIC if meta("diagnostic", s)["expect"] == "ok"])
def test_a_diagnostic_read_saves_the_blob_in_the_named_folder(scenario, tmp_path):
    d = meta("diagnostic", scenario)
    backup = tmp_path / "bk"
    backup.mkdir()
    result, opens, sent = fake.read_diagnostic(
        "toypacket", model_of(d), d["region"], backup_dir=str(backup), packet=transcripts("diagnostic", scenario)
    )
    validate("machine_results.schema.json#/$defs/diagnostic", result)
    assert result["kind"] == "diagnostic" and result["region"] == d["region"]
    blob = (PACKET / "diagnostic" / f"{scenario}.bin").read_bytes()
    assert result["bytes"] == len(blob)
    saved = sorted(backup.iterdir())
    assert saved and any(p.read_bytes() == blob for p in saved)
    assert opens >= 1 and sent and {p for p, _ in sent} == {"read"}


@pytest.mark.parametrize("scenario", [s for s in DIAGNOSTIC if meta("diagnostic", s)["expect"] != "ok"])
def test_a_refused_or_failed_diagnostic_read_raises_and_saves_nothing(scenario, tmp_path):
    d = meta("diagnostic", scenario)
    with pytest.raises(rk.DriverError) as e:
        fake.read_diagnostic(
            "toypacket", model_of(d), d["region"], backup_dir=str(tmp_path), packet=transcripts("diagnostic", scenario)
        )
    assert e.value.code == d["expect"]
    if d["expect"] == "read-not-declared":
        assert e.value.opens == 0 and e.value.sent == []
    assert list(tmp_path.iterdir()) == []


def test_a_diagnostic_read_into_a_folder_that_is_a_file_is_refused_and_opens_nothing(tmp_path):
    d = meta("diagnostic", "region_1")
    blocked = tmp_path / "file"
    blocked.write_bytes(b"x")
    with pytest.raises(rk.RigpackError) as e:
        fake.read_diagnostic(
            "toypacket", model_of(d), d["region"], backup_dir=str(blocked), packet=transcripts("diagnostic", "region_1")
        )
    assert e.value.opens == 0 and e.value.sent == []
    assert blocked.read_bytes() == b"x"


@pytest.mark.parametrize("scenario", [s for s in RECORD if meta("record", s)["expect"] == "ok"])
def test_a_record_read_returns_the_record_and_saves_nothing(scenario, tmp_path):
    d = meta("record", scenario)
    result, opens, sent = fake.read_record(
        "toypacket", model_of(d), d["id"], d["sub"], packet=transcripts("record", scenario), data_base=str(tmp_path)
    )
    validate("machine_results.schema.json#/$defs/record", result)
    assert (result["kind"], result["id"], result["sub"]) == ("record", d["id"], d["sub"])
    assert result["hex"] == d["record"]
    assert opens >= 1 and sent and {p for p, _ in sent} == {"read"}
    assert list(tmp_path.iterdir()) == []


@pytest.mark.parametrize("scenario", [s for s in RECORD if meta("record", s)["expect"] != "ok"])
def test_an_undeclared_record_is_refused_before_anything_is_opened(scenario):
    d = meta("record", scenario)
    with pytest.raises(rk.DriverError) as e:
        fake.read_record("toypacket", model_of(d), d["id"], d["sub"], packet=transcripts("record", scenario))
    assert e.value.code == d["expect"] == "read-not-declared"
    assert e.value.opens == 0 and e.value.sent == []


@pytest.mark.parametrize("scenario", PREPARED)
def test_a_prepared_read_ends_as_the_scenario_records(scenario, tmp_path):
    path = CORPUS / "toyclone" / "prepared" / f"{scenario}.json"
    p = json.loads(path.read_text(encoding="utf-8"))["prepared"]
    model = rk.detect((CORPUS / p["image"]).read_bytes())["model"]
    out = tmp_path / "image"
    args = dict(model=model, out=str(out), backup_dir=str(tmp_path / "bk"), port="fake-port", mode="prepared",
                stream=[str(path)])
    if p["expect"] == "ok":
        result, opens, sent = fake.read("toyclone", **args)
        validate("machine_results.schema.json#/$defs/read", result)
        assert result["kind"] == "read" and out.exists()
        assert {pth for pth, _ in sent} == {"read"}
        return
    with pytest.raises(rk.DriverError) as e:
        fake.read("toyclone", **args)
    assert e.value.code == p["expect"]
    assert not out.exists()
