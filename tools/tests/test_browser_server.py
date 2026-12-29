"""Unit tier: tools/browser_server.py (R1.8). A fake engine on PATH stands for docker or podman; nothing starts a container."""
import json
import os
import pathlib
import re
import stat
import subprocess
import sys

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]
TOOL = ROOT / "tools" / "browser_server.py"
sys.path.insert(0, str(ROOT / "tools"))
import browser_server  # noqa: E402


def package(path):
    return json.loads((ROOT / path).read_text(encoding="utf-8"))


PIN = package("packages/rigpack-js/package.json")["devDependencies"]["playwright"]


def run(*args, path="", env=None):
    environ = {k: v for k, v in os.environ.items() if k != "RIGPACK_CONTAINER_ENGINE"}
    environ["PATH"] = path
    environ.update(env or {})
    return subprocess.run([sys.executable, "-I", str(TOOL), *args], capture_output=True, text=True, encoding="utf-8",
                          env=environ, timeout=60)


def fake_engine(folder, name="docker", code=0):
    log = folder / "calls"
    script = folder / name
    script.write_text(f'#!/bin/sh\necho "$@" >> "{log}"\necho "failure text" >&2\nexit {code}\n', encoding="utf-8")
    script.chmod(script.stat().st_mode | stat.S_IEXEC)
    return log


@pytest.mark.skipif(sys.platform == "win32", reason="the fake engine is a shell script")
class TestWithFakeEngine:
    def test_print_only_names_the_pinned_version_and_starts_nothing(self, tmp_path):
        log = fake_engine(tmp_path)
        done = run("--print-only", path=str(tmp_path))
        assert done.returncode == 0, done.stderr
        assert f"playwright version: {PIN}" in done.stdout
        assert f"image: mcr.microsoft.com/playwright:v{PIN}-noble" in done.stdout
        assert not log.exists()

    def test_one_engine_call_runs_the_pinned_image_and_prints_the_endpoint(self, tmp_path):
        log = fake_engine(tmp_path)
        done = run("--port", "3111", path=str(tmp_path))
        assert done.returncode == 0, done.stderr
        calls = log.read_text(encoding="utf-8").splitlines()
        assert len(calls) == 1
        assert calls[0].startswith("run ")
        assert f"mcr.microsoft.com/playwright:v{PIN}-noble" in calls[0]
        assert "127.0.0.1:3111:3000" in calls[0]
        assert f"playwright@{PIN} run-server" in calls[0]
        assert "PW_TEST_CONNECT_WS_ENDPOINT=ws://127.0.0.1:3111/" in done.stdout.splitlines()

    def test_the_engine_can_be_chosen_by_option_and_by_variable(self, tmp_path):
        log = fake_engine(tmp_path, "podman")
        assert run("--engine", "podman", path=str(tmp_path)).returncode == 0
        assert run(path=str(tmp_path), env={"RIGPACK_CONTAINER_ENGINE": "podman"}).returncode == 0
        assert len(log.read_text(encoding="utf-8").splitlines()) == 2
        assert run(path=str(tmp_path)).returncode == 1  # the default is docker, which is not there

    def test_a_failed_run_exits_non_zero_and_names_the_engine(self, tmp_path):
        fake_engine(tmp_path, code=125)
        done = run(path=str(tmp_path))
        assert done.returncode == 1
        assert "docker" in done.stderr and "failure text" in done.stderr
        assert "PW_TEST_CONNECT_WS_ENDPOINT" not in done.stdout


def test_a_missing_engine_exits_non_zero_and_names_it(tmp_path):
    done = run("--engine", "no-such-engine", path=str(tmp_path))
    assert done.returncode == 1
    assert "no-such-engine" in done.stderr


def test_a_port_out_of_range_is_refused(tmp_path):
    assert run("--port", "70000", "--print-only", path=str(tmp_path)).returncode == 2


def test_the_version_comes_from_the_manifest_pin(tmp_path):
    manifest = tmp_path / "package.json"
    manifest.write_text(json.dumps({"devDependencies": {"playwright": "9.8.7"}}), encoding="utf-8")
    assert browser_server.pinned_version(manifest) == "9.8.7"
    assert browser_server.image_for("9.8.7") == "mcr.microsoft.com/playwright:v9.8.7-noble"
    manifest.write_text("{}", encoding="utf-8")
    with pytest.raises(SystemExit):
        browser_server.pinned_version(manifest)


def test_the_justfile_recipe_only_calls_the_tool():
    text = (ROOT / "Justfile").read_text(encoding="utf-8")
    match = re.search(r"^browser-server[^\n]*:\n((?:    [^\n]*\n)+)", text, re.M)
    assert match
    assert match.group(1).strip() == "uv run tools/browser_server.py {{args}}"
