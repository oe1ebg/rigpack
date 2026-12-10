"""The per-run secret of `read` and `write` in Python (ADR 0040 WP-A4, capability row P63).

The locked toy image is `conformance/toypacket/unlock/radio_locked.tpimg`; the secret is made up (two to four ASCII
characters). A write dry run over the fakes checks the secret before anything opens. The secret is a keyword argument
of one call: it never goes into the command line and appears in no result, error or event.
"""
import pytest

import rigpack_testkit as rk
from rigpack_testkit import _testkit
from corpus import CORPUS

fake = _testkit._fake
LOCKED = str(CORPUS / "toypacket" / "unlock" / "radio_locked.tpimg")
VALID = "q7z9"
HEX = VALID.encode().hex()


def test_a_dry_run_without_a_secret_ends_with_secret_missing_and_opens_nothing():
    with pytest.raises(rk.DriverError) as e:
        fake.write(LOCKED)
    assert e.value.code == "secret-missing"
    assert e.value.opens == 0 and e.value.sent == []


def test_a_secret_or_the_name_of_a_variable_gives_the_run_its_secret(monkeypatch):
    plan, opens, sent = fake.write(LOCKED, secret=VALID)
    assert plan["kind"] == "dry-run" and (opens, sent) == (0, [])
    monkeypatch.setenv("RIGPACK_TEST_RUN_SECRET", VALID)
    plan, opens, sent = fake.write(LOCKED, secret_env="RIGPACK_TEST_RUN_SECRET")
    assert plan["kind"] == "dry-run" and (opens, sent) == (0, [])


def test_a_secret_of_the_wrong_length_ends_with_secret_invalid(monkeypatch):
    for secret in ("q", VALID + "x"):
        with pytest.raises(rk.DriverError) as e:
            fake.write(LOCKED, secret=secret)
        assert e.value.code == "secret-invalid"
        assert secret not in str(e.value)
    monkeypatch.setenv("RIGPACK_TEST_RUN_SECRET", "q")
    with pytest.raises(rk.DriverError) as e:
        fake.write(LOCKED, secret_env="RIGPACK_TEST_RUN_SECRET")
    assert e.value.code == "secret-invalid"


def test_a_later_call_has_no_secret_unless_it_gives_one_again():
    assert fake.write(LOCKED, secret=VALID)[0]["kind"] == "dry-run"
    with pytest.raises(rk.DriverError) as e:
        fake.write(LOCKED)
    assert e.value.code == "secret-missing"


@pytest.mark.parametrize("bad", [1, b"ab", ["ab"], True])
def test_a_secret_that_is_not_a_str_is_a_request_error_and_nothing_opens(bad):
    with pytest.raises(rk.RequestError):
        fake.write(LOCKED, secret=bad)
    with pytest.raises(rk.RequestError):
        fake.write(LOCKED, secret_env=bad)
    with pytest.raises(rk.RequestError):
        fake.read("toypacket", "TP1A", secret=bad)


def test_both_a_secret_and_a_variable_name_are_a_request_error():
    with pytest.raises(rk.RequestError) as e:
        fake.write(LOCKED, secret=VALID, secret_env="X")
    assert VALID not in str(e.value)


def test_an_unset_variable_is_a_request_error_naming_it():
    with pytest.raises(rk.RequestError) as e:
        fake.write(LOCKED, secret_env="RIGPACK_TEST_NO_SUCH_VARIABLE")
    assert "RIGPACK_TEST_NO_SUCH_VARIABLE" in str(e.value)


def test_the_secret_is_in_no_result_error_or_event():
    plan, _, _ = fake.write(LOCKED, secret=VALID)
    assert VALID not in repr(plan) and HEX not in repr(plan).lower()
    with pytest.raises(rk.DriverError) as e:
        fake.write(LOCKED, secret=VALID + "x")
    seen = repr(e.value) + str(e.value) + repr(getattr(e.value, "events", []))
    assert VALID not in seen and HEX not in seen.lower()


def test_the_public_functions_take_the_two_arguments_for_read_and_write_only():
    import inspect

    for fn in (rk.read, rk.write):
        assert {"secret", "secret_env"} <= set(inspect.signature(fn).parameters)
    for fn in (rk.restore, rk.identify, rk.read_diagnostic, rk.read_record, rk.device_info, rk.ports):
        assert not {"secret", "secret_env"} & set(inspect.signature(fn).parameters)
