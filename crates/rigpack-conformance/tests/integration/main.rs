//! Integration tier of the conformance harness (SPEC R16, R11): detection with both synthetic packs in one kit. Every
//! fixture of `conformance/toyclone/files/` and `conformance/toypacket/files/` is one format of one pack, and every
//! mutant of their `check/` directories is loosely identified by exactly one format (never claimed by two). Each
//! pack's own tests read only that pack's fixtures; this test is the one place that reads both.
//!
//! Run with `cargo test -p rigpack-conformance --features integration`.
#![cfg(feature = "integration")]

use std::fs;
use std::path::{Path, PathBuf};

use rigpack_codec::Kit;
use rigpack_conformance::fixtures;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::TOYPACKET;

/// The deterministic seed source of the tests (the plain imports of the masked fixtures draw from it).
static SEEDS: rigpack_codec::DeterministicSeeds = rigpack_codec::DeterministicSeeds::new(1);

static BOTH: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]).with_seed_source(&SEEDS);

/// The packs of the kit: id and the extensions of its byte files.
const PACKS: [(&str, &[&str]); 2] = [
    ("toyclone", &["tcimg", "tcx", "tcb", "tcl", "tcn"]),
    ("toypacket", &["tpimg", "tpc", "tps", "tpn", "tpk", "tpq"]),
];

fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance")
}

/// (pack, format) of every format that detects the bytes.
fn formats(bytes: &[u8]) -> Vec<(String, String)> {
    let mut hits = Vec::new();
    for p in BOTH.packs() {
        for f in p.formats() {
            if f.detect(bytes).is_some() {
                hits.push((p.id().to_owned(), f.key().to_owned()));
            }
        }
    }
    hits
}

#[test]
fn the_kit_accepts_both_packs() {
    BOTH.validate().unwrap();
}

#[test]
fn detection_with_both_packs_finds_exactly_one_hit_for_every_fixture() {
    let mut n = 0;
    for (pack, exts) in PACKS {
        for (name, path) in fixtures(&conformance().join(pack).join("files"), exts) {
            let bytes = fs::read(&path).unwrap();
            let hits = formats(&bytes);
            assert_eq!(hits.len(), 1, "{pack}/{name}: {hits:?}");
            assert_eq!(hits[0].0, pack, "{pack}/{name}");
            assert_eq!(BOTH.detect(&bytes).unwrap().2.pack, pack, "{pack}/{name}");
            n += 1;
        }
    }
    for (pack, exts) in PACKS {
        for (name, path) in fixtures(&conformance().join(pack).join("check"), exts) {
            let bytes = fs::read(&path).unwrap();
            assert!(formats(&bytes).len() <= 1, "{pack}/check/{name}");
            let loose = BOTH
                .packs()
                .iter()
                .flat_map(|p| p.formats().iter())
                .filter(|f| f.identify_loose(&bytes))
                .count();
            assert_eq!(
                loose, 1,
                "{pack}/check/{name}: identified by one format of one pack"
            );
            n += 1;
        }
    }
    assert!(n > 20, "{n} files");
}
