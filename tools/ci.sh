#!/usr/bin/env bash
# The test runbook. Unit tier by default (what GitHub CI runs). --integration adds the integration tier, --coverage
# adds coverage; the full tiers run locally and in factory runs (docs/DEVELOPMENT.md).
# Every step is skipped with a note while the component it tests does not exist yet (bootstrap phase).
set -euo pipefail
cd "$(dirname "$0")/.."

INTEGRATION=0; COVERAGE=0
for a in "$@"; do
  case "$a" in
    --integration) INTEGRATION=1 ;;
    --coverage) COVERAGE=1 ;;
    *) echo "usage: tools/ci.sh [--integration] [--coverage]" >&2; exit 2 ;;
  esac
done

# Python tools: a text read or write without an explicit encoding is an error (Windows defaults to cp1252)
export PYTHONWARNDEFAULTENCODING=1 PYTHONWARNINGS=error::EncodingWarning

step() { printf '\n== %s\n' "$*"; }
skip() { printf '   (skipped: %s)\n' "$*"; }

# first, so that a missing deny list fails within seconds. GitHub CI (GITHUB_ACTIONS=true) must have it; a factory run
# always exports it; on a developer machine without the .local brief the step is skipped with a note.
step "deny list"
if [ -n "${RIGPACK_DENY_LIST:-}" ]; then uv run tools/check_deny_list.py
elif [ "${GITHUB_ACTIONS:-}" = true ]; then
  echo "error: RIGPACK_DENY_LIST is not set or empty; GitHub CI must run the deny-list check (repository secret)" >&2
  exit 1
else skip "RIGPACK_DENY_LIST not set (CI secret, or the .local brief)"; fi

# never skipped: a clone without the pre-commit hooks is still checked for radio images, captures and vendor files
step "no radio data"
uv run tools/check_no_radio_data.py --tracked

# never skipped: no committed test output, no tracked path over 150 characters (a Windows cargo git checkout)
step "tracked paths"
uv run tools/check_tracked_paths.py --tracked

# the pinned secret scanner over the tracked tree (docs/DEVELOPMENT.md "Secret scan"); optional like the other dev tools
step "secret scan"
if command -v betterleaks >/dev/null; then uv run tools/check_secrets.py --tree
else skip "betterleaks not installed (just dev-tools)"; fi

step "action pins"
uv run tools/check_action_pins.py

step "ADR index"
uv run tools/check_adr_index.py

step "tool tests"
if [ -d tools/tests ]; then
  if [ "$COVERAGE" = 1 ]; then
    # one measured run over the selected tiers. The floors are in tools/coverage_floors.json (SPEC R16)
    uv run --group dev python -m coverage erase
    if [ "$INTEGRATION" = 1 ]; then SEL=(); else SEL=(-m "not integration"); fi
    uv run --group dev python -m coverage run -m pytest tools/tests -q -n auto -W error::EncodingWarning ${SEL[@]+"${SEL[@]}"}
    # the floors are checked once, after the Python binding's tests have added their data (step "python")
  else
    uv run --group dev pytest tools/tests -q -n auto -W error::EncodingWarning -m "not integration"
    if [ "$INTEGRATION" = 1 ]; then uv run --group dev pytest tools/tests -q -n auto -W error::EncodingWarning -m integration; fi
  fi
else skip "no tool tests yet"; fi

step "spec"
# schemas and versions, the dictionaries of every pack (packs/*/spec), the conformance documents
if [ -f tools/spec_check.py ] && ls packs/*/spec/fields.json >/dev/null 2>&1; then uv run --group dev tools/spec_check.py; else skip "no spec check or pack dictionaries yet"; fi

step "fixtures"
if [ -f conformance/MANIFEST.json ] && [ -f tools/make_fixtures.py ]; then uv run tools/make_fixtures.py --check; else skip "no fixtures yet"; fi

step "rust"
if [ -f Cargo.toml ]; then
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets --all-features -- -D warnings
  # without the usb feature (the default build) rigpack-io compiles on its own and does not depend on nusb
  cargo clippy -p rigpack-io --all-targets -- -D warnings
  DEFAULT_TREE=$(cargo tree -p rigpack-io -e normal --prefix none)
  if grep -q '^nusb ' <<<"$DEFAULT_TREE"; then
    echo "error: the default-feature dependency tree of rigpack-io contains nusb (it belongs behind the usb feature)" >&2
    exit 1
  fi
  # the session core and the driver build without the serial and usb features, and for wasm32 (ADR 0028)
  cargo clippy -p rigpack-io --no-default-features -- -D warnings
  BARE_TREE=$(cargo tree -p rigpack-io -e normal --no-default-features --prefix none)
  if grep -Eq '^(serialport|nusb) ' <<<"$BARE_TREE"; then
    echo "error: the dependency tree of rigpack-io without default features contains serialport or nusb" >&2
    exit 1
  fi
  if command -v rustup >/dev/null && rustup target list --installed 2>/dev/null | grep -qx 'wasm32-unknown-unknown'; then
    cargo build -p rigpack-io --no-default-features --target wasm32-unknown-unknown
  else
    skip "wasm32-unknown-unknown target not installed, no wasm build of rigpack-io (just dev-tools)"
  fi
  if [ "$COVERAGE" = 1 ]; then
    # one measured run over the selected tiers (unit, plus integration when asked) -> one lcov. Floors: tools/coverage_floors.json
    mkdir -p coverage; rm -f coverage/rust.lcov
    # the usb feature is on, so that crates/rigpack-io/src/usb is measured
    if [ "$INTEGRATION" = 1 ]; then FEAT=(--features integration,usb); else FEAT=(--features usb); fi
    eval "$(uv run -q tools/install_dev_tools.py --llvm-env)"  # a Rust without llvm-tools: point cargo-llvm-cov at a matching LLVM
    # no stdin: an install prompt of cargo-llvm-cov fails the step instead of hanging it
    cargo llvm-cov --workspace ${FEAT[@]+"${FEAT[@]}"} --lcov --output-path coverage/rust.lcov </dev/null
    # the region counts of the same run (the gate and the write policy have a region floor)
    cargo llvm-cov report --json --output-path coverage/rust.json </dev/null
    uv run --group dev tools/check_coverage.py --rust
  else
    cargo test --workspace
    if [ "$INTEGRATION" = 1 ]; then cargo test --workspace --features integration; fi
    # the USB packet transport (ADR 0013): rigpack-io's tests with the off-by-default usb feature
    cargo test -p rigpack-io --features usb
    if [ "$INTEGRATION" = 1 ]; then cargo test -p rigpack-io --features integration,usb; fi
  fi
else skip "no Cargo workspace yet"; fi

step "dependency policy (cargo-deny, deny.toml)"
if [ -f Cargo.toml ] && [ -f deny.toml ] && cargo deny --version >/dev/null 2>&1; then cargo deny check; else skip "no Cargo workspace or cargo-deny not installed (just dev-tools)"; fi

step "python"
if [ -d products/testkit/py ]; then
  # the test product's wheel (ADR 0024), in the project environment, in debug mode (the tests are fast either way). The
  # feature `fake-radios` puts the recorded radios behind `_fake`; only the tests turn it on, never a wheel for use
  uv run --project products/testkit/py maturin develop -m products/testkit/py/Cargo.toml --features fake-radios
  if [ "$COVERAGE" = 1 ]; then
    # the pure-Python package rigpack_testkit is measured. Its data joins the tools' in coverage/ (parallel mode)
    if [ "$INTEGRATION" = 1 ]; then SEL=(); else SEL=(-m "not integration"); fi
    COVERAGE_FILE="$PWD/coverage/.coverage" uv run --project products/testkit/py python -m coverage run --rcfile=products/testkit/py/pyproject.toml --parallel-mode -m pytest products/testkit/py/tests -q ${SEL[@]+"${SEL[@]}"}
  else
    uv run --project products/testkit/py pytest products/testkit/py/tests -m "not integration"
    if [ "$INTEGRATION" = 1 ]; then uv run --project products/testkit/py pytest products/testkit/py/tests -m integration; fi
  fi
else skip "no Python binding yet"; fi
if [ "$COVERAGE" = 1 ] && [ -d tools/tests ]; then uv run --group dev tools/check_coverage.py --python; fi

step "javascript"
if [ ! -f pnpm-workspace.yaml ]; then skip "no pnpm workspace yet"
elif ! command -v pnpm >/dev/null || ! command -v wasm-pack >/dev/null; then
  # the build of packages/rigpack-js runs wasm-pack on crates/rigpack-wasm. `just dev-tools` installs both (docs/DEVELOPMENT.md)
  skip "pnpm or wasm-pack not installed (just dev-tools)"
else
  pnpm install --frozen-lockfile
  # build first: the wasm module and the generated types that the lint, the type check and the tests use
  pnpm -r build
  # every workspace package with the scripts: rigpack-js, and rigpack-ui (eslint and svelte-check; its type check, unit tier
  # and, with --integration, integration tier run below). A failure in any of them fails this script (set -e)
  pnpm -r lint
  if [ "$COVERAGE" = 1 ]; then
    # one vitest run per package over the selected tiers (unit, plus integration when asked) -> coverage/js/lcov.info
    # (rigpack-js) and coverage/ui/lcov.info (rigpack-ui). The floors are in tools/coverage_floors.json (SPEC R16)
    rm -rf coverage/js coverage/ui
    pnpm -r typecheck
    if [ "$INTEGRATION" = 1 ]; then TIERS=(--project unit --project integration); else TIERS=(--project unit); fi
    pnpm --filter rigpack-js exec vitest run --coverage "${TIERS[@]}"
    pnpm --filter rigpack-ui exec vitest run --coverage "${TIERS[@]}"
    uv run --group dev tools/check_coverage.py --js
  else
    pnpm -r test
    if [ "$INTEGRATION" = 1 ]; then pnpm -r test:integration; fi
  fi
  # the browser tier (headless Chromium through playwright; ADR 0028): only when its Chromium is installed
  # (`just browser-tier` installs it), part of the integration tier
  if [ "$INTEGRATION" = 1 ]; then
    if pnpm --filter rigpack-js exec node --input-type=module -e "import { chromium } from 'playwright'; import { existsSync } from 'node:fs'; process.exit(existsSync(chromium.executablePath()) ? 0 : 1)" >/dev/null 2>&1; then
      pnpm --filter rigpack-js run test:browser
    else
      skip "browser tier: playwright's Chromium is not installed (just browser-tier)"
    fi
    # the UI end-to-end test (Playwright, Chromium, harness page; ADR 0030 step 3): same rule, outside the coverage runs
    if pnpm --filter rigpack-ui exec node --input-type=module -e "import { chromium } from '@playwright/test'; import { existsSync } from 'node:fs'; process.exit(existsSync(chromium.executablePath()) ? 0 : 1)" >/dev/null 2>&1; then
      pnpm --filter rigpack-ui run test:e2e
    else
      skip "UI end-to-end test: playwright's Chromium is not installed (just browser-tier)"
    fi
  fi
fi

printf '\nall steps done\n'
