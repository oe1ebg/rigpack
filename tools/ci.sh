#!/usr/bin/env bash
# The test runbook. Unit tier by default (what GitHub CI runs). --integration adds the integration tier, --coverage
# adds coverage; the full tiers run locally and in factory runs (docs/DEVELOPMENT.md). --skip-text-checks skips the six
# radio-neutral text checks (a CI job that repeats them elsewhere), and with them the validation of the requirements
# (OpenSpec) inside the javascript step. The opening steps (the checks, then the pinned Rust
# toolchain) run one after another, the later steps in parallel; every run ends with a timing summary.
# Every step is skipped with a note while the component it tests does not exist yet (bootstrap phase).
set -euo pipefail
cd "$(dirname "$0")/.."

INTEGRATION=0; COVERAGE=0; SKIP_TEXT=0
for a in "$@"; do
  case "$a" in
    --integration) INTEGRATION=1 ;;
    --coverage) COVERAGE=1 ;;
    --skip-text-checks) SKIP_TEXT=1 ;;
    *) echo "usage: tools/ci.sh [--integration] [--coverage] [--skip-text-checks]" >&2; exit 2 ;;
  esac
done

# Python tools: a text read or write without an explicit encoding is an error (Windows defaults to cp1252)
export PYTHONWARNDEFAULTENCODING=1 PYTHONWARNINGS=error::EncodingWarning

# The load cap (owner request 2026-12-12): the factory host stays usable for other work. The cap is on when
# RIGPACK_CI_JOBS is set, or in a factory gate run (RCF_GATE_CHECK, or RCF_NESTED_SANDBOX where the pack sets only that).
# N is RIGPACK_CI_JOBS, else the factory's RCF_CHECK_JOBS, else half the cores. Under the cap every tool gets at most N
# workers (cargo builds and test threads, pytest, vitest, one pnpm package at a time), the later steps run one after
# another instead of in parallel, and a factory gate run lowers its own priority. Without these variables nothing
# changes: full speed, later steps in parallel.
whole_number() {  # NAME VALUE: a positive whole number, or exit 2
  case "$2" in
    ''|*[!0-9]*|0) echo "$1 must be a positive whole number" >&2; exit 2 ;;
  esac
}
CAP=""; GATE=""
if [ -n "${RCF_GATE_CHECK:-}" ] || [ -n "${RCF_NESTED_SANDBOX:-}" ]; then GATE=1; fi
if [ -n "${RIGPACK_CI_JOBS:-}" ]; then
  whole_number RIGPACK_CI_JOBS "$RIGPACK_CI_JOBS"; CAP=$RIGPACK_CI_JOBS
elif [ -n "$GATE" ] && [ -n "${RCF_CHECK_JOBS:-}" ]; then
  whole_number RCF_CHECK_JOBS "$RCF_CHECK_JOBS"; CAP=$RCF_CHECK_JOBS
elif [ -n "$GATE" ]; then
  cores=$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 2)
  CAP=$((cores / 2)); if [ "$CAP" -lt 1 ]; then CAP=1; fi
fi
if [ -n "$GATE" ] && command -v renice >/dev/null 2>&1; then renice -n 10 -p $$ >/dev/null 2>&1 || true; fi
PYTEST_WORKERS=auto; VITEST_WORKERS=()
if [ -n "$CAP" ]; then
  export CARGO_BUILD_JOBS=$CAP RUST_TEST_THREADS=$CAP npm_config_workspace_concurrency=1
  PYTEST_WORKERS=$CAP; VITEST_WORKERS=(--maxWorkers="$CAP")
  printf 'load cap: %s workers per tool, later steps one after another\n' "$CAP"
fi

step() { printf '\n== %s\n' "$*"; }
skip() { printf '   (skipped: %s)\n' "$*"; }
# a step that runs nothing: the timing summary lists it as skipped. A skipped part of a step that runs uses `skip`
skip_step() { SKIPPED=1; skip "$*"; }

# the records of the timing summary, indexed by the position of the step in this script
STEPS=0; CURRENT=""; STARTED=0; SKIPPED=0; FINISHED=0; LOGDIR=""
R_NAME=(); R_SECS=(); R_RESULT=()
# the later steps: name, function and the steps (by number in this list) that must pass first. Their state is in files
# of LOGDIR: <number>.log (output), .start, .status (exit code and end time, or `not-started`), .skipped, .printed
P_NAME=(); P_FN=(); P_AFTER=()

record() { R_NAME[$1]=$2; R_SECS[$1]=$3; R_RESULT[$1]=$4; }

# an opening step, in the foreground: begin NAME, its commands, end
begin() { step "$1"; CURRENT=$1; STARTED=$SECONDS; SKIPPED=0; }
end() {
  local result=ran
  if [ "$SKIPPED" = 1 ]; then result=skipped; fi
  record "$STEPS" "$CURRENT" $((SECONDS - STARTED)) "$result"
  STEPS=$((STEPS + 1)); CURRENT=""
}

# no summary line starts like a step heading
summary() {
  local i
  printf '\ntiming summary\n'
  for ((i = 0; i < STEPS + ${#P_NAME[@]} + 2; i++)); do
    if [ -n "${R_NAME[i]:-}" ]; then printf '   %-42s %5ss  %s\n' "${R_NAME[i]}" "${R_SECS[i]}" "${R_RESULT[i]}"; fi
  done
  printf '   %-42s %5ss\n' total "$SECONDS"
}

on_exit() {
  local rc=$? i
  set +e
  trap - EXIT
  if [ "$FINISHED" != 1 ] && [ "$rc" = 0 ]; then rc=1; fi
  if [ -n "$CURRENT" ]; then record "$STEPS" "$CURRENT" $((SECONDS - STARTED)) failed; fi
  if [ -n "$LOGDIR" ]; then
    # an interrupted run: show what the steps that still ran have printed
    for ((i = 0; i < ${#P_NAME[@]}; i++)); do
      if [ -f "$LOGDIR/$i.start" ] && [ ! -f "$LOGDIR/$i.printed" ]; then print_block "$i"; fi
    done
    record_later
  fi
  summary
  if [ -n "$LOGDIR" ]; then rm -rf "$LOGDIR"; fi
  exit "$rc"
}
trap on_exit EXIT

# later NAME FUNCTION [NUMBER ...]: register a step that may run in parallel, after the listed later steps (from 0)
later() {
  local n=${#P_NAME[@]}
  P_NAME[n]=$1; P_FN[n]=$2; shift 2
  P_AFTER[n]="$*"
  # under the load cap each later step also waits for the one registered before it
  if [ -n "$CAP" ] && [ "$n" -gt 0 ]; then P_AFTER[n]="${P_AFTER[n]} $((n - 1))"; fi
}

print_block() { step "${P_NAME[$1]}"; cat "$LOGDIR/$1.log"; : >"$LOGDIR/$1.printed"; }

# one later step: waits for the steps it depends on, then runs with its whole output in one file. It does not start once
# any step has failed
run_job() {
  local i=$1 d ready=0 rc
  trap - EXIT
  set +e
  while [ "$ready" = 0 ]; do
    ready=1
    for d in ${P_AFTER[i]}; do
      if [ ! -f "$LOGDIR/$d.status" ]; then ready=0; fi
    done
    if [ -f "$LOGDIR/failed" ]; then echo not-started >"$LOGDIR/$i.status"; return 0; fi
    if [ "$ready" = 0 ]; then sleep 0.2; fi
  done
  : >"$LOGDIR/$i.log"
  echo "$SECONDS" >"$LOGDIR/$i.start"
  (
    set -e
    SKIPPED=0
    "${P_FN[i]}"
    if [ "$SKIPPED" = 1 ]; then : >"$LOGDIR/$i.skipped"; fi
  ) </dev/null >"$LOGDIR/$i.log" 2>&1
  rc=$?
  if [ "$rc" != 0 ]; then : >"$LOGDIR/failed"; fi
  echo "$rc $SECONDS" >"$LOGDIR/$i.tmp"
  mv "$LOGDIR/$i.tmp" "$LOGDIR/$i.status"
}

# prints the blocks whole and in the order of registration, whichever step ends first
print_blocks() {
  local i
  trap - EXIT
  for ((i = 0; i < ${#P_NAME[@]}; i++)); do
    while [ ! -f "$LOGDIR/$i.status" ]; do sleep 0.2; done
    if [ -f "$LOGDIR/$i.start" ]; then print_block "$i"; fi
  done
}

# the steps run as the members of one pipeline, not as `&` jobs: a background job starts with Ctrl-C ignored, which the
# programs it runs inherit (the interrupt tests need the signal). Nothing goes through the pipes
parallel_from() {
  local i=$1
  if [ "$i" -lt "${#P_NAME[@]}" ]; then run_job "$i" </dev/null | parallel_from $((i + 1))
  else print_blocks
  fi
}

# the records of the later steps that started; a step without a status was interrupted
record_later() {
  local i rc end_at began result
  for ((i = 0; i < ${#P_NAME[@]}; i++)); do
    if [ ! -f "$LOGDIR/$i.start" ]; then continue; fi
    read -r began <"$LOGDIR/$i.start"
    rc=1; end_at=$SECONDS
    if [ -f "$LOGDIR/$i.status" ]; then read -r rc end_at <"$LOGDIR/$i.status"; fi
    result=ran
    if [ "$rc" != 0 ]; then result=failed
    elif [ -f "$LOGDIR/$i.skipped" ]; then result=skipped; fi
    record $((STEPS + i)) "${P_NAME[i]}" $((end_at - began)) "$result"
    if [ "$INTEGRATION" = 1 ] && [ "${P_FN[i]}" = step_javascript ]; then
      record_browser $((STEPS + ${#P_NAME[@]})) "$LOGDIR/browser.js" "browser tier (rigpack-js)" "$i"
      record_browser $((STEPS + ${#P_NAME[@]} + 1)) "$LOGDIR/browser.e2e" "UI end-to-end test (rigpack-ui)" "$i"
    fi
  done
}

# the line of one browser test in the timing summary: the result that the javascript step wrote (`ran 12`, `failed 3`,
# `skipped 0`); no file (the step skipped, failed before the test or was interrupted) reads skipped
record_browser() {  # INDEX FILE NAME STEP
  local result=skipped secs=0
  if [ -f "$2" ] && [ ! -f "$LOGDIR/$4.skipped" ]; then read -r result secs <"$2"; fi
  record "$1" "$3" "$secs" "$result"
}

# runs the registered steps; exits with the code of the first failed one, in the order of registration
run_later() {
  local i rc end_at
  if [ -n "${TMPDIR:-}" ]; then LOGDIR=$(mktemp -d "${TMPDIR%/}/rigpack-ci.XXXXXX"); else LOGDIR=$(mktemp -d); fi
  parallel_from 0
  for ((i = 0; i < ${#P_NAME[@]}; i++)); do
    rc=""
    if [ -f "$LOGDIR/$i.status" ]; then read -r rc end_at <"$LOGDIR/$i.status"; fi
    if [ "$rc" = not-started ]; then continue; fi
    if [ "$rc" != 0 ]; then exit "${rc:-1}"; fi
  done
}

# The opening checks run one after another; each must pass or skip before the next one starts.
# first, so that a missing deny list fails within seconds. GitHub CI (GITHUB_ACTIONS=true) must have it; a factory run
# always exports it; on a developer machine without the .local brief the step is skipped with a note.
begin "deny list"
if [ "$SKIP_TEXT" = 1 ]; then skip_step "--skip-text-checks"
elif [ -n "${RIGPACK_DENY_LIST:-}" ]; then uv run tools/check_deny_list.py
elif [ "${GITHUB_ACTIONS:-}" = true ]; then
  echo "error: RIGPACK_DENY_LIST is not set or empty; GitHub CI must run the deny-list check (repository secret)" >&2
  exit 1
else skip_step "RIGPACK_DENY_LIST not set (CI secret, or the .local brief)"; fi
end

# skipped only on request: a clone without the pre-commit hooks is still checked for radio images, captures and vendor files
begin "no radio data"
if [ "$SKIP_TEXT" = 1 ]; then skip_step "--skip-text-checks"
else uv run tools/check_no_radio_data.py --tracked; fi
end

# skipped only on request: no committed test output, no tracked path over 150 characters (a Windows cargo git checkout)
begin "tracked paths"
if [ "$SKIP_TEXT" = 1 ]; then skip_step "--skip-text-checks"
else uv run tools/check_tracked_paths.py --tracked; fi
end

# the pinned secret scanner over the tracked tree (docs/DEVELOPMENT.md "Secret scan"); optional like the other dev tools
begin "secret scan"
if command -v betterleaks >/dev/null; then uv run tools/check_secrets.py --tree
else skip_step "betterleaks not installed (just dev-tools)"; fi
end

begin "action pins"
if [ "$SKIP_TEXT" = 1 ]; then skip_step "--skip-text-checks"
else uv run tools/check_action_pins.py; fi
end

begin "ADR index"
if [ "$SKIP_TEXT" = 1 ]; then skip_step "--skip-text-checks"
else uv run tools/check_adr_index.py; fi
end

# alone, before the parallel steps: several of them start cargo or rustup, and parallel installs of the pinned toolchain
# race in the rustup download folder. Without a toolchain name, rustup takes it and its components from rust-toolchain.toml
begin "rust toolchain"
if [ ! -f Cargo.toml ] || [ ! -f rust-toolchain.toml ]; then skip_step "no Cargo workspace or no rust-toolchain.toml"
elif ! command -v rustup >/dev/null; then skip_step "rustup not installed (the Rust on PATH is used as it is)"
else rustup toolchain install --no-self-update </dev/null; fi
end

# The later steps run in parallel (see the registrations at the end). Each is one function

step_tool_tests() {
if [ -d tools/tests ]; then
  if [ "$COVERAGE" = 1 ]; then
    # one measured run over the selected tiers. The floors are in tools/coverage_floors.json (SPEC R16)
    uv run --group dev python -m coverage erase
    if [ "$INTEGRATION" = 1 ]; then SEL=(); else SEL=(-m "not integration"); fi
    uv run --group dev python -m coverage run -m pytest tools/tests -q -n "$PYTEST_WORKERS" -W error::EncodingWarning ${SEL[@]+"${SEL[@]}"}
    # the floors are checked once, after the Python binding's tests have added their data (step "python")
  else
    uv run --group dev pytest tools/tests -q -n "$PYTEST_WORKERS" -W error::EncodingWarning -m "not integration"
    if [ "$INTEGRATION" = 1 ]; then uv run --group dev pytest tools/tests -q -n "$PYTEST_WORKERS" -W error::EncodingWarning -m integration; fi
  fi
else skip_step "no tool tests yet"; fi
}

step_spec() {
# schemas and versions, the dictionaries of every pack (packs/*/spec), the conformance documents
if [ "$SKIP_TEXT" = 1 ]; then skip_step "--skip-text-checks"
elif [ -f tools/spec_check.py ] && ls packs/*/spec/fields.json >/dev/null 2>&1; then
  uv run --group dev tools/spec_check.py
  uv run --group dev tools/check_schema_freeze.py
else skip_step "no spec check or pack dictionaries yet"; fi
}

step_fixtures() {
if [ -f conformance/MANIFEST.json ] && [ -f tools/make_fixtures.py ]; then uv run tools/make_fixtures.py --check; else skip_step "no fixtures yet"; fi
}

step_rust() {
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
else skip_step "no Cargo workspace yet"; fi
}

step_dependency_policy() {
if [ -f Cargo.toml ] && [ -f deny.toml ] && cargo deny --version >/dev/null 2>&1; then cargo deny check; else skip_step "no Cargo workspace or cargo-deny not installed (just dev-tools)"; fi
}

step_python() {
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
else skip_step "no Python binding yet"; fi
if [ "$COVERAGE" = 1 ] && [ -d tools/tests ]; then SKIPPED=0; uv run --group dev tools/check_coverage.py --python; fi
}

# what the build needs besides pnpm and wasm-pack, checked before anything long runs
javascript_prerequisites() {
  local pattern='"node":[[:space:]]*">=([0-9]+)\.([0-9]+)\.([0-9]+)"' file version="" i
  local want=() have=()
  if ! command -v rustup >/dev/null || ! rustup target list --installed 2>/dev/null | grep -qx 'wasm32-unknown-unknown'; then
    echo "error: the rustup target wasm32-unknown-unknown is not installed; install it with: just dev-tools" \
      "(or: rustup target add wasm32-unknown-unknown)" >&2
    exit 1
  fi
  # the minimum of `engines.node`, read from the package.json that names it
  for file in package.json packages/rigpack-js/package.json; do
    if [ -f "$file" ] && [[ $(<"$file") =~ $pattern ]]; then
      want=("${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" "${BASH_REMATCH[3]}")
      break
    fi
  done
  if [ "${#want[@]}" = 0 ]; then return 0; fi
  if command -v node >/dev/null; then version=$(node --version </dev/null); fi
  pattern='^v([0-9]+)\.([0-9]+)\.([0-9]+)'
  if [[ $version =~ $pattern ]]; then
    have=("${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" "${BASH_REMATCH[3]}")
    for i in 0 1 2; do
      if [ "${have[i]}" -gt "${want[i]}" ]; then return 0; fi
      if [ "${have[i]}" -lt "${want[i]}" ]; then break; fi
      if [ "$i" = 2 ]; then return 0; fi
    done
  fi
  echo "error: Node.js >= ${want[0]}.${want[1]}.${want[2]} is missing (found: ${version:-none}); install it with:" \
    "brew install node (or your package manager, docs/DEVELOPMENT.md)" >&2
  exit 1
}

# the pinned Playwright version: the playwright devDependency of rigpack-js, the one pin
playwright_version() {
  local line version=unknown
  if [ -f packages/rigpack-js/package.json ]; then
    while IFS= read -r line; do
      if [[ $line =~ ^[[:space:]]*\"playwright\":[[:space:]]*\"([^\"]+)\" ]]; then version=${BASH_REMATCH[1]}; break; fi
    done <packages/rigpack-js/package.json
  fi
  printf '%s' "$version"
}

# PW_TEST_CONNECT_WS_ENDPOINT is set: the server must be reachable and have the pinned version (Playwright refuses a
# connection of another version). No skip and no local browser as a fallback
check_playwright_server() {
  if ! pnpm --filter rigpack-js exec node --input-type=module -e "import { chromium } from 'playwright'; const b = await chromium.connect(process.env.PW_TEST_CONNECT_WS_ENDPOINT, { timeout: 30000 }); await b.close()" >/dev/null 2>&1; then
    printf 'failed 0\n' >"$LOGDIR/browser.js"; printf 'failed 0\n' >"$LOGDIR/browser.e2e"
    echo "error: no usable Playwright server at PW_TEST_CONNECT_WS_ENDPOINT=$PW_TEST_CONNECT_WS_ENDPOINT:" \
      "it cannot be reached or has another version than Playwright $(playwright_version)." \
      "Start a matching server with \`just browser-server\`" >&2
    exit 1
  fi
}

# browser_test KEY NAME PACKAGE MODULE COMMAND: runs one browser test and writes its result (and seconds) to
# $LOGDIR/browser.KEY. A skip adds the name to `missing` (the caller's array); a failure ends the step
browser_test() {
  local key=$1 name=$2 pkg=$3 module=$4 started=$SECONDS
  if [ -n "${PW_TEST_CONNECT_WS_ENDPOINT:-}" ] ||
     pnpm --filter "$pkg" exec node --input-type=module -e "import { chromium } from '$module'; import { existsSync } from 'node:fs'; process.exit(existsSync(chromium.executablePath()) ? 0 : 1)" >/dev/null 2>&1; then
    if $5; then
      printf 'ran %s\n' $((SECONDS - started)) >"$LOGDIR/browser.$key"
    else
      printf 'failed %s\n' $((SECONDS - started)) >"$LOGDIR/browser.$key"
      exit 1
    fi
  else
    skip "$name: no browser: playwright's Chromium is not installed (just browser-tier), and PW_TEST_CONNECT_WS_ENDPOINT is not set (a server from just browser-server)"
    printf 'skipped 0\n' >"$LOGDIR/browser.$key"
    missing+=("$name")
  fi
}

step_javascript() {
if [ ! -f pnpm-workspace.yaml ]; then skip_step "no pnpm workspace yet"
elif ! command -v pnpm >/dev/null || ! command -v wasm-pack >/dev/null; then
  # the build of packages/rigpack-js runs wasm-pack on crates/rigpack-wasm. `just dev-tools` installs both (docs/DEVELOPMENT.md)
  skip_step "pnpm or wasm-pack not installed (just dev-tools)"
else
  exec </dev/null  # unattended: no command of this step may wait for input
  javascript_prerequisites
  # no detached git maintenance in the repositories that the tests create: it repacks the objects while the next command
  # (a clone of that repository) still reads them. Added after the caller's own GIT_CONFIG_* entries
  local n=${GIT_CONFIG_COUNT:-0}
  export "GIT_CONFIG_KEY_$n=maintenance.auto" "GIT_CONFIG_VALUE_$n=false" "GIT_CONFIG_COUNT=$((n + 1))"
  pnpm install --frozen-lockfile
  # the requirements (OpenSpec, ADR 0051; `just reqs-validate` runs the same two commands). A text check that sits here, not in
  # its own step, because only this step has node_modules. Skipped with the other text checks, and while no capability exists
  if [ "$SKIP_TEXT" = 1 ]; then skip "requirements: --skip-text-checks"
  elif ! ls openspec/specs/*/spec.md >/dev/null 2>&1; then skip "requirements: no capability in openspec/specs yet"
  else
    export OPENSPEC_TELEMETRY=0 DO_NOT_TRACK=1
    pnpm --silent --filter rigpack-reqs run reqs validate --all --strict --no-interactive
    pnpm --silent --filter rigpack-reqs run reqs validate --archived --no-interactive
  fi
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
    pnpm --filter rigpack-js exec vitest run --coverage "${TIERS[@]}" ${VITEST_WORKERS[@]+"${VITEST_WORKERS[@]}"}
    pnpm --filter rigpack-ui exec vitest run --coverage "${TIERS[@]}" ${VITEST_WORKERS[@]+"${VITEST_WORKERS[@]}"}
    uv run --group dev tools/check_coverage.py --js
  else
    pnpm -r test ${VITEST_WORKERS[@]+"${VITEST_WORKERS[@]}"}
    if [ "$INTEGRATION" = 1 ]; then pnpm -r test:integration ${VITEST_WORKERS[@]+"${VITEST_WORKERS[@]}"}; fi
  fi
  # the browser tier (headless Chromium through playwright; ADR 0028) and the UI end-to-end test (ADR 0030 step 3): part of the
  # integration tier, outside the coverage runs. Each runs on a Playwright server named by PW_TEST_CONNECT_WS_ENDPOINT
  # (`just browser-server` starts one), else on a local Chromium (`just browser-tier` installs it). Without either it is
  # skipped, and with CI set a skip fails the step. Each test writes its result for the timing summary
  if [ "$INTEGRATION" = 1 ]; then
    local missing=()
    if [ -n "${PW_TEST_CONNECT_WS_ENDPOINT:-}" ]; then check_playwright_server; fi
    browser_test js "browser tier" rigpack-js playwright "pnpm --filter rigpack-js run test:browser"
    browser_test e2e "UI end-to-end test" rigpack-ui @playwright/test "pnpm --filter rigpack-ui run test:e2e"
    if [ -n "${CI:-}" ] && [ "${#missing[@]}" -gt 0 ]; then
      echo "error: CI is set and no browser was available for: ${missing[*]}. Install a local Chromium with \`just browser-tier\`," \
        "or set PW_TEST_CONNECT_WS_ENDPOINT to a Playwright server started with \`just browser-server\`" >&2
      exit 1
    fi
  fi
fi
}

# Numbers count from 0 in this order. python builds after rust (one cargo target directory, one build at a time for the
# host), and with coverage after the tool tests, which erase and write the Python coverage data. javascript waits for the
# tool tests, which read sources that its build generates
later "tool tests" step_tool_tests
later "spec" step_spec
later "fixtures" step_fixtures
later "rust" step_rust
later "dependency policy (cargo-deny, deny.toml)" step_dependency_policy
if [ "$COVERAGE" = 1 ]; then later "python" step_python 3 0; else later "python" step_python 3; fi
later "javascript" step_javascript 0
run_later

FINISHED=1
printf '\nall steps done\n'
