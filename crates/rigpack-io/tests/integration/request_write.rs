//! The request-driven write (SPEC R10, R16; schema 0.3.15, capability P26, ADR 0026 option 2) against the recorded
//! scenarios of `conformance/toypacket/request_write/`: the transcripts, in order, are the links a fake packet opener
//! hands out; the driver writes the scenario's image with the toypacket driver pack. In `success` the radio asks for
//! slices in its own order and size, repeats one request and skips the slices that equal the backup: the driver checks
//! every data frame against the approved image before the gate, sends it, and the read-back compares equal. In
//! `out_of_image` the radio asks beyond the image: the driver ends with `served-bytes-differ` and sends no data frame.

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;

use rigpack_io::{Clock, Driver, DriverOptions, FakePacketOpener, Report, Transcript};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::Millis;

use super::root;

struct Quiet;

impl Clock for Quiet {
    fn sleep(&mut self, _ms: Millis) {}
}

/// The scenarios named by the manifest: scenario -> its transcripts in file order (name, document).
fn scenarios() -> BTreeMap<String, Vec<(String, Value)>> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let mut out: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
    for key in manifest["files"].as_object().unwrap().keys() {
        let Some(rest) = key.strip_prefix("toypacket/request_write/") else {
            continue;
        };
        let Some((scenario, file)) = rest.split_once('/') else {
            continue;
        };
        if !file.ends_with(".json") {
            continue;
        }
        let doc: Value = serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
        out.entry(scenario.to_string())
            .or_default()
            .push((file.to_string(), doc));
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}

fn replay(name: &str) -> (Result<Report, rigpack_io::DriverError>, FakePacketOpener) {
    let all = scenarios();
    let files = &all[name];
    let first = &files[0].1["driver"];
    let image = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "rigpack-request-write-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakePacketOpener::new(transcripts);
    let driver = Driver::<TpGate>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        ..DriverOptions::default()
    });
    let result = driver.write_packets(image, &mut opener, &mut Quiet);
    fs::remove_dir_all(&dir).unwrap();
    (result, opener)
}

#[test]
fn every_request_write_transcript_validates_and_names_its_scenario() {
    let all = scenarios();
    let names: Vec<&str> = all.keys().map(String::as_str).collect();
    assert_eq!(names, ["forms", "out_of_image", "success"]);
    for (name, files) in &all {
        for (i, (file, doc)) in files.iter().enumerate() {
            assert!(file.starts_with(&format!("{:02}-", i + 1)), "{name}/{file}");
            Transcript::from_json(doc).unwrap_or_else(|e| panic!("{name}/{file}: {e}"));
            assert_eq!(doc["driver"]["scenario"], name.as_str());
        }
    }
}

#[test]
fn the_success_scenario_writes_at_the_radios_requests_and_reads_back_equal() {
    let (result, opener) = replay("success");
    let Ok(Report::Written(w)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(w.reconnect_attempts, 1);
    // the backup, the write and the read-back session opened, and every recorded frame was sent
    assert_eq!(opener.attempts(), 3);
    for link in opener.links() {
        assert_eq!(link.borrow().unconsumed_sends(), 0, "a send is left");
    }
}

/// Schema 0.3.30: the same write, but the radio's requests are bit-field messages in a short and a long form. The driver
/// decodes each request with the declaration, serves exactly the requested slice of the approved image and reads back equal.
#[test]
fn the_forms_scenario_writes_at_requests_in_a_short_and_a_long_form_and_reads_back_equal() {
    let (result, opener) = replay("forms");
    let Ok(Report::Written(w)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(w.reconnect_attempts, 1);
    assert_eq!(opener.attempts(), 3);
    for link in opener.links() {
        assert_eq!(link.borrow().unconsumed_sends(), 0, "a send is left");
    }
}

#[test]
fn the_refused_scenario_ends_with_served_bytes_differ_and_sends_no_data_frame() {
    let (result, opener) = replay("out_of_image");
    let e = result.expect_err("the range outside the image is refused");
    assert_eq!(e.code(), "served-bytes-differ", "{e}");
    assert_eq!(rigpack_io::report::exit_of_code(e.code()), 4);
    // the backup and the write session opened, nothing opened after the refusal
    assert_eq!(opener.attempts(), 2);
    let write = opener.links()[1].borrow();
    assert_eq!(write.unconsumed_sends(), 0);
    // enter, ident and the three backup reads: no write block followed
    assert_eq!(
        write.sent().len(),
        5,
        "only the backup read of the write session"
    );
}
