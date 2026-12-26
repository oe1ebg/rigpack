//! A value that means not set (ADR 0052, SPEC R6.5) over the conformance fixtures of toyclone: the offset of a channel
//! (range 5 to 50000, `unset_value` 0) takes 0 in an edit, and any other value outside its range is refused. The check
//! mutants, the document schema case and the conversion cases of the same facts run through the shared runner.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use rigpack_codec::edit_api::channels_set;
use rigpack_codec::{Error, ExportOptions, Kit};
use rigpack_pack_toyclone::TOYCLONE;

static KIT: Kit = Kit::new(&[&TOYCLONE]);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone")
}

fn fixture() -> Vec<u8> {
    fs::read(root().join("files/image_a_basic.tcimg")).unwrap()
}

fn offset_of_slot_2(bytes: &[u8]) -> u16 {
    let at = 98 + 2 * 16 + 4;
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

#[test]
fn an_edit_to_the_unset_value_is_applied_and_another_value_outside_the_range_is_refused() {
    let p = KIT.parse(&fixture()).unwrap();
    assert_eq!(offset_of_slot_2(p.bytes()), 7600 / 5);
    // 0 is the value that means not set: applied, stored as 0 and exported as 0
    let r = channels_set(&KIT, &p, "tc.channels", 2, &json!({"offset_khz": 0})).unwrap();
    assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    let bytes = r.outcome.bytes.unwrap();
    assert_eq!(offset_of_slot_2(&bytes), 0);
    let doc = KIT
        .parse(&bytes)
        .unwrap()
        .export(ExportOptions::default())
        .unwrap();
    assert_eq!(doc["channels"][2]["offset_khz"], 0);
    // the lowest value of the range is applied too
    let r = channels_set(&KIT, &p, "tc.channels", 2, &json!({"offset_khz": 5})).unwrap();
    assert_eq!(offset_of_slot_2(&r.outcome.bytes.unwrap()), 1);
    // any other value outside the range is refused with the message of a field without unset_value
    for v in [1, 4, 50005] {
        let e = channels_set(&KIT, &p, "tc.channels", 2, &json!({"offset_khz": v})).unwrap_err();
        let Error::Request(m) = e else {
            panic!("{e:?}")
        };
        assert_eq!(m, "offset_khz: outside the range 5 to 50000", "{v}");
    }
}

#[test]
fn the_new_check_mutants_and_cases_are_in_the_conformance_tree() {
    let has = |p: &str| root().join(p).exists();
    for p in [
        "check/unset_value_stored.findings.json",
        "check/unset_value_range_exceeded.findings.json",
        "schema/unset_value_outside.json",
        "convert/container_unset_template/case.json",
        "convert/container_unset_defaults/case.json",
    ] {
        assert!(has(p), "{p}");
    }
    let found: Value = serde_json::from_slice(
        &fs::read(root().join("check/unset_value_stored.findings.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(found["findings"], json!([]));
}
