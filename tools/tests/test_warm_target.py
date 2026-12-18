"""Unit tier: the warm target copy (tools/warm_target.py), with fake runners and small temporary folders."""
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import threading

import pytest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import warm_target as wt  # noqa: E402

GIT = shutil.which("git")
pytestmark = pytest.mark.skipif(
    sys.platform == "win32" or GIT is None or (hasattr(os, "geteuid") and os.geteuid() == 0),
    reason="needs git and file modes; a root user ignores write bits",
)

TOOLCHAIN = 'channel = "1.2.3"\n'


def git(cwd, *args):
    subprocess.run([GIT, "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", *args],
                   cwd=cwd, check=True, capture_output=True)


def make_repo(base, name="repo", lock="lock-a\n", toolchain=TOOLCHAIN):
    repo = base / name
    repo.mkdir()
    (repo / "Cargo.lock").write_text(lock, encoding="utf-8")
    (repo / "rust-toolchain.toml").write_text("[toolchain]\n" + toolchain, encoding="utf-8")
    git(repo, "init", "-q", "-b", "main")
    git(repo, "add", ".")
    git(repo, "commit", "-q", "-m", "init")
    return repo


def build_runner(calls=None):
    def run(cmd, cwd=None, env=None):
        if calls is not None:
            calls.append(cmd)
        out = pathlib.Path(env["CARGO_TARGET_DIR"])
        (out / "debug" / "deps").mkdir(parents=True, exist_ok=True)
        (out / "debug" / "deps" / "libx.rlib").write_bytes(b"x" * 10)
        return 0
    return run


def clone_runner(cmd, cwd=None, env=None):
    assert cmd[:4] == ["cp", "-c", "-R", "-p"]
    shutil.copytree(cmd[4], cmd[5])
    return 0


def snapshot(path):
    out = {}
    for current, dirs, files in os.walk(path):
        for name in dirs + files:
            p = os.path.join(current, name)
            st = os.lstat(p)
            out[os.path.relpath(p, path)] = (st.st_mode, st.st_size, st.st_mtime_ns)
    return out


@pytest.fixture
def world(tmp_path):
    repo = make_repo(tmp_path)
    warm = tmp_path / "warm"
    yield repo, warm, {"RIGPACK_WARM_TARGET": str(warm), "PATH": os.environ.get("PATH", "")}
    if warm.exists():
        wt.make_writable(warm)


def refreshed(world):
    repo, warm, env = world
    wt.refresh(repo, env, build_runner())
    return repo, warm, env


def test_refresh_writes_stamp_and_removes_write_bits(world):
    repo, warm, env = world
    stamp = wt.refresh(repo, env, build_runner())
    commit = subprocess.run([GIT, "rev-parse", "HEAD"], cwd=repo, capture_output=True, text=True,
                            encoding="utf-8").stdout.strip()
    assert stamp == {"commit": commit, "cargo_lock_sha256": hashlib.sha256(b"lock-a\n").hexdigest(), "toolchain": "1.2.3"}
    assert wt.read_stamp(warm) == stamp
    for current, dirs, files in os.walk(warm):
        for p in [current] + [os.path.join(current, n) for n in dirs + files]:
            assert os.lstat(p).st_mode & 0o222 == 0, p


def test_refresh_replaces_a_read_only_old_copy(world):
    repo, warm, env = refreshed(world)
    calls = []
    wt.refresh(repo, env, build_runner(calls))
    assert len(calls) == len(wt.BUILD_COMMANDS)
    assert wt.read_stamp(warm) is not None


def test_refresh_refusals(world, tmp_path):
    repo, warm, env = world
    with pytest.raises(wt.WarmError, match="not set"):
        wt.refresh(repo, {}, build_runner())
    with pytest.raises(wt.WarmError, match="outside the repository"):
        wt.refresh(repo, {"RIGPACK_WARM_TARGET": str(repo / "target")}, build_runner())
    with pytest.raises(wt.WarmError, match="outside the repository"):
        wt.refresh(repo, {"RIGPACK_WARM_TARGET": str(tmp_path)}, build_runner())
    (repo / "dirty.txt").write_text("x", encoding="utf-8")
    with pytest.raises(wt.WarmError, match="dirty"):
        wt.refresh(repo, env, build_runner())
    (repo / "dirty.txt").unlink()
    git(repo, "checkout", "-q", "-b", "side")
    (repo / "f.txt").write_text("x", encoding="utf-8")
    git(repo, "add", ".")
    git(repo, "commit", "-q", "-m", "side")
    with pytest.raises(wt.WarmError, match="not on main"):
        wt.refresh(repo, env, build_runner())
    assert not warm.exists()


def test_refresh_fails_when_the_build_fails(world):
    repo, warm, env = world
    with pytest.raises(wt.WarmError, match="build failed"):
        wt.refresh(repo, env, lambda cmd, cwd=None, env=None: 1)


def test_refresh_not_a_git_checkout(tmp_path):
    folder = tmp_path / "plain"
    folder.mkdir()
    with pytest.raises(wt.WarmError):
        wt.refresh(folder, {"RIGPACK_WARM_TARGET": str(tmp_path / "w")}, build_runner())


def test_stamp_helpers(tmp_path):
    with pytest.raises(wt.WarmError):
        wt.lock_hash(tmp_path)
    with pytest.raises(wt.WarmError):
        wt.toolchain(tmp_path)
    (tmp_path / "rust-toolchain.toml").write_text("[toolchain]\n", encoding="utf-8")
    with pytest.raises(wt.WarmError):
        wt.toolchain(tmp_path)
    assert wt.read_stamp(tmp_path) is None
    (tmp_path / wt.STAMP_NAME).write_text("not json", encoding="utf-8")
    assert wt.read_stamp(tmp_path) is None
    (tmp_path / wt.STAMP_NAME).write_text("[1]", encoding="utf-8")
    assert wt.read_stamp(tmp_path) is None


def test_seed_clones_and_makes_the_clone_writable(world, tmp_path):
    _, warm, env = refreshed(world)
    work = make_repo(tmp_path, "work")
    before = snapshot(warm)
    cloned, note = wt.seed(work, env, clone_runner, "darwin")
    assert cloned, note
    target = work / "target"
    assert (target / "debug" / "deps" / "libx.rlib").is_file()
    assert not (target / wt.STAMP_NAME).exists()
    for current, dirs, files in os.walk(target):
        for p in [current] + [os.path.join(current, n) for n in dirs + files]:
            assert os.lstat(p).st_mode & 0o200, p
    (target / "new.txt").write_text("ok", encoding="utf-8")
    assert snapshot(warm) == before  # REQ-3: the warm copy is unchanged


def test_seed_notes(world, tmp_path):
    _, warm, env = refreshed(world)
    other_lock = make_repo(tmp_path, "other_lock", lock="lock-b\n")
    other_tc = make_repo(tmp_path, "other_tc", toolchain='channel = "9.9.9"\n')
    cloned, note = wt.seed(other_lock, env, clone_runner, "darwin")
    assert not cloned and "Cargo.lock hash" in note and not (other_lock / "target").exists()
    cloned, note = wt.seed(other_tc, env, clone_runner, "darwin")
    assert not cloned and "toolchain" in note
    ok = make_repo(tmp_path, "ok")
    assert "not set" in wt.seed(ok, {}, clone_runner, "darwin")[1]
    assert "platform" in wt.seed(ok, env, clone_runner, "linux")[1]
    assert "does not exist" in wt.seed(ok, {"RIGPACK_WARM_TARGET": str(tmp_path / "none")}, clone_runner, "darwin")[1]
    empty = tmp_path / "empty"
    empty.mkdir()
    assert "no readable stamp" in wt.seed(ok, {"RIGPACK_WARM_TARGET": str(empty)}, clone_runner, "darwin")[1]
    nolock = tmp_path / "nolock"
    nolock.mkdir()
    assert "Cargo.lock" in wt.seed(nolock, env, clone_runner, "darwin")[1]


def test_seed_never_touches_an_existing_target(world, tmp_path):
    _, warm, env = refreshed(world)
    work = make_repo(tmp_path, "work")
    (work / "target").mkdir()
    (work / "target" / "mine").write_text("keep", encoding="utf-8")
    cloned, note = wt.seed(work, env, clone_runner, "darwin")
    assert not cloned and "already has a target" in note
    assert [p.name for p in (work / "target").iterdir()] == ["mine"]


def test_seed_with_a_failing_or_missing_clone_command(world, tmp_path):
    _, warm, env = refreshed(world)
    work = make_repo(tmp_path, "work")

    def half(cmd, cwd=None, env=None):
        os.makedirs(cmd[5])
        pathlib.Path(cmd[5], "partial").write_text("x", encoding="utf-8")
        return 1

    cloned, note = wt.seed(work, env, half, "darwin")
    assert not cloned and "exit 1" in note and not (work / "target").exists()

    def missing(cmd, cwd=None, env=None):
        raise OSError("no cp")

    cloned, note = wt.seed(work, env, missing, "darwin")
    assert not cloned and "no cp" in note


def test_default_runner(tmp_path):
    assert wt.default_runner([sys.executable, "-c", "pass"]) == 0
    assert wt.default_runner([sys.executable, "-c", "raise SystemExit(3)"]) == 3
    assert wt.default_runner([str(tmp_path / "no-such-program")]) == 127


def test_writes_to_the_warm_copy_fail(world):
    _, warm, _ = refreshed(world)
    before = snapshot(warm)
    deps = warm / "debug" / "deps"
    with pytest.raises(PermissionError):
        (deps / "new.txt").write_text("x", encoding="utf-8")
    with pytest.raises(PermissionError):
        (deps / "libx.rlib").write_bytes(b"changed")
    with pytest.raises(PermissionError):
        (deps / "libx.rlib").unlink()
    assert snapshot(warm) == before


def test_two_seedings_at_once(world, tmp_path):
    _, warm, env = refreshed(world)
    works = [make_repo(tmp_path, "w%d" % i) for i in range(2)]
    before = snapshot(warm)
    results = [None, None]

    def go(i):
        results[i] = wt.seed(works[i], env, clone_runner, "darwin")

    threads = [threading.Thread(target=go, args=(i,)) for i in range(2)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert all(r[0] for r in results), results
    assert snapshot(warm) == before
    assert not list(warm.glob("*.lock")) and not list(warm.glob(".*lock*"))


def test_make_writable_missing_and_symlink(tmp_path):
    wt.make_writable(tmp_path / "missing")
    real = tmp_path / "real"
    real.mkdir()
    link = tmp_path / "link"
    link.symlink_to(real)
    wt.make_writable(link)
    inner = tmp_path / "d"
    inner.mkdir()
    (inner / "l").symlink_to(real)
    wt.make_readonly(inner)
    wt.make_writable(inner)
    assert os.stat(inner).st_mode & 0o200


def test_main(world, tmp_path, capsys):
    repo, warm, env = world
    assert wt.main(["refresh"], env, build_runner(), repo=repo) == 0
    assert "refreshed" in capsys.readouterr().out
    work = make_repo(tmp_path, "work")
    assert wt.main(["seed"], env, clone_runner, "darwin", repo=work) == 0
    assert "cloned" in capsys.readouterr().out
    other = make_repo(tmp_path, "other", lock="x\n")
    assert wt.main(["seed"], env, clone_runner, "darwin", repo=other) == 0
    assert "building cold" in capsys.readouterr().out
    assert wt.main(["clear"], env, repo=repo) == 0
    assert not warm.exists()
    assert wt.main(["clear"], {}, repo=repo) == 1
    assert "not set" in capsys.readouterr().err
    assert wt.main(["refresh"], env, build_runner(), repo=tmp_path) == 1
