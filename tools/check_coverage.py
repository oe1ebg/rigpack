#!/usr/bin/env python3
"""Combine the coverage data of a test run, write the reports and enforce the floors.

Usage: uv run --group dev tools/check_coverage.py [--python] [--rust] [--js] [--floors tools/coverage_floors.json]
       [--lcov coverage/rust.lcov] [--llvm-json coverage/rust.json] [--js-lcov coverage/js/lcov.info] [--ui-lcov coverage/ui/lcov.info]

--python (the default when neither flag is given): reads the parallel data files written under coverage/ by
`coverage run`, writes coverage/python.xml, coverage/html/ and coverage/python.json, prints a table for the files
named in the floors file and exits 1 when any floor is missed.
--rust: reads the lcov file `cargo llvm-cov` wrote (coverage/rust.lcov, one run over the unit and the integration
tier), sums the line coverage of each group in the "rust" section of the floors file and exits 1 when a group is
below its floor, matches no file, or the lcov file is missing. A group with "regions": true must also reach its floor
in region coverage (stable LLVM regions: every short-circuit operand and match arm is a region), read from the JSON
export of the same run (`cargo llvm-cov report --json --output-path coverage/rust.json`). The floors live in
tools/coverage_floors.json (SPEC R16).
--js: reads the lcov files of the two vitest coverage runs (coverage/js/lcov.info of rigpack-js and, with --ui-lcov, coverage/ui/lcov.info
of rigpack-ui; their paths are relative to the package; a missing file fails),
maps the paths to repository paths (`src/api.ts` is packages/rigpack-js/src/api.ts) and applies the groups of the "js"
section of the floors file, in the form of the rust groups (line coverage).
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


def parse_llvm_json(text):
    """Return {path: (covered_regions, total_regions)} from the JSON export of llvm-cov (`cargo llvm-cov report --json`).

    The file summaries are llvm-cov's own: a generic function counts as its best-covered instantiation."""
    out = {}
    for data in json.loads(text).get("data", []):
        for f in data.get("files", []):
            r = f["summary"]["regions"]
            out[f["filename"].replace("\\", "/")] = (r["covered"], r["count"])
    return out


def _matches(rel, patterns):
    return any(fnmatch.fnmatchcase(rel, p) for p in patterns)


def _relative(files, root):
    out = {}
    for name, counts in files.items():
        out[name[len(root):] if name.startswith(root) else name] = counts
    return out


def evaluate_rust(files, groups, root=None, regions=None):
    """Return (rows, failures) for parse_lcov's result and the "rust" floor groups of the floors file.

    A group sums the lines of every file whose repository-relative path matches one of its "include" patterns and
    none of its "exclude" patterns (test modules and test kits are not what the floor is about). A group with
    "regions": true also sums the regions of the same files from `regions` (parse_llvm_json's result) and adds a row
    "<name> regions"; it fails when `regions` is missing or below the floor.
    """
    root = (root or ROOT).as_posix().rstrip("/") + "/"
    rel_files = _relative(files, root)
    rel_regions = _relative(regions or {}, root)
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
        if group.get("regions"):
            known = [f for f in matched if f in rel_regions]
            if len(known) != len(matched):
                failures.append(f"{group['name']}: no region data for {sorted(set(matched) - set(known))}")
                continue
            covered = sum(rel_regions[f][0] for f in known)
            total = sum(rel_regions[f][1] for f in known)
            got = percent(covered, total)
            ok = got >= group["min"]
            rows.append((group["name"] + " regions", len(known), covered, total, got, group["min"], ok))
            if not ok:
                failures.append(f"{group['name']}: region coverage {got:.1f} % < floor {group['min']} %")
    return rows, failures


def run_rust(floors, lcov_path, json_path=None):
    if not lcov_path.exists():
        print(f"check_coverage: {lcov_path} is missing (run tools/ci.sh --coverage so cargo llvm-cov writes it)", file=sys.stderr)
        return 1
    files = parse_lcov(lcov_path.read_text(encoding="utf-8"))
    if not files:
        print(f"check_coverage: {lcov_path} holds no records", file=sys.stderr)
        return 1
    groups = floors["rust"]["floors"]
    regions = None
    if any(g.get("regions") for g in groups):
        json_path = Path(json_path or ROOT / "coverage" / "rust.json")
        if not json_path.exists():
            print(f"check_coverage: {json_path} is missing (tools/ci.sh --coverage writes it with cargo llvm-cov report --json)",
                  file=sys.stderr)
            return 1
        regions = parse_llvm_json(json_path.read_text(encoding="utf-8"))
    rows, failures = evaluate_rust(files, groups, regions=regions)
    print(f"{'group':28} {'files':>5} {'covered':>11} {'got %':>7} {'floor %':>8}")
    for name, n, cov_, tot, got, mn, ok in rows:
        print(f"{name:28} {n:5} {cov_:5}/{tot:<5} {got:7.1f} {mn:8} {'ok' if ok else 'MISSED'}")
    for f in failures:
        print(f"FAIL {f}", file=sys.stderr)
    return 1 if failures else 0


# the package a vitest lcov file belongs to: its paths are relative to the package directory
JS_PACKAGE = "packages/rigpack-js/"
UI_PACKAGE = "packages/rigpack-ui/"


def js_files(files, package=JS_PACKAGE):
    """The lcov records of a vitest run with repository-relative paths (`src/api.ts` becomes packages/rigpack-js/src/api.ts)."""
    return {(n if n.startswith("packages/") else package + n.lstrip("./")): c for n, c in files.items()}


def read_js_lcov(lcov_path, package):
    """The records of one vitest lcov file with repository paths, or None (a message is printed) when it is missing or empty."""
    if not lcov_path.exists():
        print(f"check_coverage: {lcov_path} is missing (tools/ci.sh --coverage writes it with vitest)", file=sys.stderr)
        return None
    files = parse_lcov(lcov_path.read_text(encoding="utf-8"))
    if not files:
        print(f"check_coverage: {lcov_path} holds no records", file=sys.stderr)
        return None
    return js_files(files, package)


def run_js(floors, lcov_path, ui_lcov_path=None):
    """Check the "js" floors from the lcov file of rigpack-js and, when given, that of rigpack-ui (a missing file fails)."""
    files = read_js_lcov(lcov_path, JS_PACKAGE)
    if files is None:
        return 1
    if ui_lcov_path is not None:
        ui_files = read_js_lcov(ui_lcov_path, UI_PACKAGE)
        if ui_files is None:
            return 1
        files = {**files, **ui_files}
    rows, failures = evaluate_rust(files, floors["js"]["floors"])
    print(f"{'group':28} {'files':>5} {'covered':>11} {'got %':>7} {'floor %':>8}")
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
    ap.add_argument("--js", action="store_true", help="check the JavaScript floors from the lcov file of vitest")
    ap.add_argument("--js-lcov", default=str(ROOT / "coverage" / "js" / "lcov.info"))
    ap.add_argument("--ui-lcov", default=str(ROOT / "coverage" / "ui" / "lcov.info"),
                    help="the lcov file of the rigpack-ui run (read with --js)")
    ap.add_argument("--llvm-json", default=str(ROOT / "coverage" / "rust.json"),
                    help="the JSON export of the same run (region counts)")
    args = ap.parse_args(argv)
    floors = json.loads(Path(args.floors).read_text(encoding="utf-8"))
    if args.js:
        return run_js(floors, Path(args.js_lcov), Path(args.ui_lcov))
    if args.rust and not args.python:
        return run_rust(floors, Path(args.lcov), Path(args.llvm_json))
    if args.rust:
        rc = run_rust(floors, Path(args.lcov), Path(args.llvm_json))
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
