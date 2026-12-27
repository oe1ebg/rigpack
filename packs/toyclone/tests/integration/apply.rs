//! The apply cases (SPEC R5.10, ADR 0053): a configuration over a base file, replayed from
//! `conformance/toyclone/apply/` by the shared harness of `rigpack-conformance`.

use std::path::{Path, PathBuf};

use rigpack_codec::Kit;
use rigpack_pack_toyclone::TOYCLONE;

static KIT: Kit = Kit::new(&[&TOYCLONE]);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone")
}

#[test]
fn every_apply_case_passes_through_the_shared_harness() {
    let s = rigpack_conformance::apply::run(&KIT, &root());
    for name in [
        "01_slot_in_place",
        "07e1_header_magic_refused",
        "07f_full_export_unchanged",
        "07g_container_setting",
        "07h_firmware_differs",
        "14_nothing_changes",
    ] {
        assert!(s.names.iter().any(|n| n == name), "no case {name}: {s:?}");
    }
    assert!(s.applied >= 14 && s.refused >= 9, "{s:?}");
}

#[test]
fn the_plain_export_of_one_image_applies_over_another_image_with_other_counts() {
    let files = root().join("files");
    let parse = |name: &str| {
        KIT.parse(&std::fs::read(files.join(name)).unwrap())
            .unwrap()
    };
    let (a, empty) = (parse("image_a_basic.tcimg"), parse("image_a_empty.tcimg"));
    let export = |p: &rigpack_codec::Parsed| rigpack_conformance::kit_export(&KIT, p);
    let mut cfg = export(&a);
    // the header values of the other unit are not set: they are taken out
    let header = cfg["header"].as_object_mut().unwrap();
    header.retain(|k, _| k == "magic" || k == "model_code");
    let out = match KIT
        .apply(&empty, &cfg, &rigpack_codec::ApplyOptions::default())
        .unwrap()
    {
        rigpack_codec::ApplyOutcome::Applied { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    };
    let got = export(&KIT.parse(&out).unwrap());
    let want = export(&a);
    assert_eq!(got["channels"], want["channels"]);
    assert_eq!(got["slots"], want["slots"]);
    for key in ["scan_list", "squelch", "step_hz", "timeout_s", "title"] {
        assert_eq!(got["settings"][key], want["settings"][key], "{key}");
    }
    // the other unit's header and secret stay
    assert_eq!(got["header"], export(&empty)["header"]);
}
