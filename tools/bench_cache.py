#!/usr/bin/env python3
"""Benchmark of the warm target clone (run by hand, on an idle machine, in a dedicated worktree).

Measures two variants on one commit: today (cold target) and A (target seeded from the warm copy that RIGPACK_WARM_TARGET
names). For each it runs the cold unit check (`tools/ci.sh`) and the cold coverage check (`tools/ci.sh --coverage`) three
times, and reads the disk use of the target after the unit check. It prints a Markdown table. B (sccache) was dropped
by the owner and is not measured.

The tool deletes `<workdir>/target` before every run. Use a worktree that holds nothing you need.
"""
from __future__ import annotations

import argparse
import os
import pathlib
import re
import shutil
import statistics
import subprocess
import sys
import time

RUNS = 3
DEFAULT_MAX_LOAD = 2.0
FINISHED = re.compile(r"^\s*Finished\b.*\bin\s+(?:(\d+)m\s*)?([0-9]+(?:\.[0-9]+)?)s\s*$", re.MULTILINE)


class BenchError(Exception):
    """A refusal or a failed run, with the message for the user."""


def compile_seconds(log):
    """The sum of the times in cargo's `Finished ... in 12.3s` (or `1m 02s`) lines."""
    return sum(int(m.group(1) or 0) * 60 + float(m.group(2)) for m in FINISHED.finditer(log))


def disk_bytes(path):
    """Blocks in use under `path` (a clone shares blocks, but `du` counts them like this too)."""
    total = 0
    for current, dirs, files in os.walk(path):
        for name in files:
            try:
                info = os.lstat(os.path.join(current, name))
            except OSError:
                continue
            blocks = getattr(info, "st_blocks", None)
            total += info.st_size if blocks is None else blocks * 512
    return total


def real_runner(cmd, cwd, env):
    """Run a command: (return code, whole output, seconds)."""
    start = time.perf_counter()
    done = subprocess.run(cmd, cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                          encoding="utf-8", errors="replace")
    return done.returncode, done.stdout + done.stderr, time.perf_counter() - start


def measure(workdir, variant_env, runner, disk, runs=RUNS):
    """Per run, one dict of unit, coverage, compile and disk."""
    workdir = pathlib.Path(workdir)
    results = {"unit": [], "coverage": [], "compile": [], "disk": []}
    for _ in range(runs):
        for kind, args in (("unit", []), ("coverage", ["--coverage"])):
            target = workdir / "target"
            if target.exists():
                shutil.rmtree(target)
            rc, output, seconds = runner(["tools/ci.sh", *args], str(workdir), variant_env)
            if rc != 0:
                raise BenchError("tools/ci.sh " + " ".join(args) + " failed (exit " + str(rc) + ")")
            results[kind].append(seconds)
            if kind == "unit":
                results["compile"].append(compile_seconds(output))
                results["disk"].append(disk(target))
    return results


def _cell(values, fmt):
    return " / ".join(fmt(v) for v in values) + " (median " + fmt(statistics.median(values)) + ")"


def _seconds(v):
    return "%.1f s" % v


def _megabytes(v):
    return "%.0f MB" % (v / 1e6)


def table(today, a):
    rows = ["| variant | unit | coverage | compile (unit) | disk use |", "|---|---|---|---|---|"]
    for name, data in (("today (cold target)", today), ("A (warm clone)", a)):
        rows.append("| %s | %s | %s | %s | %s |" % (
            name, _cell(data["unit"], _seconds), _cell(data["coverage"], _seconds),
            _cell(data["compile"], _seconds), _cell(data["disk"], _megabytes)))
    rows.append("| B (sccache) | not measured: the owner dropped B | | | |")
    return "\n".join(rows)


def verdict(today, a):
    before = statistics.median(today["compile"])
    after = statistics.median(a["compile"])
    halves = after <= before / 2
    return "A %s the median cold compile time of the unit check: %.1f s -> %.1f s" % (
        "halves" if halves else "does not halve", before, after)


def main(argv=None, runner=real_runner, load=None, disk=disk_bytes, env=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--workdir", required=True, help="a worktree of the commit to measure; its target is deleted")
    parser.add_argument("--max-load", type=float, default=DEFAULT_MAX_LOAD, help="refuse above this 1-minute load average")
    args = parser.parse_args(argv)
    env = dict(os.environ if env is None else env)
    warm = env.get("RIGPACK_WARM_TARGET", "")
    try:
        current = os.getloadavg()[0] if load is None else load
    except (AttributeError, OSError):
        current = 0.0
    if current > args.max_load:
        print("error: the 1-minute load average is %.2f, above the threshold %.2f (--max-load); wait for an idle machine"
              % (current, args.max_load), file=sys.stderr)
        return 1
    if not warm:
        print("error: RIGPACK_WARM_TARGET is not set; refresh the warm copy first (docs/DEVELOPMENT.md)", file=sys.stderr)
        return 1
    today_env = {k: v for k, v in env.items() if k != "RIGPACK_WARM_TARGET"}
    try:
        today = measure(args.workdir, today_env, runner, disk)
        a = measure(args.workdir, env, runner, disk)
    except BenchError as error:
        print("error: " + str(error), file=sys.stderr)
        return 1
    print(table(today, a))
    print()
    print(verdict(today, a))
    return 0


if __name__ == "__main__":
    sys.exit(main())
