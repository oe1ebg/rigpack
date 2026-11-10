# Development setup

Everything a developer machine needs to build, test and check this repository. There are two kinds of dependency:
**system tools** that you install once with your package manager, and **pinned dev tools** whose exact versions live in
`tools/build_deps.json` and that `just dev-tools` installs. CI installs the exact pins with `--exact`. Locally, a version with
the same major version (the same minor version for 0.x) is accepted.

## System tools

| Tool | Why | macOS (Homebrew) | Debian/Ubuntu |
|---|---|---|---|
| rustup | the Rust toolchain pinned in `rust-toolchain.toml` | `brew install rustup` | the rustup installer or `apt install rustup` |
| uv | every Python tool in `tools/` (never `pip install` into the system Python) | `brew install uv` | the uv installer |
| just | the runbook (`just` lists the recipes) | `brew install just` | `apt install just` |
| Java runtime and kaitai-struct-compiler 0.11 | compiling `.ksy` files (from K1) | `brew install kaitai-struct-compiler` | the `.deb` of the kaitai release (CI: `tools/build_deps.json`) |
| Node.js | the JavaScript workspace (from K3) | `brew install node` | `apt install nodejs` |
| git, pre-commit | commits and the local hooks | `brew install git`. pre-commit runs through `uvx` (`just hooks`) | `apt install git` |

## Pinned dev tools (`tools/build_deps.json`, `just dev-tools`)

| Tool | Pinned | Why | Installed by |
|---|---|---|---|
| cargo-llvm-cov | 0.9.1 | Rust coverage and its floors | `cargo install --locked`, plus the rustup component `llvm-tools-preview` |
| cargo-deny | 0.20.2 | dependency policy: licences, advisories, bans, sources (`just audit`, `deny.toml`) | `cargo install --locked` |
| wasm-pack | 0.15.0 | builds `crates/rigpack-wasm` for `packages/rigpack-js` | `cargo install --locked`, plus the rustup target `wasm32-unknown-unknown` |
| pnpm | 12.15.0 | the JavaScript workspace | `npm install -g` |

Download-only build dependencies (Mermaid for the docs, the kaitai `.deb` in CI) are pinned by version and sha256 in the same
file. `just deps` fetches them into the git-ignored `.cache/`.

Adding a tool to either list is a dependency decision for the owner. A new pinned tool goes into `tools/build_deps.json` and
into the table above. A test checks that every pinned tool is listed here.

## The deny list

The deny list holds words and paths that must never appear in this repository. It is not stored here. It lives in the
git-ignored `.local/` directory, in a file that you keep, with one regular expression per line. Put the deny lists of both
products in it. Then export it:

```sh
export RIGPACK_DENY_LIST="$(cat .local/deny-list.txt)"
```

The `deny-list` pre-commit hook and `just deny` fail while the variable is unset or empty. CI reads it from the
`RIGPACK_DENY_LIST` secret.

## Extra data signatures

`tools/check_no_radio_data.py` blocks radio images, captures and vendor files by extension, directory and content. It ships no
signature of a real radio. To add some, put a JSON file at `.local/signatures.json` (or name another file in
`RIGPACK_EXTRA_SIGNATURES`). The format is in the docstring of the tool.

## First time

```sh
just dev-tools        # pinned dev tools
just deps             # pinned downloads
just hooks            # pre-commit hooks
just ci               # the unit tier. Also: just ci --integration, just ci --coverage
```
