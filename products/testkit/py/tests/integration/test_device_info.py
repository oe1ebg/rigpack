"""The device-info read through the fake radio and the shell's path (schema 0.3.21, P47).

The scenarios are `conformance/toypacket/device_info/`: one session per record, the expected output without and with
`include_private`. Private entries are left out unless asked for; the result validates against the MCP result schema.
"""
import pytest

import rigpack_testkit as rk
from rigpack_testkit import _testkit
from corpus import CORPUS, json_file
from support import validate

fake = _testkit._fake
DEVICE_INFO = CORPUS / "toypacket" / "device_info"
SECRETS = ("SN4711", "Mx Owl")


def sessions(scenario):
    return [str(p) for p in sorted((DEVICE_INFO / scenario).glob("[0-9][0-9]-record.json"))]


def model():
    driver = json_file(DEVICE_INFO / "ok" / "01-record.json")["driver"]
    return rk.detect((CORPUS / driver["image"]).read_bytes())["model"]


def expected():
    return json_file(DEVICE_INFO / "ok" / "expected.json")


def test_device_info_is_exported_and_in_the_stub():
    assert "device_info" in rk.__all__ and callable(rk.device_info)
    assert "device_info" in dir(fake)
    stub = (rk.__file__.rsplit("/", 1)[0] + "/_testkit.pyi")
    assert "def device_info(" in open(stub, encoding="utf-8").read()


def test_private_entries_are_left_out_by_default(tmp_path):
    result, opens, sent = fake.device_info("toypacket", model(), packet=sessions("ok"), data_base=str(tmp_path))
    validate("mcp_results.schema.json#/$defs/radio_device_info", result)
    assert result == expected()["without_private"]
    assert not any(s in str(result) for s in SECRETS)
    assert result["left_out"] == ["info.serial", "info.owner"]
    assert opens == 3 and {p for p, _ in sent} == {"read"}


def test_private_entries_are_returned_marked_with_include_private(tmp_path):
    result, _, _ = fake.device_info(
        "toypacket", model(), include_private=True, packet=sessions("ok"), data_base=str(tmp_path)
    )
    validate("mcp_results.schema.json#/$defs/radio_device_info", result)
    assert result == expected()["with_private"]
    assert [e["name"] for e in result["entries"] if e["private"]] == ["info.serial", "info.owner"]
    assert result["left_out"] == []


def test_a_short_answer_is_an_error_naming_the_entry(tmp_path):
    want = json_file(DEVICE_INFO / "short_answer" / "expected.json")["error_contains"]
    with pytest.raises(rk.RigpackError) as e:
        fake.device_info("toypacket", model(), packet=sessions("short_answer"), data_base=str(tmp_path))
    assert want in str(e.value)


def test_a_pack_without_a_list_and_a_record_with_a_private_entry_are_refused(tmp_path):
    with pytest.raises(rk.RigpackError) as e:
        fake.device_info("toyclone", "TC1A", port="p", data_base=str(tmp_path))
    assert e.value.opens == 0 and e.value.sent == []
    with pytest.raises(rk.RigpackError) as e:
        fake.read_record("toypacket", model(), 1, 4, packet=sessions("ok")[:1], data_base=str(tmp_path))
    assert e.value.opens == 0 and e.value.sent == []
    assert "device-info" in str(e.value)
