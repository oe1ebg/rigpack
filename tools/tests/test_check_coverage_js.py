"""Unit tier for the JavaScript half of tools/check_coverage.py: lcov paths of a vitest run and the floors of the "js" section."""
import json
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import check_coverage as C  # noqa: E402

# vitest writes paths relative to the package directory
LCOV = """TN:
SF:src/api.ts
DA:1,1
DA:2,1
DA:3,0
end_of_record
SF:src/generated/names.ts
DA:1,0
end_of_record
SF:packages/rigpack-js/src/errors.ts
DA:1,1
end_of_record
"""


def floors(minimum):
    return {"js": {"floors": [{
        "name": "rigpack-js",
        "include": ["packages/rigpack-js/src/*.ts"],
        "exclude": ["packages/rigpack-js/src/generated/*"],
        "min": minimum,
    }]}}


def test_js_files_maps_package_relative_paths_to_repository_paths():
    files = C.js_files({"src/api.ts": 1, "./src/x.ts": 2, "packages/rigpack-js/src/errors.ts": 3})
    assert sorted(files) == [
        "packages/rigpack-js/src/api.ts",
        "packages/rigpack-js/src/errors.ts",
        "packages/rigpack-js/src/x.ts",
    ]


def test_run_js_passes_when_the_floor_is_met(tmp_path, capsys):
    lcov = tmp_path / "lcov.info"
    lcov.write_text(LCOV, encoding="utf-8")
    assert C.run_js(floors(70), lcov) == 0
    assert "ok" in capsys.readouterr().out


def test_run_js_fails_when_the_floor_is_missed(tmp_path, capsys):
    lcov = tmp_path / "lcov.info"
    lcov.write_text(LCOV, encoding="utf-8")
    assert C.run_js(floors(99), lcov) == 1
    assert "MISSED" in capsys.readouterr().out


def test_run_js_ignores_the_excluded_generated_files(tmp_path):
    lcov = tmp_path / "lcov.info"
    lcov.write_text(LCOV, encoding="utf-8")
    # 3 of 4 lines in the two included files; the generated file (0 of 1) is excluded, so 75 passes
    assert C.run_js(floors(75), lcov) == 0


def test_run_js_fails_on_a_missing_or_empty_lcov_file(tmp_path, capsys):
    assert C.run_js(floors(1), tmp_path / "none.info") == 1
    assert "is missing" in capsys.readouterr().err
    empty = tmp_path / "empty.info"
    empty.write_text("", encoding="utf-8")
    assert C.run_js(floors(1), empty) == 1
    assert "holds no records" in capsys.readouterr().err


def test_the_floors_file_has_a_js_group_for_each_package():
    data = json.loads((C.ROOT / "tools" / "coverage_floors.json").read_text(encoding="utf-8"))
    groups = {g["name"]: g for g in data["js"]["floors"]}
    assert list(groups) == ["rigpack-js", "rigpack-ui"]
    assert groups["rigpack-ui"]["include"] == ["packages/rigpack-ui/src/*.ts"]
    assert groups["rigpack-ui"]["min"] == 90


# the lcov file of the rigpack-ui run: paths relative to that package
UI_LCOV = """TN:
SF:src/logic/session.ts
DA:1,1
DA:2,1
DA:3,1
DA:4,0
end_of_record
"""


def both_floors(js_min, ui_min):
    return {"js": {"floors": [
        {"name": "rigpack-js", "include": ["packages/rigpack-js/src/*.ts"], "exclude": [], "min": js_min},
        {"name": "rigpack-ui", "include": ["packages/rigpack-ui/src/*.ts"], "exclude": [], "min": ui_min},
    ]}}


def test_js_files_maps_a_ui_path_to_the_ui_package():
    assert sorted(C.js_files({"src/logic/session.ts": 1, "./src/x.ts": 2}, C.UI_PACKAGE)) == [
        "packages/rigpack-ui/src/logic/session.ts",
        "packages/rigpack-ui/src/x.ts",
    ]


def test_run_js_reads_both_lcov_files_and_prints_a_row_for_each_package(tmp_path, capsys):
    js, ui = tmp_path / "js.info", tmp_path / "ui.info"
    js.write_text(LCOV, encoding="utf-8")
    ui.write_text(UI_LCOV, encoding="utf-8")
    assert C.run_js(both_floors(60, 75), js, ui) == 0
    out = capsys.readouterr().out
    assert "rigpack-js" in out and "rigpack-ui" in out


def test_run_js_fails_when_the_ui_floor_is_missed(tmp_path, capsys):
    js, ui = tmp_path / "js.info", tmp_path / "ui.info"
    js.write_text(LCOV, encoding="utf-8")
    ui.write_text(UI_LCOV, encoding="utf-8")
    assert C.run_js(both_floors(60, 90), js, ui) == 1
    captured = capsys.readouterr()
    assert "MISSED" in captured.out
    assert "rigpack-ui" in captured.err


def test_run_js_fails_on_a_missing_ui_lcov_file(tmp_path, capsys):
    js = tmp_path / "js.info"
    js.write_text(LCOV, encoding="utf-8")
    assert C.run_js(both_floors(60, 90), js, tmp_path / "none.info") == 1
    assert "none.info is missing" in capsys.readouterr().err


def test_main_reads_the_ui_lcov_option(tmp_path):
    js, ui = tmp_path / "js.info", tmp_path / "ui.info"
    js.write_text(LCOV, encoding="utf-8")
    ui.write_text(UI_LCOV, encoding="utf-8")
    floors_file = tmp_path / "floors.json"
    floors_file.write_text(json.dumps(both_floors(60, 75)), encoding="utf-8")
    args = ["--js", "--floors", str(floors_file), "--js-lcov", str(js)]
    assert C.main([*args, "--ui-lcov", str(ui)]) == 0
    assert C.main([*args, "--ui-lcov", str(tmp_path / "none.info")]) == 1
