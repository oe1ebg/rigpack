#!/usr/bin/env python3
"""Combine the coverage data of a test run, write the reports and enforce the floors.

Usage: uv run --group dev tools/check_coverage.py [--python] [--rust] [--floors tools/coverage_floors.json]

--python (the default when neither flag is given): reads the parallel data files written under coverage/ by
`coverage run`, writes coverage/python.xml, coverage/html/ and coverage/python.json, prints a table for the files
named in the floors file and exits 1 when any floor is missed.
--rust: reads the lcov file `cargo llvm-cov` wrote (coverage/rust.lcov, one run over the unit and the integration
tier), sums the line coverage of each group in the "rust" section of the floors file and exits 1 when a group is
below its floor, matches no file, or the lcov file is missing. The floors live in tools/coverage_floors.json (SPEC R16).
"""
import argparse
import fnmatch
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def coverage(*args):
    return subprocess.run([sys.executable, "-m", "coverage", *args], cwd=ROOT, check=False).returncode


def percent(covered, total):
    return 100.0 if total == 0 else 100.0 * covered / total


def evaluate(report, floors):
    """Return (rows, failures) for coverage's json report and the parsed floors file."""
    files = {k.replace("\\", "/"): v for k, v in report["files"].items()}
    rows, failures = [], []
    for floor in floors["floors"]:
        matched = sorted(f for f in files if fnmatch.fnmatchcase(f, floor["pattern"]))
        if not matched:
            failures.append(f"{floor['pattern']}: no measured file matches (not imported by any test?)")
        for name in matched:
            s = files[name]["summary"]
            if floor["kind"] == "branch":
                total = s["num_statements"] + s.get("num_branches", 0)
                got = percent(s["covered_lines"] + s.get("covered_branches", 0), total)
            else:
                got = percent(s["covered_lines"], s["num_statements"])
            ok = got >= floor["min"]
            rows.append((name, floor["kind"], got, floor["min"], ok))
            if not ok:
                failures.append(f"{name}: {floor['kind']} coverage {got:.1f} % < floor {floor['min']} %")
    return rows, failures


def parse_lcov(text):
    """Return {path: (covered_lines, total_lines)} from lcov text (DA:<line>,<hits> records per SF: block)."""
    files, current, lines = {}, None, {}
    for raw in text.splitlines():
        line = raw.strip()
        if line.startswith("SF:"):
            current, lines = line[3:].replace("\\", "/"), {}
        elif line.startswith("DA:") and current is not None:
            num, _, rest = line[3:].partition(",")
            hits = rest.split(",")[0]
            lines[num] = max(lines.get(num, 0), int(float(hits)))
        elif line == "end_of_record" and current is not None:
            prev = files.get(current, {})
            for num, hits in lines.items():
                prev[num] = max(prev.get(num, 0), hits)
            files[current] = prev
            current = None
    return {name: (sum(1 for h in d.values() if h > 0), len(d)) for name, d in files.items()}


def _matches(rel, patterns):
    return any(fnmatch.fnmatchcase(rel, p) for p in patterns)


def evaluate_rust(files, groups, root=None):
    """Return (rows, failures) for parse_lcov's result and the "rust" floor groups of the floors file.

    A group sums the lines of every file whose repository-relative path matches one of its "include" patterns and
    none of its "exclude" patterns (test modules and test kits are not what the floor is about).
    """
    root = (root or ROOT).as_posix().rstrip("/") + "/"
    rel_files = {}
    for name, counts in files.items():
        rel = name[len(root):] if name.startswith(root) else name
        rel_files[rel] = counts
    rows, failures = [], []
    for group in groups:
        matched = sorted(
            f for f in rel_files
            if _matches(f, group["include"]) and not _matches(f, group.get("exclude", []))
        )
        if not matched:
            failures.append(f"{group['name']}: no measured file matches {group['include']} (lcov paths wrong, or not run?)")
            continue
        covered = sum(rel_files[f][0] for f in matched)
        total = sum(rel_files[f][1] for f in matched)
        got = percent(covered, total)
        ok = got >= group["min"]
        rows.append((group["name"], len(matched), covered, total, got, group["min"], ok))
        if not ok:
            failures.append(f"{group['name']}: line coverage {got:.1f} % < floor {group['min']} %")
    return rows, failures


def run_rust(floors, lcov_path):
    if not lcov_path.exists():
        print(f"check_coverage: {lcov_path} is missing (run tools/ci.sh --coverage so cargo llvm-cov writes it)", file=sys.stderr)
        return 1
    files = parse_lcov(lcov_path.read_text(encoding="utf-8"))
    if not files:
        print(f"check_coverage: {lcov_path} holds no records", file=sys.stderr)
        return 1
    rows, failures = evaluate_rust(files, floors["rust"]["floors"])
    print(f"{'group':28} {'files':>5} {'lines':>11} {'got %':>7} {'floor %':>8}")
    for name, n, cov_, tot, got, mn, ok in rows:
        print(f"{name:28} {n:5} {cov_:5}/{tot:<5} {got:7.1f} {mn:8} {'ok' if ok else 'MISSED'}")
    for f in failures:
        print(f"FAIL {f}", file=sys.stderr)
    return 1 if failures else 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--floors", default=str(ROOT / "tools" / "coverage_floors.json"))
    ap.add_argument("--python", action="store_true", help="check the Python floors (default)")
    ap.add_argument("--rust", action="store_true", help="check the Rust floors from the lcov file")
    ap.add_argument("--lcov", default=str(ROOT / "coverage" / "rust.lcov"))
    args = ap.parse_args(argv)
    floors = json.loads(Path(args.floors).read_text(encoding="utf-8"))
    if args.rust and not args.python:
        return run_rust(floors, Path(args.lcov))
    if args.rust:
        rc = run_rust(floors, Path(args.lcov))
        return max(rc, main_python(floors))
    return main_python(floors)


def main_python(floors):
    cov = ROOT / "coverage"
    coverage("combine", "--quiet")
    if not (cov / ".coverage").exists():
        print("check_coverage: no coverage data (run the tests under `coverage run` first)", file=sys.stderr)
        return 1
    coverage("xml", "-o", str(cov / "python.xml"), "--quiet")
    coverage("html", "-d", str(cov / "html"), "--quiet")
    coverage("json", "-o", str(cov / "python.json"), "--quiet")
    report = json.loads((cov / "python.json").read_text(encoding="utf-8"))
    rows, failures = evaluate(report, floors)
    print(f"{'file':40} {'kind':7} {'got %':>7} {'floor %':>8}")
    for name, kind, got, mn, ok in rows:
        print(f"{name:40} {kind:7} {got:7.1f} {mn:8} {'ok' if ok else 'MISSED'}")
    print(f"total (all measured files): {report['totals']['percent_covered']:.1f} %")
    for f in failures:
        print(f"FAIL {f}", file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
