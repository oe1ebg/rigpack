"""Pack options of `export` and `build` (ADR 0047), over a conformance fixture."""
import pytest

import rigpack_testkit as rk
from support import ROOT

FIXTURE = ROOT / "conformance" / "toyclone" / "files" / "banner_a.tcb"


def test_a_region_b_lossless_export_builds_the_fixture_with_region_b_only():
    data = FIXTURE.read_bytes()
    region_b = {"region": "b"}
    document = rk.export(data, lossless=True, options=region_b)
    assert all(c["tx_hz"] == c["rx_hz"] + 600_000 for c in document["channels"])
    assert rk.build(document, template=data, options=region_b, force=True)["data"] == data
    with pytest.raises(rk.RigpackError, match="tx_hz"):
        rk.build(document, template=data)
