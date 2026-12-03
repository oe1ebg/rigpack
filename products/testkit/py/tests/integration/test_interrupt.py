"""Ctrl-C on `read` and `write` through the fake radios and the shell's path (`_testkit._fake`; ADR 0033 WP14, issue 207).

The fakes take `interrupt_ask`: the pending-interrupt mechanism of the interpreter (the path a real SIGINT takes) is
tripped from the `interrupt_ask`-th progress point of the run on, and the binding's own signal check takes it there. The
run ends through the session core: the driver error `interrupted`, the declared leave frame once, nothing saved, and for a
write no read-back session. The scenarios are the recorded `leave` scenarios of the corpus.
"""
import pytest

import rigpack_testkit as rk
from rigpack_testkit import _testkit
from corpus import CORPUS, json_file

fake = _testkit._fake
LEAVE = CORPUS / "toypacket" / "leave"


def sessions(scenario):
    return sorted((LEAVE / scenario).glob("*.json"))


def driver(scenario):
    return json_file(sessions(scenario)[0])["driver"]


def recorded(scenario):
    frames = []
    for p in sessions(scenario):
        frames += [e["send"] for e in json_file(p)["events"] if "send" in e]
    return frames


def test_a_read_takes_a_simulated_ctrl_c_and_ends_with_interrupted(tmp_path):
    d = driver("read_interrupt")
    backup = tmp_path / "bk"
    backup.mkdir()
    out = tmp_path / "img"
    with pytest.raises(rk.DriverError) as e:
        fake.read(
            "toypacket", d["identity"]["model"], out=str(out), backup_dir=str(backup),
            packet=[str(p) for p in sessions("read_interrupt")], interrupt_ask=d["interrupt_ask"],
        )
    err = e.value
    assert err.code == "interrupted" and err.exit_code == 1
    assert isinstance(err.__cause__, KeyboardInterrupt)
    assert [h for _, h in err.sent] == recorded("read_interrupt")
    assert [h for _, h in err.sent].count(recorded("read_interrupt")[-1]) == 1
    assert not out.exists()


def test_a_write_takes_a_simulated_ctrl_c_and_runs_no_read_back(tmp_path):
    d = driver("write_interrupt")
    backup = tmp_path / "bk"
    backup.mkdir()
    with pytest.raises(rk.DriverError) as e:
        fake.write(
            str(CORPUS / d["image"]), radio="toypacket", live=True, backup_dir=str(backup),
            packet=[str(p) for p in sessions("write_interrupt")], interrupt_ask=d["interrupt_ask"],
        )
    err = e.value
    assert err.code == "interrupted" and err.exit_code == 1
    assert isinstance(err.__cause__, KeyboardInterrupt)
    assert [h for _, h in err.sent] == recorded("write_interrupt")
    # the backup session and the write session: one open each, no read-back session
    assert err.opens == len(sessions("write_interrupt")) == 2


def test_a_read_without_a_simulated_ctrl_c_is_not_interrupted(tmp_path):
    # the same transcripts, no interrupt: the run goes on and does not end with `interrupted`
    d = driver("read_interrupt")
    backup = tmp_path / "bk"
    backup.mkdir()
    try:
        fake.read(
            "toypacket", d["identity"]["model"], out=str(tmp_path / "img"), backup_dir=str(backup),
            packet=[str(p) for p in sessions("read_interrupt")],
        )
    except rk.RigpackError as e:
        assert getattr(e, "code", None) != "interrupted"


def test_the_native_signatures_take_no_interrupt_parameter():
    import inspect

    for name in ("read", "write"):
        try:
            params = inspect.signature(getattr(rk, name)).parameters
        except (TypeError, ValueError):
            continue  # a native function without a text signature: nothing to compare
        assert not any("interrupt" in p for p in params), name


# ---- identify and restore (issue 232): the same Ctrl-C check at each progress point of the run

def recorded_frames(pack, scenario):
    sess = sorted((CORPUS / pack / "driver" / scenario).glob("[0-9]*.json"))
    return [e["send"] for p in sess for e in json_file(p)["events"] if "send" in e], [str(p) for p in sess]


@pytest.mark.parametrize("pack,port", [("toypacket", None), ("toyclone", "fake-port")])
def test_identify_takes_a_simulated_ctrl_c_and_sends_only_transcript_frames(pack, port):
    frames, sess = recorded_frames(pack, "identify")
    feed = {"packet": sess} if pack == "toypacket" else {"stream": sess}
    extra = {} if port is None else {"port": port}
    with pytest.raises(rk.DriverError) as e:
        fake.identify(pack, interrupt_ask=1, **feed, **extra)
    err = e.value
    assert err.code == "interrupted" and err.exit_code == 1
    assert isinstance(err.__cause__, KeyboardInterrupt)
    assert {h for _, h in err.sent} <= set(frames)
    # no simulated Ctrl-C: the identity as before
    result, _, _ = fake.identify(pack, **feed, **extra)
    assert result["kind"] == "identify"


def test_restore_takes_a_simulated_ctrl_c_and_sends_only_transcript_frames(tmp_path):
    full = CORPUS / "toyclone" / "restore" / "full"
    paths = sorted(full.glob("[0-9]*.json"))
    sess = [str(p) for p in paths]
    frames = [e["send"] for p in paths for e in json_file(p)["events"] if "send" in e]
    with pytest.raises(rk.DriverError) as e:
        fake.restore(
            str(CORPUS / "toyclone" / "restore" / "inputs" / "container_radio_read.tcx"), port="p",
            items={"backlight": "high", "squelch": 4}, live=True, backup_dir=str(tmp_path),
            allow_unverified=True, stream=sess, interrupt_ask=1)
    err = e.value
    assert err.code == "interrupted" and err.exit_code == 1
    assert isinstance(err.__cause__, KeyboardInterrupt)
    assert {h for _, h in err.sent} <= set(frames)
    # no frame of the restart or the live-set steps went out
    assert not any(bytes.fromhex(h).startswith((b"SQL ", b"BL ")) for _, h in err.sent)
