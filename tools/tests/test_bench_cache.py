"""Unit tier: the cache benchmark (tools/bench_cache.py), with a fake runner."""
import pathlib
import sys

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import bench_cache as bc  # noqa: E402

SAMPLE = """   Compiling foo v0.1.0
    Finished `test` profile [unoptimized + debuginfo] target(s) in 12.50s
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1m 02s
not a Finished line in 3s
"""


def test_compile_seconds_sums_the_finished_lines():
    assert bc.compile_seconds(SAMPLE) == pytest.approx(12.5 + 62.0)
    assert bc.compile_seconds("nothing here") == 0


def fake(cold_seconds, warm_seconds):
    """A runner: the variant is told by RIGPACK_WARM_TARGET in the environment."""
    calls = []

    def run(cmd, cwd, env):
        calls.append((cmd, cwd, "RIGPACK_WARM_TARGET" in env))
        warm = "RIGPACK_WARM_TARGET" in env
        seconds = warm_seconds if warm else cold_seconds
        log = "    Finished `dev` profile target(s) in %.1fs\n" % seconds
        return 0, log, seconds + 1.0

    return run, calls


def test_main_prints_the_table_and_the_verdict(tmp_path, capsys, monkeypatch):
    run, calls = fake(100.0, 40.0)
    code = bc.main(["--workdir", str(tmp_path)], runner=run, load=0.1, disk=lambda p: 5_000_000,
                   env={"RIGPACK_WARM_TARGET": "/warm"})
    out = capsys.readouterr().out
    assert code == 0
    lines = out.splitlines()
    today = next(l for l in lines if l.startswith("| today"))
    a = next(l for l in lines if l.startswith("| A "))
    assert today.count(" / ") == 8 and "median 101.0 s" in today  # unit, coverage, compile, disk: two slashes each
    assert "median 100.0 s" in today and "median 5 MB" in today
    assert "median 41.0 s" in a and "median 40.0 s" in a
    assert any(l.startswith("| B (sccache) | not measured") for l in lines)
    assert "A halves the median cold compile time of the unit check: 100.0 s -> 40.0 s" in out
    assert len(calls) == 12 and all(c[1] == str(tmp_path) for c in calls)
    assert [c[2] for c in calls] == [False] * 6 + [True] * 6
    assert {tuple(c[0]) for c in calls} == {("tools/ci.sh",), ("tools/ci.sh", "--coverage")}


def test_verdict_when_a_does_not_halve(tmp_path, capsys):
    run, _ = fake(100.0, 60.0)
    bc.main(["--workdir", str(tmp_path)], runner=run, load=0.0, disk=lambda p: 0, env={"RIGPACK_WARM_TARGET": "/w"})
    assert "A does not halve" in capsys.readouterr().out


def test_refuses_under_load(tmp_path, capsys):
    run, calls = fake(1, 1)
    code = bc.main(["--workdir", str(tmp_path), "--max-load", "1.5"], runner=run, load=3.25,
                   env={"RIGPACK_WARM_TARGET": "/w"})
    err = capsys.readouterr().err
    assert code == 1 and "3.25" in err and "1.50" in err and calls == []


def test_refuses_without_the_variable(tmp_path, capsys):
    run, calls = fake(1, 1)
    assert bc.main(["--workdir", str(tmp_path)], runner=run, load=0.0, env={}) == 1
    assert "RIGPACK_WARM_TARGET" in capsys.readouterr().err and calls == []


def test_a_failed_run_stops_the_tool(tmp_path, capsys):
    code = bc.main(["--workdir", str(tmp_path)], runner=lambda cmd, cwd, env: (2, "", 1.0), load=0.0,
                   env={"RIGPACK_WARM_TARGET": "/w"})
    assert code == 1 and "failed (exit 2)" in capsys.readouterr().err


def test_target_is_removed_before_each_run(tmp_path):
    (tmp_path / "target").mkdir()
    (tmp_path / "target" / "old").write_text("x", encoding="utf-8")
    seen = []

    def run(cmd, cwd, env):
        seen.append((tmp_path / "target").exists())
        (tmp_path / "target").mkdir()
        return 0, "", 1.0

    bc.measure(tmp_path, {}, run, lambda p: 1, runs=2)
    assert seen == [False] * 4


class _Stat:
    def __init__(self, **kw):
        self.__dict__.update(kw)


def test_disk_bytes_without_st_blocks_uses_size(tmp_path, monkeypatch):
    (tmp_path / "f").write_bytes(b"x" * 123)
    monkeypatch.setattr(bc.os, "lstat", lambda p: _Stat(st_size=123))
    assert bc.disk_bytes(tmp_path) == 123


def test_disk_bytes_with_st_blocks_and_oserror(tmp_path, monkeypatch):
    (tmp_path / "a").write_bytes(b"x")
    (tmp_path / "b").write_bytes(b"x")

    def fake(p):
        if p.endswith("b"):
            raise OSError("gone")
        return _Stat(st_size=1, st_blocks=3)

    monkeypatch.setattr(bc.os, "lstat", fake)
    assert bc.disk_bytes(tmp_path) == 3 * 512


def test_disk_bytes_and_real_runner(tmp_path):
    (tmp_path / "f").write_bytes(b"x" * 5000)
    assert bc.disk_bytes(tmp_path) >= 5000
    rc, out, seconds = bc.real_runner([sys.executable, "-c", "print('hi')"], str(tmp_path), None)
    assert rc == 0 and "hi" in out and seconds >= 0
