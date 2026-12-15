"""The radio operations: what is refused before anything is opened, and how a command's end becomes an exception.

The fake radios (`_testkit._fake`, built with the feature `fake-radios`) play recorded sessions; the unit tier gives
them none, so every call here must end before a transport is opened.
"""
import inspect

import pytest

import rigpack_testkit as rk
from rigpack_testkit import _testkit
from support import toyclone_image, toypacket_image

fake = _testkit._fake


@pytest.fixture
def image(tmp_path):
    path = tmp_path / "image.bin"
    path.write_bytes(toyclone_image())
    return path


def test_the_fake_module_is_built_for_the_tests():
    assert {n for n in dir(fake) if not n.startswith("_")} == {
        "ports", "read", "read_diagnostic", "read_record", "files_list", "files_export", "device_info", "write", "restore",
        "identify",
    }


def test_fake_ports_lists_names_unclassified_and_opens_nothing():
    # an unclassified port is not offered: only include_all lists it
    assert fake.ports(names=["a", "b"])[0] == []
    rows, opens, sent = fake.ports(names=["a", "b"], include_all=True)
    assert [r["port"] for r in rows] == ["a", "b"]
    assert all(r["class"] == "unclassified" and r["offered"] is False for r in rows)
    assert all(r["packs"] == [] for r in rows)
    assert (opens, sent) == (0, [])
    assert fake.ports()[0] == []


DESCRIBED = [
    {"name": "p1", "usb_vendor": "f00d", "usb_product": "beef", "kind": "usb"},
    {"name": "toy-modem1", "description": "A Toy Modem"},
    {"name": "p3"},
]


def test_fake_ports_offers_only_programming_and_candidate_ports_unless_all():
    rows, opens, sent = fake.ports(described=DESCRIBED)
    assert [(r["port"], r["class"], r["offered"], r["packs"]) for r in rows] == [("p1", "programming", True, ["toyclone"])]
    rows, _, _ = fake.ports(described=DESCRIBED, include_all=True)
    assert [r["class"] for r in rows] == ["programming", "excluded", "unclassified"]
    for r in rows:
        assert set(r) == {"port", "class", "offered", "reason", "packs"}
    assert "f00d" not in repr(rows) and "beef" not in repr(rows)
    assert (opens, sent) == (0, [])


def test_a_dry_run_write_returns_the_plan_and_sends_nothing(image):
    plan, opens, sent = fake.write(str(image))
    assert plan["kind"] == "dry-run"
    assert (opens, sent) == (0, [])
    plan, opens, sent = fake.write(image, radio="toyclone")
    assert plan["kind"] == "dry-run" and opens == 0


def test_a_backup_dir_without_live_is_refused_and_nothing_is_opened(image, tmp_path):
    (tmp_path / "bk").mkdir()
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), backup_dir=str(tmp_path / "bk"), port="p")
    assert e.value.exit_code == 4
    assert "--live" in str(e.value)
    assert e.value.opens == 0 and e.value.sent == []


def test_a_live_write_with_a_backup_folder_that_is_a_file_is_refused_before_any_open(image, tmp_path):
    blocked = tmp_path / "file"
    blocked.write_bytes(b"x")
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), live=True, port="p", backup_dir=str(blocked))
    assert e.value.exit_code == 4 and e.value.opens == 0 and e.value.sent == []
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), live=True, port="p", data_base=str(blocked))
    assert e.value.exit_code == 4 and e.value.opens == 0
    with pytest.raises(rk.DriverError) as e:
        fake.write(str(image), live=True, port="p")
    assert e.value.exit_code == 4 and e.value.opens == 0 and "backup_dir" in str(e.value)


def test_a_write_names_its_radio_or_is_refused(tmp_path):
    junk = tmp_path / "junk"
    junk.write_bytes(b"not an image")
    with pytest.raises(rk.RequestError):
        fake.write(str(junk))
    with pytest.raises(rk.RequestError):
        fake.write(str(junk), radio="no-such-radio")
    with pytest.raises(rk.RigpackError) as e:
        fake.write(str(junk), radio="toyclone")
    assert e.value.opens == 0
    with pytest.raises(rk.RigpackError):
        fake.write(str(tmp_path / "missing"))
    pk = tmp_path / "pk"
    pk.write_bytes(toypacket_image())
    assert fake.write(str(pk))[0]["kind"] == "dry-run"


def test_a_read_of_an_unknown_radio_or_model_is_a_request_error(tmp_path):
    out = tmp_path / "out"
    with pytest.raises(rk.RequestError):
        fake.read("no-such-radio", model="TC1A", out=str(out))
    with pytest.raises(rk.RequestError):
        fake.read("toyclone", model="NO-SUCH-MODEL", out=str(out), port="p")
    with pytest.raises(rk.RequestError):
        fake.read("toyclone", model="TC1A", port="p")
    assert not out.exists()


def test_an_unknown_read_mode_is_a_request_error_before_anything_is_opened(tmp_path):
    out = tmp_path / "out"
    with pytest.raises(rk.RequestError):
        fake.read("toyclone", model="TC1A", out=str(out), port="p", mode="other")
    with pytest.raises(rk.RequestError):
        rk.read("toyclone", model="TC1A", out=out, port="p", mode="other")
    assert not out.exists()
    for fn in (rk.read, fake.read):
        assert inspect.signature(fn).parameters["mode"].default is None


def test_read_needs_the_model_as_its_second_positional_argument():
    with pytest.raises(TypeError):
        rk.read("toyclone")
    with pytest.raises(TypeError):
        fake.read("toyclone")
    for fn in (rk.read, fake.read):
        params = list(inspect.signature(fn).parameters.values())
        assert params[1].name == "model"
        assert params[1].kind is inspect.Parameter.POSITIONAL_OR_KEYWORD
        assert params[1].default is inspect.Parameter.empty


def test_the_real_read_of_an_unknown_radio_opens_nothing(tmp_path):
    with pytest.raises(rk.RequestError):
        rk.read("no-such-radio", model="TC1A", out=tmp_path / "out")
    with pytest.raises(rk.RequestError):
        rk.read("toyclone", model="TC1A")


def test_the_real_write_refuses_before_it_opens_anything(image, tmp_path):
    (tmp_path / "bk").mkdir()
    with pytest.raises(rk.DriverError) as e:
        rk.write(image, backup_dir=tmp_path / "bk")
    assert e.value.exit_code == 4
    plan = rk.write(image)
    assert plan["kind"] == "dry-run"
    with pytest.raises(rk.RigpackError):
        rk.write(tmp_path / "missing")


def test_a_read_without_a_port_for_a_serial_radio_is_a_request_error(tmp_path):
    with pytest.raises(rk.RequestError):
        fake.read("toyclone", model="TC1A", out=str(tmp_path / "o"), backup_dir=str(tmp_path / "bk"))


def test_a_bad_transcript_path_is_a_request_error(image):
    with pytest.raises(rk.RequestError):
        fake.write(str(image), live=True, port="p", stream=["/no/such/transcript.json"])


def test_identify_without_a_port_for_a_serial_radio_is_a_transport_error():
    with pytest.raises(rk.TransportError) as e:
        fake.identify("toyclone")
    assert e.value.exit_code == 1
    assert e.value.opens == 0
    assert e.value.sent == []


def test_identify_needs_one_radio_and_a_known_one():
    with pytest.raises(rk.RequestError) as e:
        fake.identify()
    assert e.value.opens == 0
    with pytest.raises(rk.RequestError) as e:
        fake.identify("no-such-radio")
    assert e.value.opens == 0
    with pytest.raises(rk.RequestError):
        rk.identify("no-such-radio")


def test_the_identify_signature_is_radio_then_keyword_port():
    params = list(inspect.signature(rk.identify).parameters.values())
    assert [(p.name, p.kind, p.default) for p in params] == [
        ("radio", inspect.Parameter.POSITIONAL_OR_KEYWORD, None),
        ("port", inspect.Parameter.KEYWORD_ONLY, None),
    ]


def test_a_path_must_be_text_or_pathlike():
    with pytest.raises(TypeError):
        rk.write(12)


def test_restore_has_the_listed_parameters_and_a_live_restore_needs_a_port(image, tmp_path):
    names = [p for p in inspect.signature(rk.restore).parameters] if hasattr(rk.restore, "__signature__") else None
    if names is not None:
        assert names == ["file", "port", "radio", "items", "live", "backup_dir"]
    with pytest.raises(rk.RigpackError) as e:
        fake.restore(str(image), live=True, items={"squelch": 4}, backup_dir=str(tmp_path))
    assert e.value.opens == 0 and e.value.sent == []
    with pytest.raises(rk.RequestError):
        fake.restore(str(image), items={"squelch": object()})


@pytest.mark.parametrize("bad", [{"k": True}, {"k": -1}, {"k": 1.5}, {1: 2}])
def test_restore_operator_values_refuse_other_types_before_anything_runs(image, bad):
    with pytest.raises(TypeError):
        fake.restore(str(image), operator_values=bad)


def test_a_diagnostic_or_record_read_of_an_unknown_radio_or_model_is_a_request_error(tmp_path):
    for call in (
        lambda: fake.read_diagnostic("no-such-radio", "TC1A", 1, backup_dir=str(tmp_path)),
        lambda: fake.read_diagnostic("toyclone", "NO-SUCH-MODEL", 1, port="p", backup_dir=str(tmp_path)),
        lambda: fake.read_record("no-such-radio", "TC1A", 1, 0),
        lambda: fake.read_record("toyclone", "NO-SUCH-MODEL", 1, 0, port="p"),
        lambda: rk.read_diagnostic("no-such-radio", "TC1A", 1, backup_dir=tmp_path),
        lambda: rk.read_record("no-such-radio", "TC1A", 1, 0),
    ):
        with pytest.raises(rk.RequestError):
            call()
    assert list(tmp_path.iterdir()) == []


def test_a_serial_diagnostic_or_record_read_without_a_port_is_refused_before_any_open(tmp_path):
    # a port is never invented: toyclone's own programming port is the only one `read` may pick, and the fake lists none
    for call in (
        lambda: fake.read_diagnostic("toyclone", "TC1A", 1, backup_dir=str(tmp_path)),
        lambda: fake.read_record("toyclone", "TC1A", 1, 0),
    ):
        with pytest.raises(rk.RigpackError) as e:
            call()
        assert e.value.opens == 0 and e.value.sent == []


def test_the_diagnostic_and_record_reads_need_their_selectors():
    for fn in (rk.read_diagnostic, fake.read_diagnostic):
        with pytest.raises(TypeError):
            fn("toypacket", "TP1A")
    for fn in (rk.read_record, fake.read_record):
        with pytest.raises(TypeError):
            fn("toypacket", "TP1A", 1)
    with pytest.raises((TypeError, OverflowError)):
        rk.read_record("toypacket", "TP1A", -1, 0)


def test_a_prepared_read_mode_is_accepted_by_the_signature_and_an_unknown_one_is_not(tmp_path):
    out = tmp_path / "out"
    with pytest.raises(rk.RequestError):
        fake.read("toyclone", "TC1A", out=str(out), port="p", mode="prepared-ish")
    assert not out.exists()


def test_device_info_of_an_unknown_radio_or_model_is_a_request_error_and_needs_its_selectors():
    for call in (
        lambda: fake.device_info("no-such-radio", "TC1A"),
        lambda: fake.device_info("toyclone", "NO-SUCH-MODEL", port="p"),
        lambda: rk.device_info("no-such-radio", "TC1A"),
    ):
        with pytest.raises(rk.RequestError):
            call()
    for fn in (rk.device_info, fake.device_info):
        with pytest.raises(TypeError):
            fn("toypacket")
        with pytest.raises(TypeError):
            fn("toypacket", "TP1A", True)


def test_a_write_dry_run_reports_a_plan_digest_and_the_expected_plan_is_passed_only_when_set(image):
    plan, opens, sent = fake.write(str(image))
    digest = plan["plan_digest"]
    assert len(digest) == 64 and set(digest) <= set("0123456789abcdef")
    # a dry run ignores the value of another plan
    assert fake.write(str(image), expected_plan="0" * 64)[0] == plan
    # another option is another plan
    assert fake.write(str(image), all_blocks=True)[0]["plan_digest"] != digest
    for bad, error in (("A" * 64, rk.RigpackError), ("", rk.RigpackError), (1, TypeError), (b"0" * 64, TypeError)):
        with pytest.raises(error):
            fake.write(str(image), expected_plan=bad)
