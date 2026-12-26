# A worked example of a pack and a product outside the kit

## Why

A product lives in a repository of its own and takes the kit as git dependencies. The repository has no example of that shape: the synthetic packs sit inside the kit workspace and use path dependencies. A product author has to guess how the manifests, the fixture generator and the conformance tests fit together without the kit's own tools.

## What changes

- `examples/product/` is a product in the shape of its own repository: a Cargo workspace of its own that names every kit crate once, as a git dependency at one URL and one tag. It holds a made-up pack (`toyexample`) and a product crate with a `Kit::validate()` test.
- The example has its own fixture generator in Python (standard library only) and its own conformance folder. The generator takes the gate decisions from the twin `tools/protocol_gate.py` of the kit checkout at the pinned tag. It finds that checkout with `cargo metadata`, which builds no Rust code.
- An integration test builds and tests the example from a clean directory against a snapshot of the working tree.
- R7.10 and R7.11 are ADDED to the pack-interface capability.
- `docs/PACKS.md`, `docs/DEVELOPMENT.md`, `docs/ARCHITECTURE.md` and `AGENTS.md` name the example.

## Impact

No change to a crate, a schema or a gate rule. The generated fixtures and the lock of the example are not tracked.
