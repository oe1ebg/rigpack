//! `capture export` and the pcapng input of `capture import` and `capture decode` over the made-up fixtures of
//! `conformance/toyclone/capture_export/` (SPEC R13, R16, P50), through `rigpack_cli::run_with`. Nothing is opened.

use std::fs;

use serde_json::Value;

use rigpack_io::{pcapng, Transcript};

use crate::common::{assert_cli, conformance, Dir, Rig};

fn fixture(name: &str) -> Vec<u8> {
    fs::read(conformance(&format!("toyclone/capture_export/{name}"))).unwrap()
}

fn path(name: &str) -> String {
    conformance(&format!("toyclone/capture_export/{name}"))
        .to_string_lossy()
        .into_owned()
}

fn expected() -> Value {
    serde_json::from_slice(&fixture("expected.json")).unwrap()
}

#[test]
fn an_export_writes_the_generators_pcapng_and_prints_a_valid_result() {
    let rig = Rig::none();
    let d = Dir::new("pcap-export");
    let o = rig.run(&[
        "capture",
        "export",
        "--json",
        "--out",
        &d.path("out.pcapng"),
        &path("session.transcript.json"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(d.get("out.pcapng"), fixture("session.pcapng"));
    let j: Value = serde_json::from_str(o.out.trim()).unwrap();
    assert_cli("capture_export", &j);
    assert_eq!(j["events"], expected()["event_count"]);
    assert_eq!(j["cut_off"], false);
    assert_eq!(rig.opens(), 0);
    // an existing output is refused and left alone, unless --force
    fs::write(d.0.join("keep"), b"keep").unwrap();
    let args = [
        "capture",
        "export",
        "--out",
        &d.path("keep"),
        &path("session.transcript.json"),
    ];
    assert_ne!(rig.run(&args).code, 0);
    assert_eq!(d.get("keep"), b"keep");
    let mut forced = args.to_vec();
    forced.insert(2, "--force");
    assert_eq!(rig.run(&forced).code, 0);
    assert_eq!(d.get("keep"), fixture("session.pcapng"));
}

#[test]
fn an_export_of_a_cut_log_reports_the_cut_and_a_foreign_file_fails_naming_it() {
    let rig = Rig::none();
    let d = Dir::new("pcap-export-cut");
    let o = rig.run(&[
        "capture",
        "export",
        "--json",
        "--out",
        &d.path("out"),
        &path("session.cut.pcapng"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let j: Value = serde_json::from_str(o.out.trim()).unwrap();
    assert_cli("capture_export", &j);
    assert_eq!(j["cut_off"], true);
    assert_eq!(j["cut_offset"], expected()["cut_offset"]);
    assert_eq!(j["events"], expected()["complete_events_of_cut"]);
    fs::write(d.0.join("junk.txt"), b"this is not a capture\n").unwrap();
    let o = rig.run(&[
        "capture",
        "export",
        "--out",
        &d.path("out2"),
        &d.path("junk.txt"),
    ]);
    assert_ne!(o.code, 0);
    assert!(o.err.contains("junk.txt"), "{}", o.err);
    assert!(!d.has("out2"));
}

#[test]
fn an_import_of_the_pcapng_gives_the_generators_transcript_without_a_model() {
    let rig = Rig::none();
    let d = Dir::new("pcap-import");
    let o = rig.run(&[
        "capture",
        "import",
        "--json",
        "--out",
        &d.path("t.json"),
        &path("session.pcapng"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let j: Value = serde_json::from_str(o.out.trim()).unwrap();
    assert_cli("capture_import_pcapng", &j);
    assert_cli("capture_import_result", &j);
    let got = Transcript::from_json_str(std::str::from_utf8(&d.get("t.json")).unwrap()).unwrap();
    let want = Transcript::from_json_str(
        std::str::from_utf8(&fixture("session.transcript.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(got, want);
    // without --out the transcript is on stdout
    let o = rig.run(&["capture", "import", &path("session.pcapng")]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(Transcript::from_json_str(&o.out).unwrap(), want);
    // the extension decides nothing
    let copy = d.path("log.txt");
    fs::write(&copy, fixture("session.pcapng")).unwrap();
    assert_eq!(rig.run(&["capture", "import", &copy]).code, 0);
}

#[test]
fn an_import_of_a_cut_log_reports_the_offset_and_a_malformed_file_fails_with_it() {
    let rig = Rig::none();
    let want = expected();
    let o = rig.run(&["capture", "import", "--json", &path("session.cut.pcapng")]);
    assert_eq!(o.code, 0, "{}", o.err);
    let j: Value = serde_json::from_str(o.out.trim()).unwrap();
    assert_cli("capture_import_pcapng", &j);
    assert_eq!(j["cut_off"], true);
    assert_eq!(j["cut_offset"], want["cut_offset"]);
    assert_eq!(j["events"], want["complete_events_of_cut"]);
    assert_eq!(
        j["transcript"]["events"].as_array().unwrap().len(),
        want["complete_events_of_cut"].as_u64().unwrap() as usize
    );
    let d = Dir::new("pcap-import-bad");
    let mut bad = fixture("session.pcapng");
    bad[8] = 0;
    fs::write(d.0.join("bad.pcapng"), &bad).unwrap();
    let o = rig.run(&["capture", "import", &d.path("bad.pcapng")]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("byte 0"), "{}", o.err);
}

#[test]
fn a_foreign_capture_still_needs_a_model_and_decode_lists_the_same_frames_for_a_pcapng() {
    let rig = Rig::none();
    let o = rig.run(&[
        "capture",
        "import",
        &conformance("toyclone/capture_import/full_read.wire.txt").to_string_lossy(),
    ]);
    assert_eq!(o.code, 2, "{}", o.err);
    let decode = |file: &str| {
        rig.run(&["capture", "decode", "--json", "--radio", "toyclone", file])
            .out
    };
    let (a, b) = (
        decode(&path("session.transcript.json")),
        decode(&path("session.pcapng")),
    );
    assert!(a.contains("frames"));
    assert_eq!(a, b);
    // the pcapng module reads what the generator wrote
    assert!(pcapng::is_pcapng(&fixture("session.pcapng")));
}
