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


def test_the_floors_file_has_a_js_group_for_the_package():
    data = json.loads((C.ROOT / "tools" / "coverage_floors.json").read_text(encoding="utf-8"))
    names = [g["name"] for g in data["js"]["floors"]]
    assert names == ["rigpack-js"]
