//! The convert and template cases (SPEC R16, F18, F19): merge into a template, build from defaults and convert,
//! replayed from `conformance/toyclone/{template,convert}/` by the shared harness of `rigpack-conformance`. The kit
//! holds toypacket too, for the conversion of a toypacket image into a toyclone image.

use std::path::{Path, PathBuf};

use rigpack_codec::Kit;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::TOYPACKET;

static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone")
}

#[test]
fn the_kit_with_both_synthetic_packs_is_valid() {
    KIT.validate().unwrap();
}

#[test]
fn every_template_and_convert_case_passes_through_the_shared_harness() {
    let s = rigpack_conformance::convert::run(&KIT, &root());
    assert!(s.merges >= 5 && s.defaults >= 4 && s.converts >= 3, "{s:?}");
    assert!(s.refused >= 3, "{s:?}");
}
