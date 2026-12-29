"""Unit tier: the rules of the browser tests in tools/ci.sh (ADR 0030 step 3, R1.8): the browser tier of rigpack-js and the UI
end-to-end test run only in the integration tier, outside the coverage runs, on a Playwright server (PW_TEST_CONNECT_WS_ENDPOINT)
or a local Chromium, and on one Playwright version. The behaviour of the script is tested in test_ci_steps.py; here the
text of the script and of the two configurations is checked. Everything is read from files relative to this test."""
import json
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parents[2]
CI = (ROOT / "tools" / "ci.sh").read_text(encoding="utf-8")
E2E = "pnpm --filter rigpack-ui run test:e2e"
VARIABLE = "PW_TEST_CONNECT_WS_ENDPOINT"


def integration_block():
    """The text of the javascript step's `if [ "$INTEGRATION" = 1 ]; then ... fi` block that runs the browser tests."""
    start = CI.index("the browser tier (headless Chromium")
    block_start = CI.index('if [ "$INTEGRATION" = 1 ]; then', start)
    end = CI.index("\n  fi\n", block_start)
    return CI[block_start:end]


def test_the_two_browser_tests_run_once_each_in_the_integration_block_only():
    assert CI.count(E2E) == 1 and CI.count("pnpm --filter rigpack-js run test:browser") == 1
    block = integration_block()
    assert block.index("rigpack-js run test:browser") < block.index(E2E)


def test_a_local_chromium_is_checked_through_playwright_and_only_without_an_endpoint():
    guard = re.search(r"browser_test\(\) \{.*?\n\}\n", CI, re.S).group(0)
    assert guard.index(VARIABLE) < guard.index("existsSync(chromium.executablePath())")
    assert re.search(r'\[ -n "\$\{PW_TEST_CONNECT_WS_ENDPOINT:-\}" \] \|\|', guard)  # the variable first: no Chromium check
    assert "$module" in guard
    block = integration_block()
    assert "@playwright/test" in block and "playwright" in block


def test_the_skip_note_names_both_ways_and_a_server_failure_names_the_recipe():
    assert "just browser-tier" in CI and "just browser-server" in CI
    assert "check_playwright_server" in integration_block()
    start = CI.index("check_playwright_server() {")
    assert "$PW_TEST_CONNECT_WS_ENDPOINT" in CI[start:start + 700] and "playwright_version" in CI[start:start + 700]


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
    assert ui["@playwright/test"] == js["playwright"]
    assert "playwright" not in ui


def test_the_coverage_floor_of_the_ui_is_unchanged():
    floors = json.loads((ROOT / "tools" / "coverage_floors.json").read_text(encoding="utf-8"))
    ui = [f for f in floors["js"]["floors"] if f["name"] == "rigpack-ui"]
    assert len(ui) == 1
    assert ui[0]["min"] == 90
    assert ui[0]["include"] == ["packages/rigpack-ui/src/*.ts"]


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


def test_the_vitest_browser_project_connects_to_the_server_only_with_the_variable():
    config = read("packages/rigpack-js/vitest.config.ts")
    assert "process.env.PW_TEST_CONNECT_WS_ENDPOINT" in config
    assert "exposeNetwork: '<loopback>'" in config
    assert "wsEndpoint" in config
    assert "playwright(connectOptions ? { connectOptions } : {})" in config
    assert config.count("instances: [{ browser: 'chromium' }]") == 1
    assert "headless: true" in config and "testTimeout: 60_000" in config
    assert "executablePath" not in config  # the connected project needs no local Chromium


def test_the_playwright_configuration_connects_to_the_server_only_with_the_variable():
    config = read("packages/rigpack-ui/playwright.config.ts")
    assert "process.env.PW_TEST_CONNECT_WS_ENDPOINT" in config
    assert "wsEndpoint ? { connectOptions: { wsEndpoint, exposeNetwork: '<loopback>' } } : {}" in config
    assert config.count("name: 'chromium'") == 1 and "name: " not in config.split("projects:")[1].replace("name: 'chromium'", "")
    assert "--host 127.0.0.1" in config and "reuseExistingServer: false" in config


def test_the_two_configurations_name_both_ways_to_get_a_browser():
    for path in ("packages/rigpack-js/vitest.config.ts", "packages/rigpack-ui/playwright.config.ts"):
        text = read(path)
        assert "just browser-tier" in text and "just browser-server" in text and VARIABLE in text


def test_no_document_states_a_playwright_version():
    for path in ("docs/DEVELOPMENT.md", "packages/rigpack-js/README.md", "packages/rigpack-ui/README.md",
                 "packages/rigpack-ui/tests/e2e/README.md"):
        for line in read(path).splitlines():
            assert not re.search(r"playwright[^\n]{0,40}\d+\.\d+\.\d+", line, re.I), (path, line)
