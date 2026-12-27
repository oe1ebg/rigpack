//! The apply cases (SPEC R5.10, ADR 0053): a configuration over a base file, replayed from
//! `conformance/toypacket/apply/` by the shared harness of `rigpack-conformance`.

use std::path::{Path, PathBuf};

use rigpack_codec::Kit;
use rigpack_pack_toypacket::TOYPACKET;

static KIT: Kit = Kit::new(&[&TOYPACKET]);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toypacket")
}

#[test]
fn every_apply_case_passes_through_the_shared_harness() {
    let s = rigpack_conformance::apply::run(&KIT, &root());
    for name in [
        "t02_7a_reference_to_new_entry",
        "t03_7b_delete_with_referrer_changed",
        "t06_7c_derived_field",
        "t08_7d_zone_value",
        "t09a_7e_header_magic",
        "t12a_7g_sealed_file",
        "t12b_7g_container_file",
        "t10_7h_firmware_differs",
    ] {
        assert!(s.names.iter().any(|n| n == name), "no case {name}: {s:?}");
    }
    assert!(s.applied >= 10 && s.refused >= 5, "{s:?}");
}
