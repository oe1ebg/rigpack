# Example product: a pack and a product outside the kit

This folder shows a product as it sits in a repository of its own. It has a Cargo workspace of its own and uses the kit
only through git dependencies at one tag (SPEC R7.10). Everything in it is made up: the radio "TX-1" and its pack
`toyexample` describe no real radio.

| Path | What it is |
| --- | --- |
| `Cargo.toml` | the workspace. It names each kit crate once, with one URL and one tag |
| `packs/toyexample/` | the pack: `spec/` dictionaries embedded with `embed_spec!`, one file format (`ex_plan`, `.exp`), a protocol with a read allowlist, a write set, one opt-in and one deny rule, and `GatePack` |
| `product/` | the product: a static `Kit` and a test that calls `Kit::validate()`; the integration test runs the shared conformance runner and the gate replay |
| `tools/make_fixtures.py` | the product's own fixture generator (Python 3.9+, standard library only) |
| `conformance/` | the generated fixtures and `MANIFEST.json` (not tracked here) |

## Adapt it

1. Copy the folder to the new repository. Replace `KIT_GIT_URL` in `Cargo.toml` with the kit's repository. The example
   needs a kit release that carries the 1.x kit schemas. The tag v0.2.0 is too old and the example fails with it. Until
   such a release exists, pin one kit commit: in every kit dependency, replace `tag = "KIT_TAG"` with `rev = "<commit>"`.
2. Rename the pack, its id (`GatePack::ID` and `Pack::id` are the same constant) and its spec. Replace the made-up facts.
   Mark every statement with evidence (`C`, `E` or `?`).
3. Change the facts in `tools/make_fixtures.py` to match. The generator keeps its own copy of the facts, so it checks the
   pack and does not repeat it.
4. Commit `Cargo.lock` and `conformance/`. This example leaves them out because it generates them: remove the lines
   `/conformance/` and `/Cargo.lock` from the copied `.gitignore`.

## Fixtures

```sh
python3 tools/make_fixtures.py          # write conformance/
python3 tools/make_fixtures.py --check  # compare conformance/ with a fresh run
```

The generator runs before any `cargo build`. It finds the kit checkout of the pinned tag with `cargo metadata`, which
resolves the git dependencies and compiles nothing. `--kit-root PATH` names a checkout instead. It imports that checkout's
`tools/protocol_gate.py`, the reference gate twin, and decides every case of the gate corpus with it (SPEC R7.11).

## Build and test

```sh
python3 tools/make_fixtures.py
cargo fmt --check
cargo test --workspace
```

`tools/tests/test_example_product.py` of the kit runs these steps from a clean directory against a snapshot of the kit
working tree. See "Using the kit crates from a product" in `docs/DEVELOPMENT.md`.
