"""Pack options of `export` and `build` (ADR 0047), over a file made in memory."""
import pytest

import rigpack_testkit as rk
from support import toyclone_image


def test_region_b_adds_tx_hz_and_build_checks_it():
    data = toyclone_image()
    plain = rk.export(data, lossless=True)
    assert rk.export(data, lossless=True, options={"region": "a"}) == plain
    shifted = rk.export(data, lossless=True, options={"region": "b"})
    for channel in shifted["channels"]:
        assert channel.pop("tx_hz") == channel["rx_hz"] + 600_000
    assert shifted == plain
    shifted = rk.export(data, lossless=True, options={"region": "b"})
    built = rk.build(shifted, template=data, options={"region": "b"}, force=True)
    assert built["data"] == data
    with pytest.raises(rk.RigpackError, match="tx_hz"):
        rk.build(shifted, template=data)


@pytest.mark.parametrize("options,named", [({"colour": "red"}, "colour"), ({"region": "c"}, "a, b")])
def test_an_unknown_option_and_a_refused_value_are_request_errors(options, named):
    with pytest.raises(rk.RequestError, match=named):
        rk.export(toyclone_image(), options=options)


def test_a_value_that_is_no_string_is_a_type_error():
    with pytest.raises(TypeError):
        rk.export(toyclone_image(), options={"region": 2})
