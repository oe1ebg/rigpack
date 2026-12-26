# Design

- The example pins the kit with a git tag (R17.4: Cargo consumers pin a tag). A tag names one commit. KIT_GIT_URL and KIT_TAG are the only placeholders. The integration test rewrites them to a local snapshot repository.
- The example lives in `examples/product/`, outside the kit workspace and outside the layout of `packs/` and `products/`. The pack id is `toyexample`.
- The generated corpus and the lock of the example are not tracked. A real product commits both.
- The generator finds the kit checkout through `cargo metadata`. That command resolves git dependencies and compiles nothing, so the generator runs before any build of the example.
- No ADR: the example adds no decision that is hard to reverse.
