"""The `events` list of identify, read, write and restore over the fake GATT peer (ADR 0037): the made-up event
transcripts of `conformance/toypacket/ble/`, and the same runs with the event frames taken out.
"""
import json
from pathlib import Path

import pytest

import rigpack_testkit as rk
from rigpack_testkit import _testkit

fake = _testkit._fake
CORPUS = Path(__file__).resolve().parents[5] / "conformance"
BLE = CORPUS / "toypacket" / "ble"


def scenario(name, tmp_path, quiet=False):
    """The GATT transcripts of a scenario in session order and the events they hold; `quiet` removes the events."""
    paths, events = [], []
    for source in sorted((BLE / name).glob("*-gatt.json")):
        doc = json.loads(source.read_text(encoding="utf-8"))
        listed = doc["driver"]["events"]
        if quiet:
            frames = {e["hex"] for e in listed}
            doc["events"] = [e for e in doc["events"] if e.get("recv") not in frames]
        else:
            events += listed
        target = tmp_path / source.name
        target.write_text(json.dumps(doc), encoding="utf-8")
        paths.append(str(target))
    return paths, events


def folder(tmp_path, name):
    path = tmp_path / name
    path.mkdir()
    return path


@pytest.mark.parametrize("quiet", [False, True])
def test_identify_read_and_write_return_the_events_in_order(tmp_path, quiet):
    gatt, events = scenario("identify_events", folder(tmp_path, "i"), quiet)
    result, _, _ = fake.identify("toypacket", gatt=gatt)
    assert result["events"] == events

    gatt, events = scenario("read_events", folder(tmp_path, "r"), quiet)
    result, _, _ = fake.read("toypacket", "TP1A", out=str(tmp_path / "image"),
                             backup_dir=str(folder(tmp_path, "rb")), gatt=gatt)
    assert result["events"] == events

    gatt, events = scenario("write_events", folder(tmp_path, "w"), quiet)
    result, _, _ = fake.write(str(CORPUS / "toypacket" / "proto" / "radio_edit.tpimg"), radio="toypacket", live=True,
                              backup_dir=str(folder(tmp_path, "wb")), gatt=gatt)
    assert result["kind"] == "written" and result["events"] == events
    assert bool(events) != quiet


@pytest.mark.parametrize("quiet", [False, True])
def test_a_failed_read_raises_with_the_events_collected_before_it(tmp_path, quiet):
    gatt, events = scenario("read_events_failed", folder(tmp_path, "f"), quiet)
    with pytest.raises(rk.DriverError) as failure:
        fake.read("toypacket", "TP1A", out=str(tmp_path / "image"), backup_dir=str(folder(tmp_path, "b")), gatt=gatt)
    assert failure.value.code == "machine-failed"
    assert failure.value.events == events


def test_the_ble_identify_returns_its_events_and_the_usb_identify_none():
    path = BLE / "identify_events" / "01-identify-gatt.json"
    events = json.loads(path.read_text(encoding="utf-8"))["driver"]["events"]
    assert events
    result, _, _ = fake.identify("toypacket", gatt=[str(path)])
    assert result["events"] == events
    result, _, _ = fake.identify("toypacket", packet=[str(CORPUS / "toypacket" / "driver" / "identify" / "01-identify.json")])
    assert result["events"] == []
