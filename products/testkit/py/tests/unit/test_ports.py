"""classify_ports and link_settings (ADR 0031 step 2): a result of each and each error kind."""
import pytest

import rigpack_testkit as pkg

PORTS = [
    {"name": "p1", "usb_vendor": "F00D", "usb_product": "beef", "kind": "usb", "extra": 1},
    {"name": "toy-modem1", "description": "A Toy Modem"},
    {"name": "p3"},
]


def test_classify_ports_gives_one_entry_per_port_in_order():
    out = pkg.classify_ports(PORTS)
    assert [e["name"] for e in out] == ["p1", "toy-modem1", "p3"]
    assert [e["class"] for e in out] == ["programming", "excluded", "unclassified"]
    assert [e["offered"] for e in out] == [True, False, False]
    assert [e["packs"] for e in out] == [["toyclone"], ["toypacket"], []]
    for e in out:
        assert set(e) == {"name", "class", "offered", "reason", "packs"}
    assert pkg.classify_ports([]) == []


@pytest.mark.parametrize(
    "bad",
    ["x", {"name": "a"}, [{}], [{"name": ""}], [{"name": "a", "usb_vendor": "12"}], [{"name": "a", "usb_product": 5}], ["a"]],
)
def test_classify_ports_refuses_malformed_input_with_a_request_error(bad):
    with pytest.raises(pkg.RequestError):
        pkg.classify_ports(bad)


def test_link_settings_of_toyclone():
    s = pkg.link_settings("toyclone")
    assert s == {
        "pack": "toyclone",
        "default_baud": 19200,
        "allowed_bauds": [19200, 25000, 12500],
        "data_bits": 8,
        "parity": "even",
        "stop_bits": 1,
        "flow_control": "none",
        "details": {"inter_frame_ms": 10},
    }


def test_link_settings_errors():
    with pytest.raises(pkg.UnsupportedError):
        pkg.link_settings("toypacket")
    with pytest.raises(pkg.RequestError):
        pkg.link_settings("nope")
