"""capture_export and capture_import (P50): a recorded session to pcapng and back, the cut-off report and the errors."""
import json

import pytest

import rigpack_testkit as pkg

TEXT = b"0 send 54433f0d0a path=read entry=ident\n5 recv 54434f4b\n9 timeout\n"


def test_a_capture_text_goes_to_pcapng_and_back():
    data = pkg.capture_export(TEXT)
    assert isinstance(data, bytes) and data[:4] == bytes.fromhex("0a0d0d0a")
    out = pkg.capture_import(data)
    assert set(out) == {"transcript", "cut_off", "cut_offset"}
    assert out["cut_off"] is False and out["cut_offset"] is None
    events = out["transcript"]["events"]
    assert len(events) == 3
    assert events[0] == {"send": "54433f0d0a"}
    assert events[1] == {"at": 5, "recv": "54434f4b"}
    assert events[2] == {"tick": 9}


def test_a_transcript_round_trips_equal():
    t = pkg.capture_import(pkg.capture_export(TEXT))["transcript"]
    again = pkg.capture_import(pkg.capture_export(json.dumps(t).encode("utf-8")))["transcript"]
    assert again == t


def test_a_cut_log_reads_up_to_the_last_complete_block():
    data = pkg.capture_export(TEXT)
    out = pkg.capture_import(data[:-3])
    assert out["cut_off"] is True
    assert len(out["transcript"]["events"]) == 2
    assert 0 < out["cut_offset"] < len(data) - 3
    assert pkg.capture_import(bytearray(data[:0]))["cut_offset"] == 0


def test_a_malformed_file_raises_with_the_offset():
    data = bytearray(pkg.capture_export(TEXT))
    data[8] = 0
    with pytest.raises(pkg.RigpackError) as e:
        pkg.capture_import(bytes(data))
    assert "byte 0" in str(e.value) and e.value.offset == 0


def test_something_that_is_no_capture_is_refused():
    with pytest.raises(pkg.RigpackError):
        pkg.capture_export(b"hello\n")
    with pytest.raises(pkg.RigpackError):
        pkg.capture_import(b"hello\n")


@pytest.mark.parametrize(
    "text",
    [
        b"# c\n\nZQXMARK\n",
        b"5 ZQXMARK\n",
        b"5 send ZQXMARK\n",
        b"5 control {ZQXMARK\n",
        b"ZQXMARK\x01\x02 binary without a line feed",
        b'{"schema_version": "ZQXMARK", "kind": "stream", "events": []}',
    ],
)
def test_a_capture_error_quotes_nothing_of_the_file(text):
    with pytest.raises(Exception) as e:
        pkg.capture_export(text)
    assert "ZQXMARK" not in str(e.value)
