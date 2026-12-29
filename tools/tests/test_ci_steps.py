"""Unit tier: the timing summary, --skip-text-checks, the parallel steps and the javascript prerequisites of tools/ci.sh.

The script runs for real in a temporary folder that has one placeholder per component. Every tool (uv, cargo, pnpm,
wasm-pack, rustup, node) is a stub that logs its command line and then runs the test's hook: no network, no build. PATH
holds only the stubs and links to the few system programs the script uses.
"""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]
BASH = shutil.which("bash")
SYSTEM = ("bash", "cat", "dirname", "grep", "ls", "mkdir", "mktemp", "mv", "rm", "sleep", "touch")
SWITCH = "--skip-text-checks"

pytestmark = pytest.mark.skipif(sys.platform == "win32" or BASH is None, reason="needs bash, not on Windows")

OPENING = ["deny list", "no radio data", "tracked paths", "secret scan", "action pins", "ADR index", "rust toolchain"]
TOOLCHAIN = "rustup toolchain install --no-self-update"
LATER = ["tool tests", "spec", "fixtures", "rust", "dependency policy (cargo-deny, deny.toml)", "python", "javascript"]
TEXT_CHECKS = ["deny list", "no radio data", "tracked paths", "action pins", "ADR index", "spec"]
TEXT_SCRIPTS = ["check_deny_list", "check_no_radio_data", "check_tracked_paths", "check_action_pins",
                "check_adr_index", "spec_check", "check_schema_freeze"]

STUB = """#!{bash}
name=${0##*/}
line="$name $*"
echo "$line" >> "$STUB_DIR/log"
if [ -f "$STUB_DIR/hook.sh" ]; then . "$STUB_DIR/hook.sh"; fi
case "$line" in
  "rustup target list --installed") echo wasm32-unknown-unknown ;;
  "node --version") echo v26.1.0 ;;
esac
exit 0
"""


class Repo:
    def __init__(self, base):
        self.root = base / "repo"
        self.stubs = base / "stubs"
        for folder in ("tools/tests", "packs/p/spec", "conformance", "products/testkit/py"):
            (self.root / folder).mkdir(parents=True)
        self.stubs.mkdir()
        shutil.copy(ROOT / "tools" / "ci.sh", self.root / "tools" / "ci.sh")
        for name in ("tools/spec_check.py", "tools/check_schema_freeze.py", "tools/make_fixtures.py", "packs/p/spec/fields.json",
                     "conformance/MANIFEST.json", "Cargo.toml", "rust-toolchain.toml", "deny.toml",
                     "pnpm-workspace.yaml"):
            (self.root / name).write_text("\n", encoding="utf-8")
        (self.root / "package.json").write_text(json.dumps({"engines": {"node": ">=26.0.0"}}), encoding="utf-8")
        for tool in SYSTEM:
            os.symlink(shutil.which(tool), self.stubs / tool)
        for tool in ("uv", "cargo", "pnpm", "wasm-pack", "rustup", "node"):
            path = self.stubs / tool
            path.write_text(STUB.replace("{bash}", BASH), encoding="utf-8")
            path.chmod(0o755)

    def hook(self, text):
        (self.stubs / "hook.sh").write_text(text, encoding="utf-8")

    def run(self, *args, **env):
        log = self.stubs / "log"
        if log.exists():
            log.unlink()
        environ = {k: v for k, v in os.environ.items() if k not in ("GITHUB_ACTIONS", "CI", "RIGPACK_DENY_LIST", "RCF_NESTED_SANDBOX", "RCF_GATE_CHECK", "RCF_CHECK_JOBS", "RIGPACK_CI_JOBS", "PW_TEST_CONNECT_WS_ENDPOINT")}
        environ.update(PATH=str(self.stubs), STUB_DIR=str(self.stubs), RIGPACK_DENY_LIST="zzqx-never-present")
        environ.update(env)
        done = subprocess.run([BASH, "tools/ci.sh", *args], cwd=self.root, env=environ, capture_output=True,
                              text=True, encoding="utf-8", timeout=120)
        calls = log.read_text(encoding="utf-8").splitlines() if log.exists() else []
        return done, calls


@pytest.fixture
def repo(tmp_path):
    return Repo(tmp_path)


def headings(out):
    return [line[3:] for line in out.splitlines() if line.startswith("== ")]


def summary(out):
    """name -> result of the timing summary, in its order"""
    lines = out.split("\ntiming summary\n", 1)[1].splitlines()
    assert re.fullmatch(r"\s+total\s+\d+s", lines[-1])
    rows = [re.fullmatch(r"\s+(.+?)\s+\d+s\s+(ran|skipped|failed)", line) for line in lines[:-1]]
    assert all(rows), lines
    return {m.group(1): m.group(2) for m in rows}


def block(out, name):
    return re.split(r"\n== |\ntiming summary\n|\nall steps done\n", out.split("\n== " + name + "\n", 1)[1])[0]


def test_a_passing_run_ends_with_one_summary_line_per_heading(repo):
    done, _ = repo.run()
    assert done.returncode == 0, done.stdout + done.stderr
    assert headings(done.stdout) == OPENING + LATER
    rows = summary(done.stdout)
    assert list(rows) == OPENING + LATER
    assert rows.pop("secret scan") == "skipped"  # no betterleaks on this PATH
    assert set(rows.values()) == {"ran"}
    assert "all steps done" in done.stdout


def test_a_step_that_only_prints_a_note_is_listed_as_skipped(repo):
    (repo.root / "deny.toml").unlink()
    (repo.stubs / "wasm-pack").unlink()
    done, _ = repo.run()
    rows = summary(done.stdout)
    assert rows["dependency policy (cargo-deny, deny.toml)"] == "skipped"
    assert rows["javascript"] == "skipped"
    assert "skipped: pnpm or wasm-pack not installed (just dev-tools)" in block(done.stdout, "javascript")


@pytest.mark.parametrize("extra", [[], ["--integration"], ["--coverage"], ["--coverage", "--integration"]])
def test_the_switch_skips_exactly_the_six_text_checks(repo, extra):
    for args in ([SWITCH, *extra], [*extra, SWITCH]):
        done, calls = repo.run(*args, GITHUB_ACTIONS="true", RIGPACK_DENY_LIST="")
        assert done.returncode == 0, done.stdout + done.stderr
        assert headings(done.stdout)[0] == "deny list"
        for name in TEXT_CHECKS:
            assert SWITCH in block(done.stdout, name), name
        assert not [c for c in calls if any(script in c for script in TEXT_SCRIPTS)]
        rows = summary(done.stdout)
        assert {n for n, r in rows.items() if r == "skipped"} == set(TEXT_CHECKS) | {"secret scan"}
        assert any("pytest tools/tests" in c and "error::EncodingWarning" in c for c in calls)
        assert any("make_fixtures.py --check" in c for c in calls)


def test_an_unknown_argument_names_every_switch(repo):
    done, calls = repo.run("--nope")
    assert done.returncode == 2 and calls == []
    for switch in ("--integration", "--coverage", SWITCH):
        assert switch in done.stderr


def test_a_failing_opening_step_starts_no_later_step(repo):
    repo.hook('case "$line" in *check_adr_index*) exit 7 ;; esac\n')
    done, _ = repo.run()
    assert done.returncode == 7
    assert headings(done.stdout) == OPENING[:-1]
    assert summary(done.stdout)["ADR index"] == "failed"
    assert "all steps done" not in done.stdout


def test_the_toolchain_is_installed_before_any_later_command_starts(repo):
    repo.hook(f'case "$line" in "{TOOLCHAIN}") sleep 0.5; echo "toolchain done" >> "$STUB_DIR/log" ;; esac\n')
    done, calls = repo.run()
    assert done.returncode == 0, done.stdout
    start = calls.index(TOOLCHAIN)
    assert calls[start + 1] == "toolchain done"
    # before it only the opening checks: no cargo, maturin, pnpm, wasm-pack, pytest or other rustup call
    assert all(c.startswith("uv run tools/check_") for c in calls[:start]), calls[:start]
    assert calls.count(TOOLCHAIN) == 1
    for word in ("cargo ", "maturin", "pnpm ", "pytest", "rustup target list"):
        assert any(word in c for c in calls[start + 2:]), word


def test_the_runbook_takes_the_toolchain_from_its_file():
    text = (ROOT / "tools" / "ci.sh").read_text(encoding="utf-8")
    pin = (ROOT / "rust-toolchain.toml").read_text(encoding="utf-8")
    assert re.search(r'channel = "([^"]+)"', pin).group(1) not in text


def test_without_rustup_the_toolchain_step_is_skipped(repo):
    (repo.stubs / "rustup").unlink()
    (repo.stubs / "wasm-pack").unlink()  # the javascript build needs the wasm target through rustup
    done, calls = repo.run()
    assert done.returncode == 0, done.stdout + done.stderr
    assert "skipped: rustup not installed" in block(done.stdout, "rust toolchain")
    assert summary(done.stdout)["rust toolchain"] == "skipped"
    assert "cargo test --workspace" in calls


@pytest.mark.parametrize("missing", ["Cargo.toml", "rust-toolchain.toml"])
def test_without_a_workspace_or_a_toolchain_file_the_toolchain_step_is_skipped(repo, missing):
    (repo.root / missing).unlink()
    done, calls = repo.run()
    assert done.returncode == 0, done.stdout + done.stderr
    assert "skipped: no Cargo workspace or no rust-toolchain.toml" in block(done.stdout, "rust toolchain")
    assert summary(done.stdout)["rust toolchain"] == "skipped"
    assert not any(c.startswith("rustup toolchain") for c in calls)


def test_a_failing_toolchain_install_starts_no_later_step(repo):
    repo.hook(f'case "$line" in "{TOOLCHAIN}") exit 6 ;; esac\n')
    done, calls = repo.run()
    assert done.returncode == 6
    assert headings(done.stdout) == OPENING
    assert summary(done.stdout)["rust toolchain"] == "failed"
    assert calls[-1] == TOOLCHAIN
    assert "all steps done" not in done.stdout


def test_no_later_step_starts_before_the_opening_steps_have_ended(repo):
    repo.hook('case "$line" in *check_adr_index*) sleep 0.5; echo "adr done" >> "$STUB_DIR/log" ;; esac\n')
    _, calls = repo.run()
    end = calls.index("adr done")
    assert calls[end - 1].endswith("check_adr_index.py")
    assert any("pytest" in c for c in calls[end + 1:])


NOISY = """
say() { for n in 1 2 3; do echo "$1 out $n"; echo "$1 err $n" >&2; sleep "$2"; done; }
case "$line" in
  *"pytest tools/tests"*) say tools 0.3 ;;
  *spec_check.py*) say spec 0.1 ;;
  "cargo fmt"*) say rust 0.05 ;;
esac
"""


def test_the_output_of_parallel_steps_comes_in_whole_blocks_in_a_fixed_order(repo):
    repo.hook(NOISY)
    done, _ = repo.run()
    assert done.returncode == 0, done.stdout
    for name, word in (("tool tests", "tools"), ("spec", "spec"), ("rust", "rust")):
        expected = [f"{word} {kind} {n}" for n in (1, 2, 3) for kind in ("out", "err")]
        assert [line for line in block(done.stdout, name).splitlines() if line] == expected
    assert headings(done.stdout) == OPENING + LATER


def test_the_later_steps_do_run_at_the_same_time(repo):
    # the tool tests end only once the fixtures step has started
    repo.hook("""
case "$line" in
  *"pytest tools/tests"*) n=0; while [ ! -f "$STUB_DIR/fixtures" ]; do sleep 0.1; n=$((n + 1)); [ $n -lt 100 ] || exit 9; done ;;
  *make_fixtures.py*) touch "$STUB_DIR/fixtures" ;;
esac
""")
    done, _ = repo.run()
    assert done.returncode == 0, done.stdout


def test_a_parallel_step_keeps_the_default_handling_of_ctrl_c(repo):
    # a program that a step starts must not inherit an ignored SIGINT (the Python interrupt tests rely on it)
    probe = "import signal; print(signal.getsignal(signal.SIGINT) is signal.default_int_handler)"
    repo.hook(f'case "$line" in *"pytest tools/tests"*) "{sys.executable}" -c "{probe}" ;; esac\n')
    done, _ = repo.run()
    assert block(done.stdout, "tool tests").strip() == "True"


def test_a_failing_parallel_step_fails_the_run_and_stops_new_steps(repo):
    # no fixed sleep decides the order: the failing step waits until the other steps have started, and the tool
    # tests end only once the run's failure marker exists; each wait has a time limit (10 s)
    repo.hook("""
waitfor() { n=0; while ! "$@" 2>/dev/null; do sleep 0.05; n=$((n + 1)); [ $n -lt 200 ] || exit 9; done; }
started() { grep -q -e "$1" "$STUB_DIR/log"; }
marked() { ls "$TMPDIR"/rigpack-ci.*/failed >/dev/null; }
case "$line" in
  "cargo fmt"*)
    for word in "pytest tools/tests" "spec_check.py" "make_fixtures.py" "cargo deny --version"; do waitfor started "$word"; done
    echo "first line"; echo "error: rust broke" >&2; exit 5 ;;
  *"pytest tools/tests"*) waitfor marked; echo "tools finished" ;;
esac
""")
    scratch = repo.root.parent / "scratch"
    scratch.mkdir()
    done, calls = repo.run(TMPDIR=str(scratch))
    assert done.returncode == 5
    assert "all steps done" not in done.stdout
    assert "first line\nerror: rust broke" in block(done.stdout, "rust")
    assert "tools finished" in block(done.stdout, "tool tests")  # a running step finishes
    rows = summary(done.stdout)
    assert rows["rust"] == "failed" and rows["tool tests"] == "ran"
    # python waits for rust and javascript for the tool tests: neither starts after the failure
    assert "python" not in rows and "javascript" not in rows
    assert not any("maturin" in c or c.startswith("pnpm") for c in calls)
    assert headings(done.stdout) == OPENING + LATER[:5]


def test_a_failure_of_the_last_step_is_not_lost(repo):
    repo.hook('case "$line" in "pnpm -r lint") exit 3 ;; esac\n')
    done, _ = repo.run()
    assert done.returncode == 3 and "all steps done" not in done.stdout
    assert summary(done.stdout)["javascript"] == "failed"


def test_the_coverage_floors_are_checked_after_their_data_is_written(repo):
    repo.hook("""
case "$line" in
  *"coverage run -m pytest tools/tests"*) sleep 1; echo "tools data" >> "$STUB_DIR/log" ;;
  *"coverage run --rcfile"*) sleep 0.3; echo "python data" >> "$STUB_DIR/log" ;;
esac
""")
    done, calls = repo.run("--coverage", "--integration")
    assert done.returncode == 0, done.stdout
    floor = next(i for i, c in enumerate(calls) if "check_coverage.py --python" in c)
    assert calls.index("tools data") < floor and calls.index("python data") < floor
    assert calls.index("tools data") < next(i for i, c in enumerate(calls) if "maturin develop" in c)
    rust = next(i for i, c in enumerate(calls) if "check_coverage.py --rust" in c)
    assert next(i for i, c in enumerate(calls) if c.startswith("cargo llvm-cov --workspace")) < rust
    js = next(i for i, c in enumerate(calls) if "check_coverage.py --js" in c)
    assert all(i < js for i, c in enumerate(calls) if "vitest run --coverage" in c)
    assert calls.index("pnpm -r build") < calls.index("pnpm -r lint") < calls.index("pnpm -r typecheck") < js


@pytest.mark.parametrize("args", [[], ["--integration"], ["--coverage"], ["--coverage", "--integration"]])
def test_no_cargo_command_runs_twice(repo, args):
    done, calls = repo.run(*args)
    assert done.returncode == 0, done.stdout
    cargo = [c for c in calls if c.startswith("cargo ")]
    assert len(cargo) == len(set(cargo))


def test_the_unit_tier_keeps_every_cargo_configuration_and_sets_no_build_environment(repo):
    _, calls = repo.run()
    for command in (
        "cargo clippy --workspace --all-targets --all-features -- -D warnings",
        "cargo clippy -p rigpack-io --all-targets -- -D warnings",
        "cargo clippy -p rigpack-io --no-default-features -- -D warnings",
        "cargo tree -p rigpack-io -e normal --prefix none",
        "cargo tree -p rigpack-io -e normal --no-default-features --prefix none",
        "cargo build -p rigpack-io --no-default-features --target wasm32-unknown-unknown",
        "cargo test --workspace",
        "cargo test -p rigpack-io --features usb",
    ):
        assert command in calls, command
    text = (ROOT / "tools" / "ci.sh").read_text(encoding="utf-8")
    assert "RUSTFLAGS" not in text and "CARGO_TARGET_DIR" not in text


def test_javascript_installs_frozen_with_stdin_closed(repo):
    repo.hook('case "$name" in pnpm) if read -r _; then echo "stdin open"; exit 4; fi ;; esac\n')
    done, calls = repo.run()
    assert done.returncode == 0, done.stdout
    assert "pnpm install --frozen-lockfile" in calls
    assert not any("test:browser" in c or "test:e2e" in c for c in calls)


def test_javascript_turns_off_automatic_git_maintenance_and_keeps_the_callers_git_config(repo):
    repo.hook("""
case "$line" in
  "pnpm -r build") echo "git $GIT_CONFIG_COUNT $GIT_CONFIG_KEY_0=$GIT_CONFIG_VALUE_0 $GIT_CONFIG_KEY_1=$GIT_CONFIG_VALUE_1" ;;
esac
""")
    done, _ = repo.run(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="a.b", GIT_CONFIG_VALUE_0="c")
    assert done.returncode == 0, done.stdout
    assert "git 2 a.b=c maintenance.auto=false" in block(done.stdout, "javascript")


@pytest.mark.parametrize("hook, words", [
    ('case "$line" in "rustup target list --installed") echo other; exit 0 ;; esac\n',
     ("wasm32-unknown-unknown", "just dev-tools")),
    ('case "$line" in "node --version") echo v25.9.0; exit 0 ;; esac\n', ("Node.js >= 26.0.0", "brew install node")),
])
def test_a_missing_javascript_prerequisite_fails_before_the_build(repo, hook, words):
    repo.hook(hook)
    done, calls = repo.run()
    assert done.returncode != 0
    for word in words:
        assert word in block(done.stdout, "javascript"), word
    assert not any(c.startswith("pnpm") for c in calls)
    assert summary(done.stdout)["javascript"] == "failed"


def test_the_guide_and_the_decision_log_describe_the_runbook():
    guide = (ROOT / "docs" / "DEVELOPMENT.md").read_text(encoding="utf-8")
    section = guide.split("## The test runbook", 1)[1].split("\n## ", 1)[0]
    for word in (SWITCH, "`ran`", "`skipped`", "`failed`", "12.15.0", "0.15.0", "wasm32-unknown-unknown", "parallel",
                 *OPENING, *(name.split(" (")[0] for name in LATER)):
        assert word in section, word
    notes = (ROOT / "openspec" / "notes.md").read_text(encoding="utf-8").splitlines()
    assert sum(1 for line in notes if SWITCH in line and "#293" in line) == 1


def test_the_freeze_check_runs_after_the_spec_check_in_the_spec_step(repo):
    done, calls = repo.run()
    assert done.returncode == 0, done.stdout + done.stderr
    spec = next(i for i, c in enumerate(calls) if c.endswith("tools/spec_check.py"))
    # the steps run in parallel, so other steps' calls may sit in between
    freeze = [i for i, c in enumerate(calls) if c.endswith("tools/check_schema_freeze.py")]
    assert len(freeze) == 1 and freeze[0] > spec


def test_a_failing_freeze_check_fails_the_spec_step_and_the_run(repo):
    repo.hook('case "$line" in *check_schema_freeze*) exit 5 ;; esac\n')
    done, _ = repo.run()
    assert done.returncode == 5
    assert summary(done.stdout)["spec"] == "failed"


# ---- the load cap (owner request 2026-12-12): RIGPACK_CI_JOBS or a factory gate run (RCF_NESTED_SANDBOX)

def test_without_a_cap_the_tools_keep_full_speed_and_say_nothing(repo):
    done, calls = repo.run()
    assert done.returncode == 0, done.stdout
    assert "load cap" not in done.stdout
    assert any("pytest tools/tests -q -n auto " in c for c in calls)
    assert not any("--maxWorkers" in c for c in calls)


def test_a_cap_limits_every_tool_and_reaches_the_build_environment(repo):
    repo.hook("""
case "$line" in
  "cargo test --workspace") echo "env $CARGO_BUILD_JOBS $RUST_TEST_THREADS $npm_config_workspace_concurrency" >> "$STUB_DIR/env" ;;
esac
""")
    done, calls = repo.run(RIGPACK_CI_JOBS="2")
    assert done.returncode == 0, done.stdout
    assert "load cap: 2 workers per tool, later steps one after another" in done.stdout
    assert any("pytest tools/tests -q -n 2 " in c for c in calls)
    assert not any("-n auto" in c for c in calls)
    assert "pnpm -r test --maxWorkers=2" in calls
    assert (repo.stubs / "env").read_text(encoding="utf-8").split() == ["env", "2", "2", "1"]


def test_with_coverage_the_cap_reaches_both_vitest_runs(repo):
    done, calls = repo.run("--coverage", RIGPACK_CI_JOBS="3")
    for package in ("rigpack-js", "rigpack-ui"):
        assert any(c.startswith(f"pnpm --filter {package} exec vitest run --coverage") and c.endswith("--maxWorkers=3")
                   for c in calls), package


def test_under_a_cap_the_later_steps_run_one_after_another(repo):
    # the fixtures step fails unless the tool tests, registered before it, have ended
    repo.hook("""
case "$line" in
  *"pytest tools/tests"*) sleep 0.5; touch "$STUB_DIR/tools-done" ;;
  *make_fixtures.py*) [ -f "$STUB_DIR/tools-done" ] || exit 9 ;;
esac
""")
    done, _ = repo.run(RIGPACK_CI_JOBS="1")
    assert done.returncode == 0, done.stdout
    assert all(result != "failed" for result in summary(done.stdout).values())


@pytest.mark.parametrize("gate", ["RCF_GATE_CHECK", "RCF_NESTED_SANDBOX"])
def test_a_factory_gate_run_caps_at_half_the_cores_without_a_setting(repo, gate):
    done, _ = repo.run(**{gate: "1"})
    assert done.returncode == 0, done.stdout
    cap = int(re.search(r"load cap: (\d+) workers per tool", done.stdout).group(1))
    assert cap >= 1 and cap <= max(1, (os.cpu_count() or 2) // 2)


@pytest.mark.parametrize("value", ["0", "two", "-1", "2.5"])
@pytest.mark.parametrize("name,extra", [("RIGPACK_CI_JOBS", {}), ("RCF_CHECK_JOBS", {"RCF_GATE_CHECK": "1"})])
def test_a_cap_that_is_not_a_positive_whole_number_is_refused(repo, value, name, extra):
    done, calls = repo.run(**{name: value, **extra})
    assert done.returncode == 2
    assert f"{name} must be a positive whole number" in done.stderr
    assert calls == []


def test_a_gate_run_takes_the_factory_cap_and_the_own_setting_wins(repo):
    done, _ = repo.run(RCF_GATE_CHECK="1", RCF_CHECK_JOBS="3")
    assert "load cap: 3 workers per tool" in done.stdout
    done, _ = repo.run(RCF_GATE_CHECK="1", RCF_CHECK_JOBS="3", RIGPACK_CI_JOBS="2")
    assert "load cap: 2 workers per tool" in done.stdout


def test_the_factory_cap_alone_outside_a_gate_run_changes_nothing(repo):
    done, _ = repo.run(RCF_CHECK_JOBS="3")
    assert "load cap" not in done.stdout


# ---- the requirements (OpenSpec, ADR 0051): a text check inside the javascript step

VALIDATE = "pnpm --silent --filter rigpack-reqs run reqs validate --all --strict --no-interactive"
VALIDATE_ARCHIVED = "pnpm --silent --filter rigpack-reqs run reqs validate --archived --no-interactive"


def add_capability(repo):
    folder = repo.root / "openspec" / "specs" / "toy"
    folder.mkdir(parents=True)
    (folder / "spec.md").write_text("# toy Specification\n", encoding="utf-8")


def test_the_requirements_are_validated_after_the_install_and_before_the_build(repo):
    add_capability(repo)
    done, calls = repo.run()
    assert done.returncode == 0, done.stdout + done.stderr
    assert calls.count(VALIDATE) == 1 and calls.count(VALIDATE_ARCHIVED) == 1
    assert calls.index("pnpm install --frozen-lockfile") < calls.index(VALIDATE) < calls.index(VALIDATE_ARCHIVED)
    assert calls.index(VALIDATE_ARCHIVED) < calls.index("pnpm -r build")
    assert summary(done.stdout)["javascript"] == "ran"


def test_the_requirements_check_runs_with_telemetry_off(repo):
    add_capability(repo)
    repo.hook('case "$line" in "pnpm --silent --filter rigpack-reqs run reqs"*) echo "env $OPENSPEC_TELEMETRY $DO_NOT_TRACK" >> "$STUB_DIR/env" ;; esac\n')
    done, _ = repo.run()
    assert done.returncode == 0, done.stdout
    assert set((repo.stubs / "env").read_text(encoding="utf-8").splitlines()) == {"env 0 1"}


@pytest.mark.parametrize("extra", [[], ["--integration"], ["--coverage"]])
def test_the_switch_skips_the_requirements_check(repo, extra):
    add_capability(repo)
    done, calls = repo.run(SWITCH, *extra)
    assert done.returncode == 0, done.stdout + done.stderr
    assert not any("openspec" in c for c in calls)
    assert f"skipped: requirements: {SWITCH}" in block(done.stdout, "javascript")
    assert summary(done.stdout)["javascript"] == "ran"  # the rest of the step still runs
    assert "pnpm install --frozen-lockfile" in calls


def test_without_a_capability_the_requirements_check_is_skipped_with_a_note(repo):
    (repo.root / "openspec" / "specs").mkdir(parents=True)  # the folder with its .gitkeep is not a capability
    (repo.root / "openspec" / "specs" / ".gitkeep").write_text("", encoding="utf-8")
    done, calls = repo.run()
    assert done.returncode == 0, done.stdout + done.stderr
    assert not any("openspec" in c for c in calls)
    assert "skipped: requirements: no capability in openspec/specs yet" in block(done.stdout, "javascript")
    assert "pnpm -r build" in calls


def test_a_failing_requirements_check_fails_the_step_and_the_run_before_the_build(repo):
    add_capability(repo)
    repo.hook('case "$line" in "pnpm --silent --filter rigpack-reqs run reqs validate --all"*) echo "invalid" >&2; exit 4 ;; esac\n')
    done, calls = repo.run()
    assert done.returncode == 4
    assert summary(done.stdout)["javascript"] == "failed"
    assert "invalid" in block(done.stdout, "javascript")
    assert "pnpm -r build" not in calls and VALIDATE_ARCHIVED not in calls
    assert "all steps done" not in done.stdout


def test_a_failing_archive_validation_fails_the_run(repo):
    add_capability(repo)
    repo.hook('case "$line" in "pnpm --silent --filter rigpack-reqs run reqs validate --archived"*) exit 3 ;; esac\n')
    done, calls = repo.run()
    assert done.returncode == 3
    assert "pnpm -r build" not in calls


# the two browser tests of the integration tier (R1.8): a Playwright server, a local Chromium, or a skip
BROWSER_JS = "browser tier (rigpack-js)"
BROWSER_UI = "UI end-to-end test (rigpack-ui)"
NO_CHROMIUM = 'case "$line" in *existsSync*) exit 1 ;; esac\n'
NO_SERVER = 'case "$line" in *chromium.connect*) exit 1 ;; esac\n'
ENDPOINT = "ws://127.0.0.1:3999/"


def browser_calls(calls):
    return [c for c in calls if "test:browser" in c or "test:e2e" in c]


def test_without_integration_the_summary_has_no_browser_line_and_ci_does_not_fail(repo):
    repo.hook(NO_CHROMIUM)
    done, calls = repo.run(CI="true")
    assert done.returncode == 0, done.stdout
    assert BROWSER_JS not in summary(done.stdout) and BROWSER_UI not in summary(done.stdout)
    assert not browser_calls(calls)


def test_with_a_local_chromium_both_tests_run_and_the_summary_says_ran(repo):
    done, calls = repo.run("--integration")
    assert done.returncode == 0, done.stdout
    assert browser_calls(calls) == ["pnpm --filter rigpack-js run test:browser", "pnpm --filter rigpack-ui run test:e2e"]
    rows = summary(done.stdout)
    assert rows[BROWSER_JS] == "ran" and rows[BROWSER_UI] == "ran"
    assert rows["javascript"] == "ran"
    assert list(rows)[-3:] == ["javascript", BROWSER_JS, BROWSER_UI]


def test_without_a_browser_both_lines_say_skipped_and_the_notes_name_both_ways(repo):
    repo.hook(NO_CHROMIUM)
    done, calls = repo.run("--integration")
    assert done.returncode == 0, done.stdout
    assert not browser_calls(calls)
    rows = summary(done.stdout)
    assert rows[BROWSER_JS] == "skipped" and rows[BROWSER_UI] == "skipped"
    text = block(done.stdout, "javascript")
    assert text.count("just browser-tier") == 2 and text.count("PW_TEST_CONNECT_WS_ENDPOINT") == 2
    assert text.count("just browser-server") == 2


def test_with_ci_set_a_skipped_browser_test_fails_the_javascript_step(repo):
    repo.hook(NO_CHROMIUM)
    done, calls = repo.run("--integration", CI="true")
    assert done.returncode == 1 and "all steps done" not in done.stdout
    rows = summary(done.stdout)
    assert rows["javascript"] == "failed"
    assert rows[BROWSER_JS] == "skipped" and rows[BROWSER_UI] == "skipped"
    text = block(done.stdout, "javascript")
    assert "browser tier" in text and "UI end-to-end test" in text and "just browser-server" in text


def test_an_empty_ci_variable_is_not_set(repo):
    repo.hook(NO_CHROMIUM)
    done, _ = repo.run("--integration", CI="")
    assert done.returncode == 0, done.stdout


def test_with_an_endpoint_both_tests_run_after_one_server_check_and_no_local_chromium_is_checked(repo):
    repo.hook(NO_CHROMIUM)
    done, calls = repo.run("--integration", CI="true", PW_TEST_CONNECT_WS_ENDPOINT=ENDPOINT)
    assert done.returncode == 0, done.stdout
    assert not any("existsSync" in c for c in calls)
    check = [i for i, c in enumerate(calls) if "chromium.connect" in c]
    runs = [i for i, c in enumerate(calls) if "test:browser" in c or "test:e2e" in c]
    assert len(check) == 1 and len(runs) == 2 and check[0] < runs[0]
    rows = summary(done.stdout)
    assert rows[BROWSER_JS] == "ran" and rows[BROWSER_UI] == "ran"


def test_an_endpoint_without_a_server_fails_with_the_endpoint_and_the_version_and_skips_nothing(repo):
    manifest = repo.root / "packages" / "rigpack-js" / "package.json"
    manifest.parent.mkdir(parents=True)
    manifest.write_text('{\n  "devDependencies": {\n    "@vitest/browser-playwright": "5.0.0",\n    "playwright": "9.8.7"\n  }\n}\n', encoding="utf-8")
    repo.hook(NO_SERVER)
    done, calls = repo.run("--integration", PW_TEST_CONNECT_WS_ENDPOINT=ENDPOINT)
    assert done.returncode == 1
    text = block(done.stdout, "javascript")
    assert ENDPOINT in text and "Playwright 9.8.7" in text and "just browser-server" in text
    assert "no browser" not in text
    assert not browser_calls(calls)
    rows = summary(done.stdout)
    assert rows["javascript"] == "failed"
    assert rows[BROWSER_JS] == "failed" and rows[BROWSER_UI] == "failed"  # neither one is reported as skipped


def test_a_failed_browser_test_is_reported_failed(repo):
    repo.hook('case "$line" in *test:e2e*) exit 5 ;; esac\n')
    done, calls = repo.run("--integration")
    assert done.returncode != 0
    rows = summary(done.stdout)
    assert rows[BROWSER_JS] == "ran" and rows[BROWSER_UI] == "failed" and rows["javascript"] == "failed"


def test_a_skipped_javascript_step_makes_both_lines_skipped(repo):
    (repo.stubs / "wasm-pack").unlink()
    done, _ = repo.run("--integration", CI="true")
    assert done.returncode == 0, done.stdout
    rows = summary(done.stdout)
    assert rows["javascript"] == "skipped"
    assert rows[BROWSER_JS] == "skipped" and rows[BROWSER_UI] == "skipped"
