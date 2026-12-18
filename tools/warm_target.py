#!/usr/bin/env python3
"""A warm, read-only copy of a cargo target folder that a new worktree is seeded from (local trial, off by default).

RIGPACK_WARM_TARGET names the folder, outside the repository. Commands:

  refresh [--main NAME]          build the warm copy from a clean checkout of a main commit, write the stamp, then remove
                                 every write bit (run by hand, outside any sandbox)
  seed                           called by tools/ci.sh: when the worktree has no target folder and the stamp matches,
                                 clone the warm copy into it (APFS `cp -c`); otherwise print the reason and build cold
  clear                          remove the warm copy

The seeding never writes into the warm copy and takes no lock there. Read-only modes are a guard against accidents,
not a sandbox guarantee (docs/DEVELOPMENT.md).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import stat
import subprocess
import sys

VARIABLE = "RIGPACK_WARM_TARGET"
STAMP_NAME = "warm-stamp.json"
BUILD_COMMANDS = (
    ["cargo", "test", "--workspace", "--no-run"],
    ["cargo", "test", "-p", "rigpack-io", "--features", "usb", "--no-run"],
    ["cargo", "clippy", "--workspace", "--all-targets", "--all-features"],
)


class WarmError(Exception):
    """A refusal or a failure, with the message for the user."""


def repo_root():
    return pathlib.Path(__file__).resolve().parents[1]


def lock_hash(repo):
    lock = pathlib.Path(repo) / "Cargo.lock"
    if not lock.is_file():
        raise WarmError("no Cargo.lock in " + str(repo))
    return hashlib.sha256(lock.read_bytes()).hexdigest()


def toolchain(repo):
    path = pathlib.Path(repo) / "rust-toolchain.toml"
    if not path.is_file():
        raise WarmError("no rust-toolchain.toml in " + str(repo))
    match = re.search(r'^\s*channel\s*=\s*"([^"]+)"', path.read_text(encoding="utf-8"), re.MULTILINE)
    if not match:
        raise WarmError("rust-toolchain.toml names no channel")
    return match.group(1)


def make_writable(path):
    """Add the owner write bit to a folder and everything in it (symbolic links are left alone)."""
    path = pathlib.Path(path)
    if not path.exists() and not path.is_symlink():
        return
    if path.is_symlink():
        return
    # top-down: a folder must be writable before its entries are changed, and listable to be walked
    os.chmod(path, os.stat(path).st_mode | stat.S_IWUSR | stat.S_IRUSR | stat.S_IXUSR)
    for current, dirs, files in os.walk(path):
        for name in dirs + files:
            entry = os.path.join(current, name)
            if os.path.islink(entry):
                continue
            mode = os.stat(entry).st_mode
            extra = stat.S_IWUSR | (stat.S_IRUSR | stat.S_IXUSR if os.path.isdir(entry) else 0)
            os.chmod(entry, mode | extra)


def make_readonly(path):
    """Remove every write bit from a folder and everything in it, files first (symbolic links are left alone)."""
    path = pathlib.Path(path)
    mask = ~(stat.S_IWUSR | stat.S_IWGRP | stat.S_IWOTH)
    for current, dirs, files in os.walk(path, topdown=False):
        for name in files + dirs:
            entry = os.path.join(current, name)
            if not os.path.islink(entry):
                os.chmod(entry, os.stat(entry).st_mode & mask)
        os.chmod(current, os.stat(current).st_mode & mask)


def stamp_of(repo, commit):
    return {"commit": commit, "cargo_lock_sha256": lock_hash(repo), "toolchain": toolchain(repo)}


def read_stamp(warm):
    path = pathlib.Path(warm) / STAMP_NAME
    if not path.is_file():
        return None
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return data if isinstance(data, dict) else None


def default_runner(cmd, cwd=None, env=None):
    """Run a command; the return code. Missing programs count as a failure (127)."""
    try:
        return subprocess.run(cmd, cwd=cwd, env=env, stdin=subprocess.DEVNULL).returncode
    except OSError:
        return 127


def _git(repo, *args):
    done = subprocess.run(["git", *args], cwd=repo, capture_output=True, text=True, encoding="utf-8")
    return done.returncode, done.stdout.strip()


def warm_dir(env):
    value = env.get(VARIABLE, "")
    if not value:
        raise WarmError(VARIABLE + " is not set")
    return pathlib.Path(value).expanduser().resolve()


def _outside(warm, repo):
    repo = pathlib.Path(repo).resolve()
    return warm != repo and repo not in warm.parents and warm not in repo.parents


def refresh(repo, env, runner=default_runner, main="main"):
    """Build the warm copy from the clean checkout `repo`, whose HEAD is on `main`. Returns the stamp."""
    warm = warm_dir(env)
    repo = pathlib.Path(repo).resolve()
    if not _outside(warm, repo):
        raise WarmError(VARIABLE + " must name a folder outside the repository: " + str(warm))
    rc, status = _git(repo, "status", "--porcelain")
    if rc != 0:
        raise WarmError("git status failed in " + str(repo))
    if status:
        raise WarmError("the checkout is dirty; refresh builds from a clean checkout")
    rc, commit = _git(repo, "rev-parse", "HEAD")
    if rc != 0 or not commit:
        raise WarmError("cannot read HEAD")
    on_main = False
    for ref in (main, "origin/" + main):
        if _git(repo, "merge-base", "--is-ancestor", commit, ref)[0] == 0:
            on_main = True
            break
    if not on_main:
        raise WarmError("HEAD " + commit[:12] + " is not on " + main)
    stamp = stamp_of(repo, commit)
    if warm.exists():
        make_writable(warm)  # the old copy is read-only; it must be writable to be replaced
        shutil.rmtree(warm)
    warm.mkdir(parents=True)
    build_env = dict(env, CARGO_TARGET_DIR=str(warm))
    for cmd in BUILD_COMMANDS:
        if runner(cmd, cwd=str(repo), env=build_env) != 0:
            raise WarmError("the build failed: " + " ".join(cmd))
    (warm / STAMP_NAME).write_text(json.dumps(stamp, indent=2) + "\n", encoding="utf-8")
    make_readonly(warm)
    return stamp


def seed(repo, env, runner=default_runner, system=None):
    """Clone the warm copy into repo/target. Returns (cloned, note); a note says why the run builds cold."""
    repo = pathlib.Path(repo)
    system = sys.platform if system is None else system
    try:
        warm = warm_dir(env)
    except WarmError as error:
        return False, str(error)
    target = repo / "target"
    if target.exists() or target.is_symlink():
        return False, "the worktree already has a target folder; it is left as it is"
    if system != "darwin":
        return False, "no clone support on this platform (APFS clone, macOS only)"
    if not warm.is_dir():
        return False, "the warm copy " + str(warm) + " does not exist"
    stamp = read_stamp(warm)
    if stamp is None:
        return False, "the warm copy has no readable stamp"
    try:
        have = {"cargo_lock_sha256": lock_hash(repo), "toolchain": toolchain(repo)}
    except WarmError as error:
        return False, str(error)
    for key, label in (("cargo_lock_sha256", "Cargo.lock hash"), ("toolchain", "toolchain")):
        if stamp.get(key) != have[key]:
            return False, "the " + label + " differs from the stamp of the warm copy"
    try:
        rc = runner(["cp", "-c", "-R", "-p", str(warm), str(target)])
    except OSError as error:
        rc, note = 127, str(error)
    else:
        note = "the clone command failed (exit " + str(rc) + ")"
    if rc != 0:
        if target.exists():  # only a folder that this call made
            make_writable(target)
            shutil.rmtree(target, ignore_errors=True)
        return False, note
    make_writable(target)  # the clone only; the warm copy is not touched
    (target / STAMP_NAME).unlink(missing_ok=True)  # the stamp belongs to the warm copy, not to a target
    return True, "target cloned from the warm copy (commit " + str(stamp.get("commit", "?"))[:12] + ")"


def clear(env):
    warm = warm_dir(env)
    if warm.exists():
        make_writable(warm)
        shutil.rmtree(warm)
    return warm


def main(argv=None, env=None, runner=default_runner, system=None, repo=None):
    env = os.environ if env is None else env
    repo = repo_root() if repo is None else repo
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("command", choices=("refresh", "seed", "clear"))
    parser.add_argument("--main", default="main", help="the name of the main branch (default main)")
    args = parser.parse_args(argv)
    try:
        if args.command == "refresh":
            stamp = refresh(repo, env, runner, args.main)
            print("warm target refreshed: " + json.dumps(stamp))
        elif args.command == "clear":
            print("warm target removed: " + str(clear(env)))
        else:
            cloned, note = seed(repo, env, runner, system)
            print(("warm target: " if cloned else "warm target: no clone, building cold: ") + note)
    except WarmError as error:
        print("error: " + str(error), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
