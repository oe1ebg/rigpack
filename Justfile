# Runbook for recurring tasks. `just` lists them. Every recipe is a thin wrapper. The logic lives in tools/.

set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

# unit tier, as CI runs it (add --integration or --coverage as arguments)
ci *ARGS:
    tools/ci.sh {{ARGS}}

# install the pinned developer tools (cargo-llvm-cov, cargo-deny, wasm-pack, pnpm; versions in tools/build_deps.json)
dev-tools:
    uv run tools/install_dev_tools.py

# fetch the pinned build-time dependencies into .cache/build-deps/
deps:
    uv run tools/fetch_build_deps.py

# unit tests of the repository tools
test-tools:
    uv run --group dev pytest tools/tests -q

# dependency policy of the Rust workspace: licences, RustSec advisories, bans, sources (deny.toml; needs `just dev-tools`)
audit:
    cargo deny check

# deny-list grep over all tracked files (needs RIGPACK_DENY_LIST from the local brief)
deny:
    uv run tools/check_deny_list.py

# install the git pre-commit hooks
hooks:
    uvx pre-commit install

# run every pre-commit hook on all files
pre-commit:
    uvx pre-commit run --all-files
