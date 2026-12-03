"""Unit tier: the rules of the UI end-to-end step of tools/ci.sh (ADR 0030 step 3): it runs only in the integration tier,
only when Playwright's Chromium is installed (otherwise a skip that names `just browser-tier`), outside the coverage runs, and
on the same Playwright version as the browser tier of rigpack-js. Everything is read from files relative to this test."""
import json
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parents[2]
CI = (ROOT / "tools" / "ci.sh").read_text(encoding="utf-8")
E2E = "pnpm --filter rigpack-ui run test:e2e"


def integration_block():
    """The text of the javascript step's `if [ "$INTEGRATION" = 1 ]; then ... fi` block that holds the browser tier."""
    start = CI.index("the browser tier (headless Chromium")
    block_start = CI.index('if [ "$INTEGRATION" = 1 ]; then', start)
    end = CI.index("\nfi\n", block_start)
    return CI[block_start:end]


def test_the_e2e_run_sits_in_the_integration_block_once():
    assert CI.count(E2E) == 1
    block = integration_block()
    assert E2E in block
    assert block.index("pnpm --filter rigpack-js run test:browser") < block.index(E2E)


def test_a_chromium_check_through_playwright_test_guards_the_run():
    block = integration_block()
    guard = re.search(r"if (pnpm --filter rigpack-ui exec node .*?)>/dev/null 2>&1; then\n(.*?)\n\s*else\n(.*?)\n\s*fi", block[block.index("UI end-to-end"):], re.S)
    assert guard, "the e2e step has no guard"
    check, then, other = guard.groups()
    assert "from '@playwright/test'" in check
    assert "existsSync(chromium.executablePath())" in check
    assert E2E in then
    assert E2E not in other


def test_the_else_branch_skips_and_names_the_browser_tier_recipe():
    block = integration_block()
    tail = block[block.index("UI end-to-end"):]
    other = tail[tail.index("else"):]
    assert re.search(r'skip "[^"]*UI end-to-end[^"]*Chromium is not installed[^"]*just browser-tier', other)


def test_ci_installs_no_browser():
    assert "playwright install" not in CI


def test_the_coverage_runs_do_not_run_the_e2e_test():
    lines = [line for line in CI.splitlines() if "vitest run --coverage" in line]
    assert len(lines) >= 2
    for line in lines:
        assert "e2e" not in line and "playwright" not in line
    start = CI.index('if [ "$COVERAGE" = 1 ]; then', CI.index("pnpm -r lint"))
    coverage_branch = CI[start:CI.index("\n  else\n", start)]
    assert "test:e2e" not in coverage_branch


def package(path):
    return json.loads((ROOT / path).read_text(encoding="utf-8"))


def test_playwright_test_has_the_version_of_playwright_in_rigpack_js():
    ui = package("packages/rigpack-ui/package.json")["devDependencies"]
    js = package("packages/rigpack-js/package.json")["devDependencies"]
    assert ui["@playwright/test"] == "1.65.1"
    assert ui["@playwright/test"] == js["playwright"]
    assert "playwright" not in ui


def test_the_coverage_floor_of_the_ui_is_unchanged():
    floors = json.loads((ROOT / "tools" / "coverage_floors.json").read_text(encoding="utf-8"))
    ui = [f for f in floors["js"]["floors"] if f["name"] == "rigpack-ui"]
    assert len(ui) == 1
    assert ui[0]["min"] == 90
    assert ui[0]["include"] == ["packages/rigpack-ui/src/*.ts"]
