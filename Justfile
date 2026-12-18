# Runbook for recurring tasks. `just` lists them. Every recipe is a thin wrapper. The logic lives in tools/.

set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

# unit tier, as CI runs it (add --integration or --coverage as arguments)
ci *ARGS:
    tools/ci.sh {{ARGS}}

# build the warm target copy named by RIGPACK_WARM_TARGET from this clean checkout of main (local trial; run by hand)
warm-refresh:
    uv run tools/warm_target.py refresh

# remove the warm target copy named by RIGPACK_WARM_TARGET
warm-clear:
    uv run tools/warm_target.py clear

# benchmark today against the warm clone in a dedicated worktree (deletes its target; needs an idle machine)
bench-cache WORKDIR *ARGS:
    uv run tools/bench_cache.py --workdir {{WORKDIR}} {{ARGS}}

# bump the workspace version and write the CHANGELOG section (commits nothing; see docs/RELEASING.md)
release-bump VERSION *ARGS:
    uv run tools/release.py bump {{VERSION}} {{ARGS}}

# schemas, pack dictionaries and conformance documents (R3); needs the uv dev group (jsonschema)
spec:
    uv run --group dev tools/spec_check.py

# regenerate the synthetic conformance fixtures (conformance/, MANIFEST.json)
fixtures:
    uv run tools/make_fixtures.py

# check that conformance/ is what the generator makes
fixtures-check:
    uv run tools/make_fixtures.py --check

# install playwright's Chromium for the browser tier of packages/rigpack-js and the UI end-to-end test of packages/rigpack-ui
# (both use the same playwright version, so one browser serves both; ci.sh skips each tier without it)
browser-tier:
    pnpm --filter rigpack-js exec playwright install chromium

# install the pinned developer tools (cargo-llvm-cov, cargo-deny, wasm-pack, pnpm, betterleaks; versions in tools/build_deps.json)
dev-tools:
    uv run tools/install_dev_tools.py

# unit tests of the repository tools
test-tools:
    uv run --group dev pytest tools/tests -q

# dependency policy of the Rust workspace: licences, RustSec advisories, bans, sources (deny.toml; needs `just dev-tools`)
audit:
    cargo deny check

# deny-list grep over all tracked files (needs RIGPACK_DENY_LIST from the local brief)
deny:
    uv run tools/check_deny_list.py

# secret scan with the pinned betterleaks; mode: --tree (default), --staged or --history (needs `just dev-tools`)
secrets mode="--tree":
    uv run tools/check_secrets.py {{mode}}

# install the git pre-commit hooks
hooks:
    uvx pre-commit install

# run every pre-commit hook on all files
pre-commit:
    uvx pre-commit run --all-files

# build the test product's Python wheel into its environment and run both Python tiers (ADR 0024)
py:
    uv run --project products/testkit/py maturin develop -m products/testkit/py/Cargo.toml --features fake-radios
    uv run --project products/testkit/py pytest products/testkit/py/tests
