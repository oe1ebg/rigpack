//! The integration tests of the product: the shared runner and the gate replay of `rigpack-conformance` over the
//! product's own conformance folder. `tools/make_fixtures.py` writes it before this test runs.

use std::path::{Path, PathBuf};

use rigpack_conformance::{files, gate};
use toyexample::ExampleGate;
use toyexample_product::KIT;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../conformance/toyexample")
}

#[test]
fn the_shared_runner_passes_over_every_fixture() {
    let s = files::run(&KIT, &root(), &["exp"]);
    assert!(s.files >= 2 && s.mutants >= 2 && s.documents >= 2, "{s:?}");
    assert!(s.manifest >= 10, "{} manifest entries", s.manifest);
}

#[test]
fn the_gate_replays_the_corpus_of_the_twin() {
    let n = gate::replay::<ExampleGate>(&root().join("gate/corpus.json"));
    assert!(n.cases > 100, "{} cases", n.cases);
    // the pack registers no refinement: every case decides exactly as the twin
    assert_eq!(n.exact, n.cases);
    assert!(n.admitting_entries.contains("rd_block"), "{n:?}");
}
