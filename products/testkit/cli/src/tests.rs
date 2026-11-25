//! Unit tier: the product declaration.

use std::path::Path;

use super::*;

#[test]
fn the_product_is_the_test_product() {
    assert_eq!(PRODUCT.name, "rigpack-testkit");
    assert_eq!(PRODUCT.version, env!("CARGO_PKG_VERSION"));
    assert!(PRODUCT.about.contains("test product"));
    assert!(PRODUCT.extensions.is_empty());
}

#[test]
fn the_kit_holds_toyclone_and_toypacket_in_order() {
    let ids: Vec<&str> = PRODUCT.kit.packs().iter().map(|p| p.id()).collect();
    assert_eq!(
        ids,
        [
            rigpack_pack_toyclone::PACK_ID,
            rigpack_pack_toypacket::PACK_ID
        ]
    );
    PRODUCT.kit.validate().unwrap();
}

#[test]
fn the_radios_are_the_two_gates() {
    let ids: Vec<&str> = PRODUCT.radios.iter().map(RadioEntry::id).collect();
    // each gate's `GatePack::ID` is its pack's id
    assert_eq!(
        ids,
        [
            rigpack_pack_toyclone::PACK_ID,
            rigpack_pack_toypacket::PACK_ID
        ]
    );
}

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") && p.file_name().unwrap() != "tests.rs" {
            out.push((
                p.display().to_string(),
                std::fs::read_to_string(&p).unwrap(),
            ));
        }
    }
}

#[test]
fn the_source_reads_nothing_and_names_no_session_or_transport() {
    let mut all = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
    assert!(!all.is_empty());
    for (file, text) in &all {
        for word in [
            "env::",
            "std::fs",
            "run_with",
            "mcp_with",
            "RadioIo",
            "rigpack_io",
            "FakeOpener",
            "run_session",
            "GatedFrame",
        ] {
            assert!(!text.contains(word), "{file} holds {word}");
        }
    }
}
