"""Unit tier for the Rust half of tools/check_coverage.py: lcov parsing and floor logic on a synthetic lcov."""
import json
import math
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


LLVM_JSON = json.dumps({"data": [{"files": [
    {"filename": "/repo/crates/rigpack-codec/src/format/a.rs", "summary": {"regions": {"covered": 9, "count": 10}}},
    {"filename": "/repo/crates/rigpack-codec/src/format/sub/build.rs", "summary": {"regions": {"covered": 4, "count": 4}}},
]}]})


def test_parse_llvm_json_reads_the_region_summaries():
    regions = C.parse_llvm_json(LLVM_JSON)
    assert regions["/repo/crates/rigpack-codec/src/format/a.rs"] == (9, 10)
    assert C.parse_llvm_json("{}") == {}


def test_a_group_below_its_region_floor_fails():
    lines = {"/repo/crates/rigpack-codec/src/format/a.rs": (3, 3), "/repo/crates/rigpack-codec/src/format/sub/build.rs": (2, 2)}
    group = dict(GROUPS[0], min=100, regions=True)
    rows, failures = C.evaluate_rust(lines, [group], root=ROOT, regions=C.parse_llvm_json(LLVM_JSON))
    by = {r[0]: r for r in rows}
    assert by["format"][6] is True                      # 100 % of the lines
    assert by["format regions"][2:4] == (13, 14)        # 13 of 14 regions
    assert by["format regions"][6] is False
    assert failures == ["format: region coverage 92.9 % < floor 100 %"]
    rows, failures = C.evaluate_rust(lines, [dict(group, min=90)], root=ROOT, regions=C.parse_llvm_json(LLVM_JSON))
    assert failures == []


def test_a_region_group_without_region_data_fails():
    lines = {"/repo/crates/rigpack-codec/src/format/a.rs": (3, 3)}
    group = dict(GROUPS[0], min=100, regions=True)
    _, failures = C.evaluate_rust(lines, [group], root=ROOT, regions={})
    assert any("no region data" in f for f in failures)


def test_run_rust_reads_the_region_export(tmp_path, capsys):
    lcov = tmp_path / "rust.lcov"
    root = C.ROOT.as_posix()  # a posix path keeps the JSON below valid whatever the OS
    lcov.write_text(LCOV.replace("/repo/", root + "/"), encoding="utf-8")
    floors = {"rust": {"floors": [dict(GROUPS[0], min=0, regions=True)]}}
    assert C.run_rust(floors, lcov, tmp_path / "missing.json") == 1
    assert "missing.json is missing" in capsys.readouterr().err
    export = tmp_path / "rust.json"
    export.write_text(LLVM_JSON.replace("/repo/", root + "/"), encoding="utf-8")
    json.loads(export.read_text(encoding="utf-8"))
    assert C.run_rust(floors, lcov, export) == 0
    assert "format regions" in capsys.readouterr().out
    floors["rust"]["floors"][0]["min"] = 99
    assert C.run_rust(floors, lcov, export) == 1


def test_the_gate_and_the_write_policy_have_line_and_region_floors_of_100():
    floors = json.loads((pathlib.Path(__file__).resolve().parents[1] / "coverage_floors.json").read_text(encoding="utf-8"))
    by = {g["name"]: g for g in floors["rust"]["floors"]}
    for name in ("gate", "write_policy"):
        assert by[name]["min"] == 100 and by[name]["regions"] is True
    assert by["rigpack-proto"]["min"] == 90
    assert {"pattern": "tools/protocol_gate.py", "kind": "branch", "min": 100} in floors["floors"]


def _real_floors():
    path = pathlib.Path(__file__).resolve().parents[1] / "coverage_floors.json"
    return {g["name"]: g for g in json.loads(path.read_text(encoding="utf-8"))["rust"]["floors"]}


def test_the_fake_transports_do_not_count_as_rigpack_io_product_code():
    by = _real_floors()
    assert {"crates/rigpack-io/src/fake.rs", "crates/rigpack-io/src/usb/fake.rs"} <= set(by["rigpack-io"]["exclude"])
    assert "crates/rigpack-io/src/usb/fake.rs" in by["usb"]["exclude"]
    assert by["rigpack-io"]["min"] == 90 and by["usb"]["min"] == 90 and by["driver"]["min"] == 100


def _io_lcov(serial_covered):
    """A synthetic lcov over the real rigpack-io sources: every file fully covered, serial.rs as given (a fraction)."""
    repo = pathlib.Path(__file__).resolve().parents[2]
    src = repo / "crates" / "rigpack-io" / "src"
    files = {}
    for path in sorted(src.rglob("*.rs")):
        n = len(path.read_text(encoding="utf-8").splitlines())
        covered = math.ceil(n * serial_covered) if path.name == "serial.rs" and path.parent == src else n
        files[path.as_posix()] = (covered, n)
    return repo, files


def test_the_serial_group_is_a_separate_floor_of_90_on_serial_rs():
    group = _real_floors()["serial"]
    assert group["include"] == ["crates/rigpack-io/src/serial.rs"] and group["min"] == 90


def test_an_untested_serial_transport_fails_its_own_floor():
    repo, files = _io_lcov(0)
    by = _real_floors()
    rows, failures = C.evaluate_rust(files, [by["rigpack-io"], by["serial"]], root=repo)
    assert any(f.startswith("serial:") and "< floor 90" in f for f in failures)
    # the large group alone would not notice: that is why the separate floor exists
    assert not any(f.startswith("rigpack-io:") for f in failures)
    assert {r[0]: r[4] for r in rows}["rigpack-io"] >= 90


def test_a_covered_serial_transport_passes_its_floor():
    repo, files = _io_lcov(0.9)
    _, failures = C.evaluate_rust(files, [_real_floors()["serial"]], root=repo)
    assert failures == []
