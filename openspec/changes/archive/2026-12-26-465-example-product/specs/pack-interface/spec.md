## ADDED Requirements

### Requirement: R7.10 A worked example of a pack and a product outside the kit
The repository SHALL hold a worked example of a pack and a product as they sit in a repository of their own. The example SHALL depend on the kit only through git dependencies at one URL and one tag, and an integration test SHALL build and test it from a clean directory.

Tests: tools/tests/test_example_product.py, examples/product/product/src/lib.rs, examples/product/product/tests/conformance.rs

#### Scenario: The example builds from a clean directory
- **WHEN** the integration test snapshots the kit working tree into a temporary git repository, tags it, copies the example into an empty folder and rewrites only the URL and tag placeholders
- **THEN** the kit crates resolve only from that repository at the tag, and the formatting check and the tests of the example pass

#### Scenario: The manifests name the kit once
- **WHEN** the manifests of the example are read
- **THEN** every kit crate appears once with the same URL and the same tag, no path dependency leaves the example folder, and the conformance runner is a dev-dependency only

### Requirement: R7.11 A product generates its fixtures without its own Rust code
A product SHALL generate its conformance fixtures with its own generator, with no Rust code of its own built or run. The generator SHALL take the gate corpus decisions from the reference gate twin of the kit checkout at the pinned tag.

Tests: tools/tests/test_example_product.py

#### Scenario: The generator runs before any build
- **WHEN** the generator of the example runs in a clean directory before any `cargo build` of the example
- **THEN** it finds the kit checkout of the pinned tag with `cargo metadata`, writes the same bytes on every run, and decides every corpus case with the twin of that checkout

#### Scenario: A changed file is found
- **WHEN** a generated file is changed and the generator runs with `--check`
- **THEN** it exits with a failure
