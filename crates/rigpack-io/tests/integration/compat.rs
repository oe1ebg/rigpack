//! The model compatibility of the driver (SPEC G3, R10, R16; capability P45, ADR 0033 approval (e)): the three
//! toyclone scenarios `compat_refused`, `compat_as_is` and `compat_convert` of `conformance/toyclone/driver/`, replayed
//! through the public driver entry and checked in detail.
//!
//! The refused scenario ends with `model-mismatch` after the backup read and sends no write-path frame. The write-as-is
//! scenario sends the image with the radio's model string at the declared position and is otherwise the user's image.
//! The convert scenario sends the result of the named rule over the radio's backup, and that result equals the bytes the
//! fixture generator computed.

use std::collections::BTreeMap;
use std::fs;

use rigpack_io::report::report_json;
use rigpack_io::{Driver, DriverOptions, FakeOpener, Report, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, GatePath};

use super::driver::{all_scenarios, Counted};
use super::root;
use rigpack_spec::schema::validate_def;

/// The write-path blocks that the fake received, as (address, data), in order.
fn written_blocks(opener: &FakeOpener) -> Vec<(usize, Vec<u8>)> {
    let mut out = Vec::new();
    for link in opener.links() {
        for f in link.borrow().sent() {
            if f.path == GatePath::Write && f.bytes.first() == Some(&0x57) {
                let addr = usize::from(f.bytes[1]) << 8 | usize::from(f.bytes[2]);
                let n = usize::from(f.bytes[3]) << 8 | usize::from(f.bytes[4]);
                out.push((addr, f.bytes[5..5 + n].to_vec()));
            }
        }
    }
    out
}

struct Run {
    result: Result<Report, rigpack_io::DriverError>,
    opener: FakeOpener,
    user: Vec<u8>,
    dir: std::path::PathBuf,
    driver: serde_json::Value,
}

fn run(name: &str) -> Run {
    let files = all_scenarios().remove(name).unwrap();
    let first = files[0].1["driver"].clone();
    let user = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakeOpener::new(transcripts);
    let dir = std::env::temp_dir().join(format!("rigpack-compat-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let driver = Driver::<TcGate>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        allow_unverified: first["allow_unverified"] == true,
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    });
    let result = driver.write(user.clone(), &mut opener, &mut Counted(0));
    Run {
        result,
        opener,
        user,
        dir,
        driver: first,
    }
}

/// The image the radio ends up with: the saved backup with every written block laid over it.
fn final_image(r: &Run, backup: &[u8]) -> Vec<u8> {
    let mut image = backup.to_vec();
    for (addr, data) in written_blocks(&r.opener) {
        image[addr..addr + data.len()].copy_from_slice(&data);
    }
    image
}

#[test]
fn an_undeclared_pair_ends_with_model_mismatch_naming_both_models_and_sends_no_write_frame() {
    let r = run("compat_refused");
    let e = r.result.as_ref().unwrap_err();
    assert_eq!(e.code(), "model-mismatch");
    let text = e.to_string();
    assert!(text.contains("TC1F") && text.contains("TC1A"), "{text}");
    assert_eq!(r.opener.attempts(), 1, "only the backup session ran");
    assert!(written_blocks(&r.opener).is_empty());
    for link in r.opener.links() {
        assert!(link
            .borrow()
            .sent()
            .iter()
            .all(|f| f.path == GatePath::Read));
    }
    // no backup was saved
    assert_eq!(fs::read_dir(&r.dir).unwrap().count(), 0);
    fs::remove_dir_all(&r.dir).unwrap();
}

#[test]
fn a_write_as_is_pair_sends_the_user_image_with_the_radios_model_string() {
    let r = run("compat_as_is");
    let Ok(Report::Written(w)) = &r.result else {
        panic!("{:?}", r.result);
    };
    let backup = fs::read(&w.backup).unwrap();
    let written = final_image(&r, &backup);
    // the sent image differs from the user's image at the declared position only, where it is the radio's text
    let positions = TcGate::compat().positions().to_vec();
    assert_eq!(positions.len(), 1);
    let p = positions[0];
    assert_eq!(&r.user[p.offset..p.offset + p.size], b"TC1E");
    assert_eq!(&backup[p.offset..p.offset + p.size], b"TC1A");
    let mut expect = r.user.clone();
    expect[p.offset..p.offset + p.size].copy_from_slice(&backup[p.offset..p.offset + p.size]);
    assert_eq!(written, expect);
    // the generator's expectation: the bytes of image_a_edit
    let edit = fs::read(root().join("toyclone/files/image_a_edit.tcimg")).unwrap();
    assert_eq!(written, edit);
    let json = report_json(r.result.as_ref().unwrap(), &[]);
    validate_def("machine_results.schema.json", "report", &json, "as is")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(json["compatibility"], r.driver["compatibility"]);
    assert_eq!(json["compatibility"]["outcome"], "write-as-is");
    fs::remove_dir_all(&r.dir).unwrap();
}

#[test]
fn a_convert_pair_sends_the_result_of_the_named_rule_over_the_radios_backup() {
    let r = run("compat_convert");
    let Ok(Report::Written(w)) = &r.result else {
        panic!("{:?}", r.result);
    };
    let backup = fs::read(&w.backup).unwrap();
    let written = final_image(&r, &backup);
    let params = BTreeMap::from([("offset_scale".to_string(), 1)]);
    let converted = TcGate::convert_image("image_scaled", &params, &r.user, &backup).unwrap();
    assert_eq!(written, converted);
    // the generator's expectation: the user's image with the radio's model code (offset_scale 1 changes no value)
    let mut expect = r.user.clone();
    expect[4..8].copy_from_slice(b"TC1A");
    assert_eq!(converted, expect);
    let json = report_json(r.result.as_ref().unwrap(), &[]);
    validate_def("machine_results.schema.json", "report", &json, "convert")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(json["compatibility"], r.driver["compatibility"]);
    assert_eq!(json["compatibility"]["conversion"], "image_scaled");
    fs::remove_dir_all(&r.dir).unwrap();
}

#[test]
fn the_dry_run_of_a_declared_image_model_lists_its_pairs() {
    let all = all_scenarios();
    let image = fs::read(
        root().join(
            all["compat_convert"][0].1["driver"]["image"]
                .as_str()
                .unwrap(),
        ),
    )
    .unwrap();
    let mut opener = FakeOpener::new(Vec::new());
    let report = Driver::<TcGate>::new(DriverOptions::default())
        .write(image, &mut opener, &mut Counted(0))
        .unwrap();
    assert_eq!(opener.attempts(), 0);
    let json = report_json(&report, &[]);
    validate_def("machine_results.schema.json", "report", &json, "dry run")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        json["compatibility"],
        serde_json::json!([{"radio": "TC1A", "outcome": "convert", "conversion": "image_scaled"}])
    );
}
