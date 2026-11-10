"""Unit tier for the Rust half of tools/check_coverage.py: lcov parsing and floor logic on a synthetic lcov."""
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import check_coverage as C  # noqa: E402

ROOT = pathlib.Path("/repo")
LCOV = """TN:
SF:/repo/crates/rigpack-codec/src/format/a.rs
DA:1,1
DA:2,0
DA:3,5
DA:3,0
end_of_record
SF:/repo/crates/rigpack-codec/src/format/sub/build.rs
DA:1,1
DA:2,1
end_of_record
SF:/repo/crates/rigpack-codec/src/format/a_tests.rs
DA:1,0
end_of_record
SF:/repo/crates/rigpack-codec/src/check/mod.rs
DA:1,1
DA:2,0
end_of_record
SF:/repo/crates/rigpack-codec/src/check/testkit.rs
DA:1,0
end_of_record
"""
GROUPS = [
    {"name": "format", "include": ["crates/rigpack-codec/src/format/*.rs", "crates/rigpack-codec/src/format/*/*.rs"], "exclude": ["*_tests.rs"], "min": 80},
    {"name": "check", "include": ["crates/rigpack-codec/src/check/*.rs"], "exclude": ["*/testkit.rs"], "min": 40},
]


def test_parse_lcov_takes_the_max_hits_per_line():
    files = C.parse_lcov(LCOV)
    assert files["/repo/crates/rigpack-codec/src/format/a.rs"] == (2, 3)
    assert files["/repo/crates/rigpack-codec/src/check/mod.rs"] == (1, 2)


def test_groups_sum_lines_and_honour_excludes():
    rows, failures = C.evaluate_rust(C.parse_lcov(LCOV), GROUPS, root=ROOT)
    by = {r[0]: r for r in rows}
    assert by["format"][1:4] == (2, 4, 5)       # a.rs + sub/build.rs, not a_tests.rs
    assert by["check"][1:4] == (1, 1, 2)
    assert failures == []


def test_floor_missed_and_unmatched_group_fail():
    groups = [dict(GROUPS[0], min=90), {"name": "none", "include": ["nothing/*.rs"], "min": 1}]
    _, failures = C.evaluate_rust(C.parse_lcov(LCOV), groups, root=ROOT)
    assert any("format" in f and "< floor 90" in f for f in failures)
    assert any("no measured file" in f for f in failures)


def test_empty_group_total_counts_as_full():
    rows, failures = C.evaluate_rust({"/repo/x/y.rs": (0, 0)}, [{"name": "g", "include": ["x/*.rs"], "min": 90}], root=ROOT)
    assert rows[0][4] == 100.0 and failures == []


def _floors(tmp_path):
    f = tmp_path / "floors.json"
    f.write_text(json.dumps({"rust": {"floors": GROUPS}}), encoding="utf-8")
    return json.loads(f.read_text(encoding="utf-8"))


def test_missing_lcov_fails_clearly(tmp_path, capsys):
    assert C.run_rust(_floors(tmp_path), tmp_path / "rust.lcov") == 1
    assert "is missing" in capsys.readouterr().err


def test_empty_lcov_fails(tmp_path, capsys):
    p = tmp_path / "rust.lcov"
    p.write_text("", encoding="utf-8")
    assert C.run_rust(_floors(tmp_path), p) == 1
    assert "no records" in capsys.readouterr().err


def test_run_rust_reports_missed_floor(tmp_path, capsys):
    p = tmp_path / "rust.lcov"
    p.write_text(LCOV.replace("/repo/", str(C.ROOT) + "/"), encoding="utf-8")
    floors = _floors(tmp_path)
    assert C.run_rust(floors, p) == 0
    floors["rust"]["floors"][0]["min"] = 99
    assert C.run_rust(floors, p) == 1
    assert "MISSED" in capsys.readouterr().out


def test_python_floors_evaluate_branch_and_line_kinds():
    report = {"files": {"tools\\a.py": {"summary": {"num_statements": 8, "covered_lines": 8, "num_branches": 2, "covered_branches": 1}}}}
    floors = {"floors": [
        {"pattern": "tools/a.py", "kind": "branch", "min": 100},
        {"pattern": "tools/a.py", "kind": "line", "min": 100},
        {"pattern": "tools/none.py", "kind": "line", "min": 1},
    ]}
    rows, failures = C.evaluate(report, floors)
    assert [r[4] for r in rows] == [False, True]
    assert any("branch coverage 90.0" in f for f in failures) and any("no measured file" in f for f in failures)


def test_the_floors_file_parses_and_has_both_sections():
    floors = json.loads((pathlib.Path(__file__).resolve().parents[1] / "coverage_floors.json").read_text(encoding="utf-8"))
    assert isinstance(floors["floors"], list) and isinstance(floors["rust"]["floors"], list)


def test_run_rust_needs_the_lcov_file(tmp_path, capsys):
    assert C.run_rust({"rust": {"floors": []}}, tmp_path / "missing.lcov") == 1
    empty = tmp_path / "e.lcov"
    empty.write_text("", encoding="utf-8")
    assert C.run_rust({"rust": {"floors": []}}, empty) == 1
    good = tmp_path / "g.lcov"
    good.write_text("SF:/x/a.rs\nDA:1,1\nend_of_record\n", encoding="utf-8")
    assert C.run_rust({"rust": {"floors": []}}, good) == 0
