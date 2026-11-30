"""The capture_export fixtures of the corpus (`toyclone/capture_export/`, P50) through the wheel: the export equals the
generator's pcapng, the import its transcript, and the cut-off log reads up to its last complete event."""
import pytest

import rigpack_testkit as rk
from corpus import CORPUS, json_file

pytestmark = pytest.mark.integration

DIR = CORPUS / "toyclone" / "capture_export"


def test_the_export_equals_the_generators_pcapng():
    assert rk.capture_export((DIR / "session.transcript.json").read_bytes()) == (DIR / "session.pcapng").read_bytes()


def test_the_import_equals_the_generators_transcript():
    out = rk.capture_import((DIR / "session.pcapng").read_bytes())
    assert out["transcript"] == json_file(DIR / "session.transcript.json")
    assert (out["cut_off"], out["cut_offset"]) == (False, None)


def test_the_cut_off_log_gives_the_generators_offset_and_events():
    want = json_file(DIR / "expected.json")
    out = rk.capture_import((DIR / "session.cut.pcapng").read_bytes())
    assert out["cut_off"] is True and out["cut_offset"] == want["cut_offset"]
    assert len(out["transcript"]["events"]) == want["complete_events_of_cut"]
