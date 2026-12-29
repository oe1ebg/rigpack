"""Unit tier: the first steps of tools/ci.sh (deny list, tracked radio data), run for real against a stub `uv`.

The stub runs the two copied check scripts with the current interpreter and fails any other script, so a run stops
after the first two steps: no network, no build. The temporary repository is only `git init` plus `git add`.
"""
import os
import pathlib
import shutil
import subprocess
import sys

import pytest

TOOLS = pathlib.Path(__file__).resolve().parents[1]
BASH = shutil.which("bash")
GIT = shutil.which("git")

pytestmark = pytest.mark.skipif(
    sys.platform == "win32" or BASH is None or GIT is None, reason="needs bash and git, not on Windows"
)

STUB = """#!/usr/bin/env bash
echo "uv $*" >> "$STUB_LOG"
[ "$1" = run ] && shift
case "$1" in
  tools/check_deny_list.py|tools/check_no_radio_data.py|tools/check_tracked_paths.py|tools/check_secrets.py) exec "$STUB_PYTHON" $* ;;
esac
echo "stub uv: stops the run at $*" >&2
exit 97
"""


def _stubs(repo):
    return repo.parent / (repo.name + "-stub")


def _git(cwd, *args):
    subprocess.run([GIT, *args], cwd=cwd, check=True, capture_output=True)


def _repo(tmp_path):
    (tmp_path / "tools").mkdir()
    shutil.copy(TOOLS / "ci.sh", tmp_path / "tools" / "ci.sh")
    for name in ("check_no_radio_data.py", "check_tracked_paths.py", "check_deny_list.py", "check_secrets.py"):
        shutil.copy(TOOLS / name, tmp_path / "tools" / name)
    (tmp_path / "README.md").write_text("ordinary text\n", encoding="utf-8")
    (tmp_path / ".betterleaks.toml").write_text("[extend]\nuseDefault = true\n", encoding="utf-8")
    stubs = _stubs(tmp_path)
    stubs.mkdir()
    uv = stubs / "uv"
    uv.write_text(STUB, encoding="utf-8")
    uv.chmod(0o755)
    _git(tmp_path, "init", "-q")
    _git(tmp_path, "add", "README.md", ".betterleaks.toml", "tools")
    return tmp_path


repo = pytest.fixture(_repo)


FAKE_SCANNER = """#!{python}
import os, pathlib, sys
pathlib.Path(sys.argv[sys.argv.index("-r") + 1]).write_text(os.environ["FAKE_REPORT"], encoding="utf-8")
sys.exit(int(os.environ["FAKE_RC"]))
"""


def _fake_scanner(repo):
    f = _stubs(repo) / "betterleaks"
    f.write_text(FAKE_SCANNER.replace("{python}", sys.executable), encoding="utf-8")
    f.chmod(0o755)


def _run(repo, **env):
    environ = {k: v for k, v in os.environ.items() if k not in ("GITHUB_ACTIONS", "CI", "RIGPACK_DENY_LIST", "RCF_NESTED_SANDBOX", "RCF_GATE_CHECK", "RCF_CHECK_JOBS", "RIGPACK_CI_JOBS", "PW_TEST_CONNECT_WS_ENDPOINT")}
    # a betterleaks of the developer machine must not decide these tests: keep only the stub folder and the system's
    environ["PATH"] = os.pathsep.join(
        [d for d in environ.get("PATH", "").split(os.pathsep) if not os.path.exists(os.path.join(d, "betterleaks"))]
    )
    environ.update(
        PATH=str(_stubs(repo)) + os.pathsep + environ.get("PATH", ""),
        STUB_LOG=str(_stubs(repo) / "log"),
        STUB_PYTHON=sys.executable,
        RIGPACK_EXTRA_SIGNATURES="",
    )
    environ.update(env)
    done = subprocess.run(
        [BASH, "tools/ci.sh"], cwd=repo, env=environ, capture_output=True, text=True, encoding="utf-8"
    )
    log = _stubs(repo) / "log"
    calls = log.read_text(encoding="utf-8").splitlines() if log.exists() else []
    return done, calls


def test_github_ci_without_a_deny_list_fails_before_any_other_step(repo):
    for env in [{"GITHUB_ACTIONS": "true"}, {"GITHUB_ACTIONS": "true", "RIGPACK_DENY_LIST": ""}]:
        _test_github_ci_without_a_deny_list_fails_before_any_other_step(repo, env)


def _test_github_ci_without_a_deny_list_fails_before_any_other_step(repo, env):
    done, calls = _run(repo, **env)
    assert done.returncode != 0
    assert "RIGPACK_DENY_LIST" in done.stderr
    assert "== deny list" in done.stdout
    assert "== no radio data" not in done.stdout
    assert calls == []


def test_a_developer_machine_without_a_deny_list_skips_the_step_and_goes_on(repo):
    for env in [{}, {"CI": "true"}, {"GITHUB_ACTIONS": "false"}]:
        _test_a_developer_machine_without_a_deny_list_skips_the_step_and_goes_on(repo, env)


def _test_a_developer_machine_without_a_deny_list_skips_the_step_and_goes_on(repo, env):
    done, calls = _run(repo, **env)
    assert "skipped: RIGPACK_DENY_LIST not set" in done.stdout
    assert "== no radio data" in done.stdout
    assert "radio data: 0 file(s) refused" in done.stdout
    assert not any("check_deny_list" in c for c in calls)


def test_a_set_deny_list_runs_the_check(repo):
    done, calls = _run(repo, GITHUB_ACTIONS="true", RIGPACK_DENY_LIST="zzqx-never-present")
    assert any("check_deny_list.py" in c for c in calls)
    assert "== no radio data" in done.stdout


def test_the_first_steps_come_in_order_before_every_other_step(repo):
    done, _ = _run(repo, RIGPACK_DENY_LIST="zzqx-never-present")
    out = done.stdout
    assert out.index("== deny list") < out.index("== no radio data") < out.index("== tracked paths") < out.index("== action pins")
    assert done.returncode == 97  # the stub stopped the run at the action pins


def test_a_tracked_radio_file_fails_the_radio_data_step(repo):
    (repo / "x.img").write_bytes(b"\x00\x01\x02")
    _git(repo, "add", "x.img")
    done, calls = _run(repo)
    assert done.returncode != 0
    assert "== no radio data" in done.stdout
    assert "x.img" in done.stdout and "radio data: 1 file(s) refused" in done.stdout
    assert "== action pins" not in done.stdout
    assert not any("check_action_pins" in c for c in calls)


def test_without_betterleaks_the_secret_scan_is_skipped_and_the_run_goes_on(repo):
    done, calls = _run(repo)
    assert "== secret scan" in done.stdout
    assert "skipped: betterleaks not installed (just dev-tools)" in done.stdout
    assert "== action pins" in done.stdout
    assert not any("check_secrets" in c for c in calls)


def test_a_finding_of_the_secret_scan_fails_the_run(repo):
    _fake_scanner(repo)
    done, calls = _run(repo, FAKE_RC="1", FAKE_REPORT="[]")
    assert any("check_secrets.py" in c for c in calls)
    assert "0 finding(s)" in done.stdout and "== action pins" in done.stdout  # clean: the run goes on
    done, _ = _run(repo, FAKE_RC="1", FAKE_REPORT='[{"RuleID": "r1", "File": "README.md", "StartLine": 1}]')
    assert done.returncode == 1 and "r1 README.md:1" in done.stdout
    assert "== action pins" not in done.stdout


def test_a_tracked_test_output_path_fails_the_tracked_paths_step(repo):
    for name in ("pkg/.vitest/attachments/a.png", "d/" + "n" * 149):
        if len(name) >= 150:
            # a path this long may exceed the path limit of a runner: stage it in the index only
            blob = subprocess.run(
                [GIT, "hash-object", "-w", "--stdin"], cwd=repo, check=True, capture_output=True, input=b"x\n"
            ).stdout.decode("ascii").strip()
            _git(repo, "update-index", "--add", "--cacheinfo", f"100644,{blob},{name}")
            assert not (repo / name).exists()
        else:
            (repo / name).parent.mkdir(parents=True, exist_ok=True)
            (repo / name).write_text("x\n", encoding="utf-8")
            _git(repo, "add", name)
        done, calls = _run(repo)
        assert done.returncode == 1
        assert "== tracked paths" in done.stdout and "tracked paths: 1 refused" in done.stdout
        assert "== action pins" not in done.stdout
        assert not any("check_action_pins" in c for c in calls)
        _git(repo, "rm", "-q", "--cached", name)


def test_the_tracked_paths_step_runs_without_optional_tools_and_goes_on(repo):
    done, _ = _run(repo)
    out = done.stdout
    assert "tracked paths: 0 refused" in out and "skipped: RIGPACK_DENY_LIST not set" in out
    assert out.index("== no radio data") < out.index("== tracked paths") < out.index("== secret scan")
    assert "== action pins" in out
