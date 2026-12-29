//! The radio subcommands over the fake radios of `conformance/` (SPEC R13, R16): `ports`, `read`, `write` and
//! `capture decode` through the library entry point `rigpack_cli::run_with`, with the recorded sessions behind the
//! shell's openers. Every `--json` value is validated against its schema. No test opens a real port.

use std::fs;

use serde_json::{json, Value};

use rigpack_io::{parse_capture, Kind};
use rigpack_pack_toyclone::driver::identity as tc_identity;
use rigpack_pack_toypacket::driver::identity as tp_identity;
use rigpack_proto::GatePath;
use rigpack_spec::schema::validate_def;

use crate::common::{
    assert_cli, conformance, excluded_port, packet_restore, plain_port, programming_port, scenario,
    transcripts, Dir, Out, Rig, RADIOS,
};

const TC_RADIO: &str = "toyclone/files/image_a_basic.tcimg";
const TP_RADIO: &str = "toypacket/proto/radio_normal.tpimg";

fn bytes(rel: &str) -> Vec<u8> {
    fs::read(conformance(rel)).unwrap()
}

fn path(rel: &str) -> String {
    conformance(rel).to_string_lossy().into_owned()
}

fn machine_schema(def: &str, v: &Value) {
    validate_def("machine_results.schema.json", def, v, def).unwrap_or_else(|e| panic!("{e}"));
}

fn one_json(o: &Out) -> Value {
    let lines = o.json_lines();
    assert_eq!(lines.len(), 1, "{}", o.out);
    lines.into_iter().next().unwrap()
}

#[test]
fn the_entries_carry_the_pack_ids() {
    let ids: Vec<&str> = RADIOS.iter().map(|r| r.id()).collect();
    assert_eq!(ids, ["toyclone", "toypacket"]);
}

// --- ports and identify ---------------------------------------------------------------------------------------

#[test]
fn ports_lists_the_offered_ports_and_with_all_every_port_and_opens_nothing() {
    let mut rig = Rig::none();
    rig.ports = vec![
        programming_port("/dev/a"),
        excluded_port("toy-modem1"),
        plain_port("/dev/c"),
    ];
    let o = rig.run(&["ports", "--json"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let rows = o.json_lines();
    assert_eq!(rows.len(), 1);
    assert_cli("ports", &rows[0]);
    assert_eq!(rows[0]["port"], "/dev/a");
    assert_eq!(rows[0]["class"], "programming");
    assert_eq!(rows[0]["offered"], true);
    assert_eq!(rows[0]["packs"], serde_json::json!(["toyclone"]));
    let o = rig.run(&["ports", "--json", "--all"]);
    let rows = o.json_lines();
    assert_eq!(rows.len(), 3);
    let classes: Vec<&str> = rows.iter().map(|r| r["class"].as_str().unwrap()).collect();
    assert_eq!(classes, ["programming", "excluded", "unclassified"]);
    assert_eq!(rows[1]["packs"], serde_json::json!(["toypacket"]));
    assert_eq!(rows[2]["packs"], serde_json::json!([]));
    for r in &rows {
        assert_cli("ports", r);
    }
    let text = rig.run(&["ports", "--all"]);
    assert_eq!(text.out.lines().count(), 3);
    assert!(
        text.out.starts_with("/dev/a\tprogramming\t"),
        "{}",
        text.out
    );
    // no USB id and no description of a fake port reaches any output
    for out in [&o.out, &text.out, &rig.run(&["ports", "--json"]).out] {
        for secret in ["f00d", "beef", "0001", "0002", "Toy Modem"] {
            assert!(!out.contains(secret), "{secret} in {out}");
        }
    }
    assert_eq!(rig.opens(), 0);
    assert!(rig.asked.borrow().is_empty());
}

#[test]
fn identify_and_read_use_the_one_programming_port_without_port() {
    let mut rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    rig.ports = vec![
        excluded_port("toy-modem1"),
        programming_port("/dev/pick"),
        plain_port("/dev/other"),
    ];
    let o = rig.run(&["identify", "--json", "--radio", "toyclone"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(rig.asked.borrow().as_slice(), ["/dev/pick"]);
    assert!(o.err.contains("/dev/pick"), "{}", o.err);
    let mut rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    rig.ports = vec![programming_port("/dev/pick")];
    let d = Dir::new("read-auto");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let o = rig.run(&[
        "read",
        "--json",
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
        "-o",
        &d.path("img"),
        "--backup-dir",
        &d.path("bk"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(rig.asked.borrow().as_slice(), ["/dev/pick"]);
}

#[test]
fn identify_and_read_without_port_refuse_with_none_or_several_and_open_nothing() {
    for ports in [
        vec![],
        vec![plain_port("/dev/x"), excluded_port("toy-modem1")],
        vec![programming_port("/dev/a"), programming_port("/dev/b")],
    ] {
        let want = ports.iter().filter(|p| p["usb_vendor"] == "f00d").count();
        let mut rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
        rig.ports = ports;
        let o = rig.run(&["identify", "--radio", "toyclone"]);
        assert_eq!(o.code, 1, "{}", o.err);
        assert!(o.err.contains("--port"), "{}", o.err);
        assert!(o.err.contains(&format!("{want} programming")), "{}", o.err);
        let d = Dir::new("read-refused");
        let o = rig.run(&[
            "read",
            "--radio",
            "toyclone",
            "--model",
            "TC1A",
            "-o",
            &d.path("img"),
            "--backup-dir",
            &d.path("bk"),
        ]);
        assert_eq!(o.code, 2, "{}", o.err);
        assert!(o.err.contains(&format!("{want} programming")), "{}", o.err);
        assert!(rig.asked.borrow().is_empty());
        assert_eq!(rig.opens(), 0);
        assert!(!d.0.join("img").exists());
    }
}

#[test]
fn a_failing_port_listing_counts_as_none_and_a_named_port_skips_the_listing() {
    let mut rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    rig.list_error = Some("the listing is denied".into());
    let o = rig.run(&["identify", "--radio", "toyclone"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.err.contains("0 programming"), "{}", o.err);
    assert!(o.err.contains("the listing is denied"), "{}", o.err);
    assert!(o.err.contains("--port"), "{}", o.err);
    assert_eq!(rig.opens(), 0);
    assert_eq!(rig.listed.get(), 1);
    // `ports` itself fails on a listing error
    assert_eq!(rig.run(&["ports"]).code, 1);
    // a named port lists nothing
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let o = rig.run(&["identify", "--radio", "toyclone", "--port", "/dev/named"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(rig.listed.get(), 0, "an explicit port lists nothing");
    assert_eq!(rig.asked.borrow().as_slice(), ["/dev/named"]);
}

#[test]
fn a_live_write_never_picks_a_port() {
    let mut rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    rig.ports = vec![programming_port("/dev/only")];
    let image = image_of("toyclone", "success");
    let o = rig.run(&["write", "--live", &image]);
    assert_ne!(o.code, 0, "{} {}", o.out, o.err);
    assert!(o.err.contains("--port"), "{}", o.err);
    assert!(rig.asked.borrow().is_empty());
    assert_eq!(rig.opens(), 0);
    assert!(rig.sent().is_empty());
    assert_eq!(rig.listed.get(), 0, "a write does not even list the ports");
}

/// The identity the transcript of the `identify` scenario of a pack tells.
fn scenario_identity(pack: &str) -> Value {
    scenario(pack, "identify")[0].0["driver"]["identity"].clone()
}

#[test]
fn a_toyclone_identify_prints_the_identity_and_needs_no_backup_folder() {
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let o = rig.run(&[
        "identify",
        "--json",
        "--radio",
        "toyclone",
        "--port",
        "/dev/fake",
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let j = one_json(&o);
    machine_schema("identify", &j);
    assert_eq!(j["kind"], "identify");
    assert_eq!(j["identity"], scenario_identity("toyclone"));
    assert_eq!(rig.asked.borrow().as_slice(), ["/dev/fake"]);
    assert_eq!(rig.opens(), 1);
    assert_eq!(rig.sent().len(), 1);
    assert!(rig.sent().iter().all(|(p, _)| *p == GatePath::Read));
    assert!(!rig.base().exists(), "no backup folder is made");
    // the text form names the radio and says unknown for the firmware
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let o = rig.run(&["identify", "--port", "/dev/fake", "--radio", "toyclone"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(
        o.out
            .starts_with("toyclone: model TC1A firmware unknown size 1734"),
        "{}",
        o.out
    );
}

#[test]
fn a_toypacket_identify_goes_over_the_packet_opener() {
    let rig = Rig::new(vec![], transcripts("toypacket", "identify"));
    let o = rig.run(&["identify", "--radio", "toypacket"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let want = tp_identity(&bytes(TP_RADIO)).unwrap();
    assert_eq!(
        o.out.trim(),
        format!(
            "toypacket: model {} firmware {} size {}",
            want.model, want.firmware, want.size
        )
    );
    let rig = Rig::new(vec![], transcripts("toypacket", "identify"));
    let o = rig.run(&["identify", "--json", "--radio", "toypacket"]);
    let j = one_json(&o);
    machine_schema("identify", &j);
    assert_eq!(j["identity"], scenario_identity("toypacket"));
    assert!(rig.asked.borrow().is_empty());
    assert!(!rig.base().exists());
    // a build without a USB transport is refused before anything is opened
    let mut rig = Rig::new(vec![], transcripts("toypacket", "identify"));
    rig.usb = false;
    let o = rig.run(&["identify", "--radio", "toypacket"]);
    assert_eq!(o.code, 2);
    assert_eq!(rig.opens(), 0);
}

#[test]
fn a_serial_identify_without_a_port_names_the_flag_and_makes_no_opener() {
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let o = rig.run(&["identify", "--radio", "toyclone"]);
    assert_eq!(o.code, 1);
    assert!(o.out.is_empty());
    assert!(o.err.contains("--port"), "{}", o.err);
    assert!(
        rig.asked.borrow().is_empty(),
        "the stream maker is never called"
    );
    assert_eq!(rig.opens(), 0);
}

#[test]
fn identify_needs_one_radio_and_a_known_one_and_keeps_an_existing_capture() {
    let rig = Rig::none();
    // two radios and no --radio, and an unknown radio, are usage errors
    for args in [&["identify"][..], &["identify", "--radio", "nobody"][..]] {
        let o = rig.run(args);
        assert_eq!(o.code, 2, "{args:?}");
        assert!(o.out.is_empty());
    }
    let d = Dir::new("identify-capture");
    fs::write(d.path("cap"), b"keep").unwrap();
    let o = rig.run(&[
        "identify",
        "--radio",
        "toyclone",
        "--port",
        "p",
        "--capture",
        &d.path("cap"),
    ]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("--force"), "{}", o.err);
    assert_eq!(d.get("cap"), b"keep");
    assert_eq!(rig.opens(), 0);
    assert!(rig.asked.borrow().is_empty());
}

#[test]
fn an_identify_capture_holds_the_frames_and_force_overwrites_it() {
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let d = Dir::new("identify-capture-ok");
    let args = [
        "identify",
        "--radio",
        "toyclone",
        "--port",
        "p",
        "--capture",
        &d.path("cap"),
    ];
    let o = rig.run(&args);
    assert_eq!(o.code, 0, "{}", o.err);
    let cap = String::from_utf8(d.get("cap")).unwrap();
    assert!(cap.contains("send"), "{cap}");
    // a second run overwrites only with --force
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let mut forced = args.to_vec();
    forced.push("--force");
    assert_eq!(rig.run(&forced).code, 0);
}

#[test]
fn a_failed_identify_exits_like_a_failed_read() {
    // a radio with no recorded answer: the line cannot be opened
    let rig = Rig::new(vec![], vec![]);
    let o = rig.run(&["identify", "--json", "--radio", "toyclone", "--port", "p"]);
    assert_eq!(o.code, 1);
    machine_schema("driver_error", &one_json(&o));
}

#[test]
fn a_refused_identify_frame_exits_4_and_a_pack_without_identify_exits_1() {
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let args: Vec<String> = ["rogue", "identify", "--json", "--port", "p"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = rigpack_cli::run_with(&rogue::PRODUCT, &args, &mut rig.io(), &mut out, &mut err);
    assert_eq!(code, 4, "{}", String::from_utf8_lossy(&err));
    let j: Value = serde_json::from_slice(&out).unwrap();
    machine_schema("driver_error", &j);
    assert_eq!(j["code"], "gate-refused");
    assert!(rig.sent().is_empty(), "the transport received nothing");
    assert!(!rig.base().exists());

    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let args: Vec<String> = ["plain", "identify", "--json", "--port", "p"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = rigpack_cli::run_with(&rogue::PLAIN, &args, &mut rig.io(), &mut out, &mut err);
    assert_eq!(code, 1, "{}", String::from_utf8_lossy(&err));
    let j: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(j["code"], "pack");
    assert_eq!(rig.opens(), 0);
}

// --- read -----------------------------------------------------------------------------------------------------

fn read_args(radio: &str, model: &str, out: &str, dir: &str) -> Vec<String> {
    [
        "read",
        "--json",
        "--port",
        "/dev/fake",
        "--radio",
        radio,
        "--model",
        model,
        "-o",
        out,
        "--backup-dir",
        dir,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Run owned arguments.
fn go(rig: &Rig, args: &[String]) -> Out {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    rig.run(&refs)
}

#[test]
fn a_toyclone_read_writes_the_transcript_image_and_a_valid_result() {
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let d = Dir::new("read-tc");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let o = go(
        &rig,
        &read_args("toyclone", "TC1A", &d.path("img"), &d.path("bk")),
    );
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(d.get("img"), bytes(TC_RADIO));
    let j = one_json(&o);
    machine_schema("read", &j);
    assert_eq!(j["kind"], "read");
    assert_eq!(rig.asked.borrow().as_slice(), ["/dev/fake"]);
    assert!(rig.sent().iter().all(|(p, _)| *p == GatePath::Read));
}

#[test]
fn a_toypacket_read_goes_over_the_packet_opener() {
    let rig = Rig::new(vec![], transcripts("toypacket", "success")[..1].to_vec());
    let d = Dir::new("read-tp");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let model = tp_identity(&bytes(TP_RADIO)).unwrap().model;
    let o = rig.run(&[
        "read",
        "--json",
        "--radio",
        "toypacket",
        "--model",
        &model,
        "-o",
        &d.path("img"),
        "--backup-dir",
        &d.path("bk"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(d.get("img"), bytes(TP_RADIO));
    machine_schema("read", &one_json(&o));
    assert!(
        rig.asked.borrow().is_empty(),
        "no serial line was asked for"
    );
    assert_eq!(rig.packet.borrow().attempts(), 1);
}

#[test]
fn a_read_without_a_backup_dir_stores_the_backup_in_the_default_folder() {
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let d = Dir::new("read-default");
    let o = rig.run(&[
        "read",
        "--json",
        "--port",
        "p",
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
        "-o",
        &d.path("img"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let backup = one_json(&o)["backup"].as_str().unwrap().to_owned();
    let backup = std::path::Path::new(&backup);
    assert!(backup.exists());
    assert_eq!(backup.parent().unwrap(), rig.default_backups());
}

#[test]
fn a_read_with_a_backup_dir_stores_there_and_creates_it() {
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let d = Dir::new("read-named");
    let o = go(
        &rig,
        &read_args("toyclone", "TC1A", &d.path("img"), &d.path("new/bk")),
    );
    assert_eq!(o.code, 0, "{}", o.err);
    let backup = one_json(&o)["backup"].as_str().unwrap().to_owned();
    assert!(std::path::Path::new(&backup).starts_with(d.0.join("new/bk")));
    assert!(!rig.default_backups().exists());
}

#[test]
fn a_read_whose_backup_folder_is_unusable_exits_4_before_any_open() {
    let d = Dir::new("read-blocked");
    // the data base is a regular file: the default folder cannot be created
    fs::write(d.0.join("file"), b"x").unwrap();
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    rig.set_data_base(d.0.join("file"));
    let o = rig.run(&[
        "read",
        "--port",
        "p",
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
        "-o",
        &d.path("img"),
    ]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert!(
        o.err.contains("--backup-dir") && o.err.contains("toykit"),
        "{}",
        o.err
    );
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
    assert!(!d.has("img"));

    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    rig.no_data_base("no data folder; name a folder with --backup-dir");
    let o = rig.run(&[
        "read",
        "--port",
        "p",
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
        "-o",
        &d.path("img"),
    ]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert!(o.err.contains("--backup-dir"), "{}", o.err);
    assert_eq!(rig.opens(), 0);
}

#[test]
fn a_read_text_result_names_the_model_and_the_backup() {
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let d = Dir::new("read-text");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let mut args = read_args("toyclone", "TC1A", &d.path("img"), &d.path("bk"));
    args.retain(|a| a != "--json");
    let o = go(&rig, &args);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(o.out.contains("model TC1A"), "{}", o.out);
}

#[test]
fn a_read_refuses_before_any_open() {
    let d = Dir::new("read-refuse");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    fs::write(d.0.join("exists"), b"keep").unwrap();
    let bk = d.path("bk");
    // an unknown model code, an unknown radio, a missing port, an existing output
    let cases: Vec<(Vec<String>, u8)> = vec![
        (read_args("toyclone", "NOPE", &d.path("img"), &bk), 2),
        (read_args("nope", "TC1A", &d.path("img"), &bk), 2),
        (read_args("toyclone", "TC1A", &d.path("exists"), &bk), 1),
    ];
    for (args, want) in cases {
        let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
        let o = go(&rig, &args);
        assert_eq!(o.code, want, "{args:?}: {}", o.err);
        assert_eq!(rig.opens(), 0, "{args:?}");
    }
    assert_eq!(d.get("exists"), b"keep");
    let rig = Rig::none();
    let o = rig.run(&[
        "read",
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
        "-o",
        &d.path("img"),
    ]);
    assert_eq!((o.code, rig.opens()), (2, 0), "{}", o.err);
    assert!(!d.has("img"));
}

#[test]
fn read_force_overwrites_an_existing_image() {
    let d = Dir::new("read-force");
    fs::write(d.0.join("exists"), b"old").unwrap();
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let mut args = read_args("toyclone", "TC1A", &d.path("exists"), &d.path("bk"));
    args.push("--force".into());
    assert_eq!(go(&rig, &args).code, 0);
    assert_eq!(d.get("exists"), bytes(TC_RADIO));
}

#[test]
fn a_read_of_the_wrong_model_or_size_is_refused_with_exit_4() {
    for (scenario_name, code) in [
        ("model_mismatch", "model-mismatch"),
        ("size_mismatch", "size-mismatch"),
    ] {
        let rig = Rig::new(transcripts("toyclone", scenario_name)[..1].to_vec(), vec![]);
        let d = Dir::new(&format!("read-{scenario_name}"));
        std::fs::create_dir(d.0.join("bk")).unwrap();
        // the expected model is the one of the scenario's image
        let model = if scenario_name == "size_mismatch" {
            "TC1B"
        } else {
            "TC1A"
        };
        let o = go(
            &rig,
            &read_args("toyclone", model, &d.path("img"), &d.path("bk")),
        );
        assert_eq!(o.code, 4, "{scenario_name}: {}", o.err);
        let j = one_json(&o);
        machine_schema("driver_error", &j);
        assert_eq!(j["code"], code);
        assert!(!d.has("img"));
    }
}

#[test]
fn a_read_of_a_radio_whose_identity_cannot_be_told_is_exit_1() {
    let rig = Rig::new(
        vec![],
        transcripts("toypacket", "maintenance_identity")[..1].to_vec(),
    );
    let d = Dir::new("read-maint");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let model = tp_identity(&bytes(TP_RADIO)).unwrap().model;
    let o = rig.run(&[
        "read",
        "--radio",
        "toypacket",
        "--model",
        &model,
        "-o",
        &d.path("img"),
        "--backup-dir",
        &d.path("bk"),
    ]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.err.contains("machine-failed"), "{}", o.err);
}

#[test]
fn a_packet_radio_on_a_build_without_usb_is_refused_before_any_open() {
    let mut rig = Rig::new(vec![], transcripts("toypacket", "success"));
    rig.usb = false;
    let d = Dir::new("no-usb");
    let model = tp_identity(&bytes(TP_RADIO)).unwrap().model;
    let o = rig.run(&[
        "read",
        "--radio",
        "toypacket",
        "--model",
        &model,
        "-o",
        &d.path("img"),
    ]);
    assert_eq!((o.code, rig.opens()), (2, 0), "{}", o.err);
    assert!(o.err.contains("usb"), "{}", o.err);
    let o = rig.run(&["write", &path(TP_RADIO)]);
    assert_eq!((o.code, rig.opens()), (2, 0), "{}", o.err);
    // toypacket declares `usb` and `ble`: its link stays USB in identify, read and write
    let o = rig.run(&["identify", "--radio", "toypacket"]);
    assert_eq!((o.code, rig.opens()), (2, 0), "{}", o.err);
    assert!(
        o.err.contains("USB") && !o.err.contains("Bluetooth"),
        "{}",
        o.err
    );
}

// --- write ----------------------------------------------------------------------------------------------------

fn image_of(pack: &str, name: &str) -> String {
    let doc = &scenario(pack, name)[0].0;
    path(doc["driver"]["image"].as_str().unwrap())
}

#[test]
fn a_dry_run_prints_the_plan_and_sends_nothing() {
    for (pack, name) in [("toyclone", "success"), ("toypacket", "success")] {
        let rig = Rig::new(
            transcripts("toyclone", "success"),
            transcripts("toypacket", "success"),
        );
        let image = image_of(pack, name);
        let o = rig.run(&["write", "--json", &image]);
        assert_eq!(o.code, 0, "{pack}: {}", o.err);
        let j = one_json(&o);
        machine_schema("report", &j);
        assert_eq!(j["kind"], "dry-run");
        assert_eq!(rig.opens(), 0);
        assert!(rig.sent().is_empty());
        let t = rig.run(&["write", &image, "--radio", pack]);
        assert_eq!(t.code, 0);
        assert!(t.out.contains("dry run"), "{}", t.out);
    }
}

#[test]
fn a_live_write_takes_the_digest_of_its_dry_run_and_refuses_another_before_any_open() {
    for (pack, name) in [("toyclone", "success"), ("toypacket", "success")] {
        let d = Dir::new(&format!("plan-{pack}"));
        std::fs::create_dir(d.0.join("bk")).unwrap();
        let rig = Rig::new(
            transcripts("toyclone", "success"),
            transcripts("toypacket", "success"),
        );
        let image = image_of(pack, name);
        let port: &[&str] = if pack == "toyclone" {
            &["--port", "p"]
        } else {
            &[]
        };
        let o = rig.run(&[&["write", "--json", &image], port].concat());
        assert_eq!(o.code, 0, "{pack}: {}", o.err);
        let plan = one_json(&o);
        machine_schema("report", &plan);
        let digest = plan["plan_digest"].as_str().unwrap().to_owned();
        let t = rig.run(&[&["write", &image], port].concat());
        assert!(t.out.contains(&digest), "{}", t.out);

        let dir = d.path("bk");
        let live = |expected: &str| {
            let args = [
                "write",
                "--json",
                &image,
                "--live",
                "--backup-dir",
                &dir,
                "--expected-plan",
                expected,
            ];
            rig.run(&[&args[..], port].concat())
        };
        for bad in ["", "abc", &"A".repeat(64), &"g".repeat(64)] {
            let o = live(bad);
            assert_eq!(o.code, 2, "{pack} {bad:?}: {}", o.err);
        }
        let o = live(&"0".repeat(64));
        assert_eq!(o.code, 4, "{pack}: {}", o.err);
        let said = format!("{}{}", o.out, o.err);
        assert!(
            said.contains("plan-differs") && said.contains(&digest),
            "{said}"
        );
        assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
        assert_eq!(std::fs::read_dir(d.0.join("bk")).unwrap().count(), 0);
        let o = live(&digest);
        assert_eq!(o.code, 0, "{pack}: {}", o.err);
        assert_eq!(one_json(&o)["kind"], "written");
    }
}

#[test]
fn restore_takes_no_expected_plan() {
    let rig = Rig::new(vec![], vec![]);
    let o = rig.run(&["restore", "f", "--expected-plan", &"0".repeat(64)]);
    assert_eq!(o.code, 2, "{}", o.err);
    assert!(o.err.contains("expected-plan"), "{}", o.err);
}

#[test]
fn a_backup_dir_without_the_live_flag_is_refused_naming_live() {
    let d = Dir::new("live-need");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let image = image_of("toyclone", "success");
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    let o = rig.run(&[
        "write",
        &image,
        "--port",
        "p",
        "--backup-dir",
        &d.path("bk"),
    ]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert!(o.err.contains("--live"), "{}", o.err);
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
}

#[test]
fn a_live_write_without_a_backup_dir_uses_the_default_folder() {
    for (pack, rig) in [
        (
            "toyclone",
            Rig::new(transcripts("toyclone", "success"), vec![]),
        ),
        (
            "toypacket",
            Rig::new(vec![], transcripts("toypacket", "success")),
        ),
    ] {
        let image = image_of(pack, "success");
        let o = rig.run(&["write", "--json", "--live", "--port", "p", &image]);
        assert_eq!(o.code, 0, "{pack}: {} {}", o.out, o.err);
        let j = one_json(&o);
        machine_schema("report", &j);
        assert_eq!(j["kind"], "written");
        let backup = std::path::PathBuf::from(j["backup"].as_str().unwrap());
        assert_eq!(backup.parent().unwrap(), rig.default_backups(), "{pack}");
        assert!(
            !backup.starts_with(std::env::temp_dir())
                || rig.base().starts_with(std::env::temp_dir())
        );
        assert!(backup.exists());
    }
}

#[test]
fn a_live_write_with_a_backup_dir_overrides_the_default_folder() {
    let d = Dir::new("live-override");
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    let image = image_of("toyclone", "success");
    let o = rig.run(&[
        "write",
        "--json",
        "--live",
        "--port",
        "p",
        "--backup-dir",
        &d.path("named/bk"),
        &image,
    ]);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    let backup = one_json(&o)["backup"].as_str().unwrap().to_owned();
    assert!(std::path::Path::new(&backup).starts_with(d.0.join("named/bk")));
    assert!(!rig.default_backups().exists());
}

#[cfg(unix)]
#[test]
fn a_live_write_with_a_read_only_backup_folder_exits_4_before_any_open() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new("live-readonly");
    let ro = d.0.join("ro");
    fs::create_dir_all(&ro).unwrap();
    fs::set_permissions(&ro, fs::Permissions::from_mode(0o500)).unwrap();
    let writable = fs::write(ro.join(".t"), b"").is_ok();
    let image = image_of("toyclone", "success");
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    let o = rig.run(&[
        "write",
        "--live",
        "--port",
        "p",
        "--backup-dir",
        &d.path("ro"),
        &image,
    ]);
    fs::set_permissions(&ro, fs::Permissions::from_mode(0o700)).unwrap();
    if !writable {
        assert_eq!(o.code, 4, "{}", o.err);
        assert!(
            o.err.contains("--backup-dir") && o.err.contains(&d.path("ro")),
            "{}",
            o.err
        );
        assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
    }
}

#[test]
fn a_live_write_whose_backup_folder_is_unusable_exits_4_before_any_open() {
    let d = Dir::new("live-blocked");
    fs::write(d.0.join("file"), b"x").unwrap();
    let image = image_of("toyclone", "success");
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    rig.set_data_base(d.0.join("file"));
    let o = rig.run(&["write", "--live", "--port", "p", &image]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert!(
        o.err.contains("--backup-dir") && o.err.contains("toykit"),
        "{}",
        o.err
    );
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
    // a named folder that is a file
    let o = rig.run(&[
        "write",
        "--live",
        "--port",
        "p",
        "--backup-dir",
        &d.path("file"),
        &image,
    ]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert!(o.err.contains(&d.path("file")), "{}", o.err);
    // no data folder at all
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    rig.no_data_base("no data folder; name a folder with --backup-dir");
    let o = rig.run(&["write", "--live", "--port", "p", &image]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert!(o.err.contains("--backup-dir"), "{}", o.err);
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
}

#[test]
fn a_dry_run_names_the_backup_folder_and_creates_nothing() {
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    let image = image_of("toyclone", "success");
    let o = rig.run(&["write", &image, "--radio", "toyclone"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let folder = rig.default_backups();
    assert!(o.out.contains(&folder.display().to_string()), "{}", o.out);
    assert!(!folder.exists());
    assert!(!rig.base().exists());
    // the JSON report is unchanged and valid
    let o = rig.run(&["write", "--json", &image, "--radio", "toyclone"]);
    assert_eq!(o.code, 0, "{}", o.err);
    machine_schema("report", &one_json(&o));
    assert!(!rig.base().exists());
    assert_eq!(rig.opens(), 0);
}

#[test]
fn a_dry_run_without_a_data_folder_succeeds_and_names_backup_dir() {
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    rig.no_data_base("no data folder; name a folder with --backup-dir");
    let image = image_of("toyclone", "success");
    let o = rig.run(&["write", &image, "--radio", "toyclone"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(o.out.contains("--backup-dir"), "{}", o.out);
    assert!(o.out.contains("backup directory"), "{}", o.out);
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
    let o = rig.run(&["write", "--json", &image, "--radio", "toyclone"]);
    assert_eq!(o.code, 0, "{}", o.err);
    machine_schema("report", &one_json(&o));
}

#[test]
fn a_write_picks_its_radio_by_the_image_or_refuses() {
    let rig = Rig::none();
    let d = Dir::new("pick");
    fs::write(d.0.join("junk"), b"not an image").unwrap();
    let o = rig.run(&["write", &d.path("junk")]);
    assert_eq!(o.code, 2, "{}", o.err);
    let o = rig.run(&["write", &d.path("junk"), "--radio", "nope"]);
    assert_eq!(o.code, 2);
    // the radio is named, the image is not one of its pack
    let o = rig.run(&["write", &d.path("junk"), "--radio", "toyclone"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.err.contains("image-unknown"), "{}", o.err);
    assert_eq!(rig.opens(), 0);
    let o = rig.run(&["write", &d.path("missing-file")]);
    assert_eq!(o.code, 1);
}

#[test]
fn a_live_toyclone_write_over_the_scenarios_ends_as_recorded() {
    for name in [
        "success",
        "all_blocks",
        "unchanged",
        "volatile_difference",
        "reconnect_then_read_back",
        "read_back_mismatch",
        "partial_read_back_mismatch",
        "model_mismatch",
        "firmware_mismatch",
        "size_mismatch",
        "disconnect_during_write",
        "readback_tolerated",
        "readback_outside_mask",
        "readback_outside_range",
        "drift_refused",
        "unverified_refused",
        "unverified_allowed",
        "compat_refused",
        "compat_as_is",
        "compat_convert",
        "preserve_merge",
        "preserve_clone",
        "preserve_readback_mismatch",
        "secret_refused",
        "secret_allowed",
        "payload_stored",
        "payload_second",
    ] {
        let sessions = scenario("toyclone", name);
        let expect = sessions[0].0["driver"]["expect"].as_str().unwrap();
        let want = match expect {
            "ok" | "unchanged" => 0,
            "readback-mismatch" => 3,
            "model-mismatch"
            | "firmware-mismatch"
            | "firmware-below-minimum"
            | "size-mismatch"
            | "model-unverified"
            | "secret-differs"
            | "drift-detected" => 4,
            _ => 1,
        };
        let rig = Rig::new(sessions.iter().map(|(_, t)| t.clone()).collect(), vec![]);
        let d = Dir::new(&format!("live-tc-{name}"));
        std::fs::create_dir(d.0.join("bk")).unwrap();
        let mut args = vec!["write", "--json", "--live", "--port", "p", "--backup-dir"];
        let bk = d.path("bk");
        args.push(&bk);
        if sessions[0].0["driver"]["all_blocks"] == true {
            args.push("--all-blocks");
        }
        if sessions[0].0["driver"]["allow_unverified"] == true {
            args.push("--allow-unverified");
        }
        if sessions[0].0["driver"]["clone"] == true {
            args.push("--clone");
        }
        if sessions[0].0["driver"]["allow_secret_change"] == true {
            args.push("--allow-secret-change");
        }
        let image = image_of("toyclone", name);
        args.push(&image);
        let o = rig.run(&args);
        assert_eq!(o.code, want, "{name}: {} {}", o.out, o.err);
        let j = one_json(&o);
        match o.code {
            0 => {
                machine_schema("report", &j);
                let kind = if expect == "unchanged" {
                    "unchanged"
                } else {
                    "written"
                };
                assert_eq!(j["kind"], kind, "{name}");
                // P45: the report names how the model difference was settled
                match sessions[0].0["driver"].get("compatibility") {
                    Some(want) => assert_eq!(&j["compatibility"], want, "{name}"),
                    None => assert_eq!(j["compatibility"]["outcome"], "same-model", "{name}"),
                }
                // P48: the report says whether the secret guard checked, the flag and the views that differed (a written report only)
                if kind == "written" {
                    let secret = sessions[0].0["driver"].get("secret");
                    let guard = &j["secret_guard"];
                    assert_eq!(
                        guard["allow_secret_change"],
                        secret.is_some() && name == "secret_allowed"
                    );
                    if secret.is_some() {
                        assert_eq!(guard["checked"], true, "{name}");
                    }
                    match secret {
                        Some(s) => assert_eq!(
                            guard["differing"],
                            json!([{"key": s["view"], "offset": s["offset"], "size": s["size"], "region": s["region"]}]),
                            "{name}"
                        ),
                        None => assert_eq!(guard["differing"], json!([]), "{name}"),
                    }
                }
                // P44: the report carries the chosen set, the write kind and each applied part
                match sessions[0].0["driver"].get("preserve") {
                    Some(want) => assert_eq!(&j["preserve"], want, "{name}"),
                    None => assert_eq!(
                        j["preserve"],
                        json!({"set": null, "kind": null, "parts": []}),
                        "{name}"
                    ),
                }
                // P32: the tolerance list is the scenario's recorded one, and the text report names each entry
                if let Some(want) = sessions[0].0["driver"].get("tolerance") {
                    assert_eq!(&j["readback_tolerance"], want, "{name}");
                    let rig = Rig::new(sessions.iter().map(|(_, t)| t.clone()).collect(), vec![]);
                    let mut text = args.clone();
                    text.retain(|a| *a != "--json");
                    let o = rig.run(&text);
                    assert_eq!(o.code, 0, "{name}: {}", o.err);
                    for t in want.as_array().unwrap() {
                        let line = format!(
                            "read-back {} {} (offset {}, {} bytes): {} tolerated",
                            t["kind"].as_str().unwrap(),
                            t["key"].as_str().unwrap(),
                            t["offset"],
                            t["size"],
                            t["count"]
                        );
                        assert!(o.out.contains(&line), "{name}: {}", o.out);
                    }
                }
            }
            _ => {
                machine_schema("driver_error", &j);
                assert_eq!(j["code"], expect, "{name}");
                // P48: the refusal names the view, the range and the region, and no frame of the write path was sent
                if let Some(s) = sessions[0].0["driver"].get("secret") {
                    assert_eq!(
                        (&j["view"], &j["offset"], &j["size"], &j["region"]),
                        (&s["view"], &s["offset"], &s["size"], &s["region"]),
                        "{name}"
                    );
                    assert_eq!(rig.opens(), 1, "{name}: only the backup session opened");
                    assert!(
                        std::fs::read_dir(d.0.join("bk")).unwrap().next().is_none(),
                        "{name}: no backup was saved"
                    );
                }
            }
        }
    }
}

#[test]
fn a_write_dry_run_lists_the_secret_views_and_the_flag_and_a_restore_has_no_such_option() {
    let rig = Rig::none();
    let image = image_of("toyclone", "secret_refused");
    for (extra, set) in [(None, false), (Some("--allow-secret-change"), true)] {
        let mut args = vec!["write", "--json"];
        args.extend(extra);
        args.push(&image);
        let o = rig.run(&args);
        assert_eq!(o.code, 0, "{} {}", o.out, o.err);
        let j = one_json(&o);
        machine_schema("report", &j);
        assert_eq!(
            j["secret_views"],
            json!([{"key": "tc_secret_keys", "ranges": [{"offset": 300, "size": 4}]}])
        );
        assert_eq!(j["allow_secret_change"], set);
        // the text form names them too
        let mut text = vec!["write"];
        text.extend(extra);
        text.push(&image);
        let o = rig.run(&text);
        assert!(o.out.contains("tc_secret_keys"), "{}", o.out);
        assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
    }
    // a model without a secret view lists none
    let plain = image_of("toyclone", "success");
    let o = rig.run(&["write", "--json", &plain]);
    assert_eq!(one_json(&o)["secret_views"], json!([]));
    // a restore does not take the flag
    let file = restore_file("container_radio_read.tcx");
    let o = rig.run(&[
        "restore",
        "--allow-secret-change",
        "--set",
        "squelch=4",
        &file,
    ]);
    assert_ne!(o.code, 0, "{}", o.out);
    assert!(o.err.contains("allow-secret-change"), "{}", o.err);
}

#[test]
fn a_live_toypacket_write_over_the_scenarios_ends_as_recorded() {
    for name in [
        "success",
        "reconnect_then_read_back",
        "read_back_mismatch",
        "firmware_mismatch",
        "disconnect_during_write",
        "readback_tolerated",
        "readback_outside_range",
        "generated_write",
        "generated_readback_wrong",
        "generated_readback_before_overlay",
        "generated_readback_outside",
    ] {
        let sessions = scenario("toypacket", name);
        let expect = sessions[0].0["driver"]["expect"].as_str().unwrap();
        let want = match expect {
            "ok" => 0,
            "readback-mismatch" => 3,
            "firmware-mismatch" => 4,
            _ => 1,
        };
        let rig = Rig::new(vec![], sessions.iter().map(|(_, t)| t.clone()).collect());
        let d = Dir::new(&format!("live-tp-{name}"));
        std::fs::create_dir(d.0.join("bk")).unwrap();
        let image = image_of("toypacket", name);
        // the caller's host values: the same as the fixed sources the transcripts were recorded with
        let o = rig.run(&[
            "write",
            "--json",
            "--live",
            "--host-name",
            "fixed-host",
            "--adapter-address",
            "02:00:5e:00:00:01",
            "--backup-dir",
            &d.path("bk"),
            &image,
        ]);
        assert_eq!(o.code, want, "{name}: {} {}", o.out, o.err);
        let j = one_json(&o);
        if want == 0 {
            machine_schema("report", &j);
            assert_eq!(j["kind"], "written");
            // P33: one entry per declaration, the recorded counts, and never a host value
            if let Some(want) = sessions[0].0["driver"].get("generated") {
                assert_eq!(&j["generated"], want, "{name}");
                assert!(!o.out.contains("fixed-host"), "{name}");
            }
            if let Some(want) = sessions[0].0["driver"].get("tolerance") {
                assert_eq!(&j["readback_tolerance"], want, "{name}");
            }
        } else {
            machine_schema("driver_error", &j);
        }
    }
}

/// The image a toypacket operator value scenario writes (a refusal has no image of a session, only the one to write).
fn operator_image(name: &str) -> String {
    let d = &scenario("toypacket", name)[0].0["driver"];
    path(d["image"].as_str().or(d["write_image"].as_str()).unwrap())
}

/// The `--operator-value` arguments of a scenario's recorded options.
fn operator_args(name: &str) -> Vec<String> {
    let d = &scenario("toypacket", name)[0].0["driver"];
    d["operator_values"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(k, v)| {
            [
                "--operator-value".to_string(),
                format!("{k}={}", v.as_str().unwrap()),
            ]
        })
        .collect()
}

#[test]
fn a_live_toypacket_write_with_operator_values_ends_as_recorded_and_a_refusal_opens_nothing() {
    for name in [
        "operator_value_write",
        "operator_value_missing",
        "operator_value_out_of_range",
    ] {
        let sessions = scenario("toypacket", name);
        let expect = sessions[0].0["driver"]["expect"].as_str().unwrap();
        let rig = Rig::new(vec![], sessions.iter().map(|(_, t)| t.clone()).collect());
        let d = Dir::new(&format!("live-tp-{name}"));
        std::fs::create_dir(d.0.join("bk")).unwrap();
        let image = operator_image(name);
        let backup = d.path("bk");
        let mut args: Vec<String> = ["write", "--json", "--live", "--backup-dir", backup.as_str()]
            .iter()
            .map(|s| s.to_string())
            .collect();
        args.extend(operator_args(name));
        args.push(image);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let o = rig.run(&refs);
        let j = one_json(&o);
        if expect == "ok" {
            assert_eq!(o.code, 0, "{name}: {} {}", o.out, o.err);
            machine_schema("report", &j);
            assert_eq!(
                j["operator_values"],
                serde_json::json!([{"key": "tp_unit_id", "value": 1234}])
            );
        } else {
            // a missing or wrong value is refused with exit code 2 before any line opens
            assert_eq!(o.code, 2, "{name}: {} {}", o.out, o.err);
            machine_schema("driver_error", &j);
            assert_eq!(j["code"], expect);
            assert_eq!(rig.opens(), 0, "{name}");
            assert!(rig.sent().is_empty(), "{name}");
        }
    }
}

#[test]
fn a_malformed_or_repeated_operator_value_is_refused_before_anything_opens() {
    let rig = Rig::new(vec![], transcripts("toypacket", "operator_value_write"));
    let image = operator_image("operator_value_write");
    for bad in [
        vec!["--operator-value", "tp_unit_id"],
        vec!["--operator-value", "=5"],
        vec![
            "--operator-value",
            "tp_unit_id=5",
            "--operator-value",
            "tp_unit_id=6",
        ],
    ] {
        let mut args = vec!["write", "--json"];
        args.extend(bad);
        args.push(&image);
        let o = rig.run(&args);
        assert_eq!(o.code, 4, "{} {}", o.out, o.err);
        assert!(o.err.contains("--operator-value"), "{}", o.err);
        assert_eq!(rig.opens(), 0);
    }
    // a restore takes the same option with the same refusals
    let file = restore_file("container_radio_read.tcx");
    for bad in [
        vec!["--operator-value", "k"],
        vec!["--operator-value", "=5"],
        vec!["--operator-value", "k=5", "--operator-value", "k=6"],
    ] {
        let mut args = vec!["restore", "--json"];
        args.extend(bad);
        args.push(&file);
        let o = rig.run(&args);
        assert_eq!(o.code, 4, "{} {}", o.out, o.err);
        assert!(o.err.contains("--operator-value"), "{}", o.err);
        assert_eq!(rig.opens(), 0);
    }
}

#[test]
fn a_restore_with_an_undeclared_operator_value_is_refused_before_anything_opens() {
    let rig = Rig::new(restore_transcripts("full"), vec![]);
    let file = restore_file("container_radio_read.tcx");
    let o = rig.run(&[
        "restore",
        "--json",
        "--operator-value",
        "nope=1",
        "--set",
        "squelch=4",
        &file,
    ]);
    assert_eq!(o.code, 2, "{} {}", o.out, o.err);
    assert_eq!(one_json(&o)["code"], "operator-value-unknown");
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
}

#[test]
fn a_dry_run_lists_the_slots_of_the_identity_with_the_supplied_value_or_null() {
    let rig = Rig::new(vec![], vec![]);
    let image = operator_image("operator_value_write");
    let o = rig.run(&[
        "write",
        "--json",
        "--operator-value",
        "tp_unit_id=7",
        &image,
    ]);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("report", &j);
    let slot = &j["operator_values"][0];
    assert_eq!(slot["key"], "tp_unit_id");
    assert_eq!(
        (
            slot["min"].clone(),
            slot["max"].clone(),
            slot["required"].clone()
        ),
        (1.into(), 9999.into(), true.into())
    );
    assert_eq!(slot["value"], 7);
    assert_eq!(
        (&slot["step"], &slot["rule"], &slot["field"]),
        (
            &"write_stamp".into(),
            &"wr_stamp".into(),
            &"tp_msg.address".into()
        )
    );
    // not supplied: null; and a dry run refuses a missing required value too
    let o = rig.run(&["write", "--json", &image]);
    assert_eq!(o.code, 2, "{} {}", o.out, o.err);
    assert_eq!(rig.opens(), 0);
    // an identity without slots lists an empty set
    let plain = image_of("toypacket", "success");
    let j = one_json(&rig.run(&["write", "--json", &plain]));
    assert_eq!(j["operator_values"], serde_json::json!([]));
    // an undeclared key is refused
    let o = rig.run(&["write", "--json", "--operator-value", "nope=1", &plain]);
    assert_eq!(o.code, 2);
    assert_eq!(one_json(&o)["code"], "operator-value-unknown");
}

#[test]
fn a_live_write_without_a_fitting_host_value_is_refused_before_any_line_opens() {
    let sessions = scenario("toypacket", "generated_write");
    let image = image_of("toypacket", "generated_write");
    let cases: [(&[&str], &str); 5] = [
        (
            &["--adapter-address", "02005e000001"],
            "host name is missing",
        ),
        (&["--host-name", "fixed-host"], "adapter address is missing"),
        (
            &[
                "--host-name",
                "a-host-name-that-is-too-long",
                "--adapter-address",
                "02005e000001",
            ],
            "host name has 28 bytes",
        ),
        (
            &[
                "--host-name",
                "fixed-host",
                "--adapter-address",
                "02005e0000",
            ],
            "adapter address has 5 bytes",
        ),
        (
            &[
                "--host-name",
                "bad\u{7f}host",
                "--adapter-address",
                "02005e000001",
            ],
            "outside the declared encoding",
        ),
    ];
    for (extra, why) in cases {
        let rig = Rig::new(vec![], sessions.iter().map(|(_, t)| t.clone()).collect());
        let d = Dir::new("live-tp-source-missing");
        std::fs::create_dir(d.0.join("bk")).unwrap();
        let bk = d.path("bk");
        let mut args = vec!["write", "--json", "--live", "--backup-dir", &bk];
        args.extend_from_slice(extra);
        args.push(&image);
        let o = rig.run(&args);
        assert_eq!(o.code, 2, "{why}: {} {}", o.out, o.err);
        let j = one_json(&o);
        machine_schema("driver_error", &j);
        assert_eq!(j["code"], "generated-source-missing", "{why}");
        assert!(j["message"].as_str().unwrap().contains(why), "{why}: {j}");
        assert_eq!(rig.opens(), 0, "{why}: no line opened");
        assert!(rig.sent().is_empty());
    }
    // a pack without host-value declarations ignores absent and present caller values alike
    let sessions = scenario("toyclone", "success");
    let rig = Rig::new(sessions.iter().map(|(_, t)| t.clone()).collect(), vec![]);
    let d = Dir::new("live-tc-no-host");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let image = image_of("toyclone", "success");
    let o = rig.run(&[
        "write",
        "--json",
        "--live",
        "--port",
        "p",
        "--backup-dir",
        &d.path("bk"),
        "--host-name",
        "x",
        &image,
    ]);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    assert_eq!(one_json(&o)["generated"], serde_json::json!([]));
}

#[test]
fn a_dry_run_of_a_pack_with_generated_values_needs_no_host_value() {
    let rig = Rig::none();
    let image = image_of("toypacket", "generated_write");
    let first = rig.run(&["write", "--json", &image]);
    assert_eq!(first.code, 0, "{}", first.err);
    let second = rig.run(&["write", "--json", &image]);
    assert_eq!(first.out, second.out);
    assert_eq!(rig.opens(), 0);
}

#[test]
fn an_exhausted_reconnect_and_a_text_report_are_exit_1_and_0() {
    let sessions = scenario("toyclone", "success");
    let two: Vec<_> = sessions.iter().take(2).map(|(_, t)| t.clone()).collect();
    let rig = Rig::new(two, vec![]);
    let d = Dir::new("exhausted");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let image = image_of("toyclone", "success");
    let args = [
        "write",
        "--live",
        "--port",
        "p",
        "--backup-dir",
        &d.path("bk"),
        &image,
    ];
    let o = rig.run(&args);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.err.contains("reconnect-exhausted"), "{}", o.err);
    let rig = Rig::new(sessions.iter().map(|(_, t)| t.clone()).collect(), vec![]);
    let o = rig.run(&args);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(o.out.contains("written and read back equal"), "{}", o.out);
    let un = scenario("toyclone", "unchanged");
    let rig = Rig::new(un.iter().map(|(_, t)| t.clone()).collect(), vec![]);
    let image = image_of("toyclone", "unchanged");
    let o = rig.run(&[
        "write",
        "--live",
        "--port",
        "p",
        "--backup-dir",
        &d.path("bk"),
        &image,
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(o.out.contains("unchanged"), "{}", o.out);
}

#[test]
fn a_live_serial_write_needs_a_port() {
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    let d = Dir::new("noport");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let image = image_of("toyclone", "success");
    let o = rig.run(&["write", "--live", "--backup-dir", &d.path("bk"), &image]);
    assert_eq!((o.code, rig.opens()), (2, 0), "{}", o.err);
}

// --- a pack whose write machine leaves its write set ------------------------------------------------------------

mod rogue {
    use rigpack_cli::{Product, RadioEntry};
    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_proto::{
        Action, ApprovedImage, DriverPack, GatePack, Identity, Machine, Millis, ProtoError,
        Refinement, Resolver, Session,
    };
    use rigpack_spec::Region;

    use crate::common::KIT;

    /// The toyclone pack whose write machine sends a frame that is in no allowlist.
    pub struct Rogue;

    impl GatePack for Rogue {
        const ID: &'static str = TcGate::ID;
        const PROTOCOL: &'static str = TcGate::PROTOCOL;
        const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
        const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
    }

    struct Stray;

    impl Machine for Stray {
        fn start(&mut self, _now: Millis) -> Vec<Action> {
            vec![Action::Send(vec![0xde, 0xad, 0xbe, 0xef])]
        }
        fn feed(&mut self, _b: &[u8], _now: Millis) -> Vec<Action> {
            Vec::new()
        }
        fn tick(&mut self, _now: Millis) -> Vec<Action> {
            Vec::new()
        }
        fn disconnected(&mut self) -> Vec<Action> {
            Vec::new()
        }
    }

    impl DriverPack for Rogue {
        fn model_access(model: &str) -> rigpack_proto::ModelAccess {
            TcGate::model_access(model)
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TcGate as DriverPack>::spec()
        }
        fn identity(image: &[u8]) -> Option<Identity> {
            TcGate::identity(image)
        }
        fn radio_owned() -> rigpack_proto::RadioOwned {
            TcGate::radio_owned()
        }
        fn minimum_firmware() -> Option<String> {
            TcGate::minimum_firmware()
        }
        fn variants() -> rigpack_proto::VariantSet {
            TcGate::variants()
        }
        fn compat() -> rigpack_proto::CompatSet {
            TcGate::compat()
        }
        fn readback(i: &Identity) -> rigpack_proto::Readback {
            TcGate::readback(i)
        }
        fn live_set_options(i: &Identity) -> rigpack_proto::LiveSetOptions {
            TcGate::live_set_options(i)
        }
        fn restore(i: &Identity) -> Option<rigpack_proto::Restore> {
            TcGate::restore(i)
        }
        fn privileged_read_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::privileged_read_machine(i)
        }
        fn drift_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::drift_machine(i)
        }
        fn verification_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::verification_machine(i)
        }
        fn read_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::read_machine(i)
        }
        fn write_machine(
            _i: &Identity,
            _image: ApprovedImage,
        ) -> Result<Box<dyn Machine>, ProtoError> {
            Ok(Box::new(Stray))
        }
        fn session(i: &Identity) -> Session<'_> {
            TcGate::session(i)
        }
        fn regions(i: &Identity) -> &'static [Region] {
            TcGate::regions(i)
        }
        fn identify_machine() -> Result<Box<dyn Machine>, ProtoError> {
            Ok(Box::new(Stray))
        }
    }

    /// The toyclone pack without an identify machine.
    pub struct Plain;

    impl GatePack for Plain {
        const ID: &'static str = TcGate::ID;
        const PROTOCOL: &'static str = TcGate::PROTOCOL;
        const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
        const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
    }

    impl DriverPack for Plain {
        fn model_access(model: &str) -> rigpack_proto::ModelAccess {
            TcGate::model_access(model)
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TcGate as DriverPack>::spec()
        }
        fn identity(image: &[u8]) -> Option<Identity> {
            TcGate::identity(image)
        }
        fn radio_owned() -> rigpack_proto::RadioOwned {
            TcGate::radio_owned()
        }
        fn minimum_firmware() -> Option<String> {
            TcGate::minimum_firmware()
        }
        fn variants() -> rigpack_proto::VariantSet {
            TcGate::variants()
        }
        fn compat() -> rigpack_proto::CompatSet {
            TcGate::compat()
        }
        fn readback(i: &Identity) -> rigpack_proto::Readback {
            TcGate::readback(i)
        }
        fn live_set_options(i: &Identity) -> rigpack_proto::LiveSetOptions {
            TcGate::live_set_options(i)
        }
        fn restore(i: &Identity) -> Option<rigpack_proto::Restore> {
            TcGate::restore(i)
        }
        fn privileged_read_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::privileged_read_machine(i)
        }
        fn drift_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::drift_machine(i)
        }
        fn verification_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::verification_machine(i)
        }
        fn read_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::read_machine(i)
        }
        fn write_machine(
            i: &Identity,
            image: ApprovedImage,
        ) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::write_machine(i, image)
        }
        fn session(i: &Identity) -> Session<'_> {
            TcGate::session(i)
        }
        fn regions(i: &Identity) -> &'static [Region] {
            TcGate::regions(i)
        }
    }

    /// The toyclone pack whose dictionary declares radio-owned parts and whose hook is left at its default.
    pub struct Hookless;

    impl GatePack for Hookless {
        const ID: &'static str = TcGate::ID;
        const PROTOCOL: &'static str = TcGate::PROTOCOL;
        const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
        const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
    }

    impl DriverPack for Hookless {
        fn model_access(model: &str) -> rigpack_proto::ModelAccess {
            TcGate::model_access(model)
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TcGate as DriverPack>::spec()
        }
        fn identity(image: &[u8]) -> Option<Identity> {
            TcGate::identity(image)
        }
        fn read_machine(i: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::read_machine(i)
        }
        fn write_machine(
            i: &Identity,
            image: ApprovedImage,
        ) -> Result<Box<dyn Machine>, ProtoError> {
            TcGate::write_machine(i, image)
        }
        fn session(i: &Identity) -> Session<'_> {
            TcGate::session(i)
        }
        fn regions(i: &Identity) -> &'static [Region] {
            TcGate::regions(i)
        }
    }

    pub static HOOKLESS_RADIOS: [RadioEntry; 1] = [RadioEntry::of::<Hookless>(
        rigpack_pack_toyclone::driver::expected_identity,
    )];

    pub static HOOKLESS: Product = Product {
        name: "hookless",
        version: "0",
        about: "A product whose pack leaves the radio-owned hook empty",
        kit: &KIT,
        extensions: &[],
        radios: &HOOKLESS_RADIOS,
    };

    pub static RADIOS: [RadioEntry; 1] = [RadioEntry::of::<Rogue>(
        rigpack_pack_toyclone::driver::expected_identity,
    )];

    pub static PLAIN_RADIOS: [RadioEntry; 1] = [RadioEntry::of::<Plain>(
        rigpack_pack_toyclone::driver::expected_identity,
    )];

    pub static PLAIN: Product = Product {
        name: "plain",
        version: "0",
        about: "A product whose pack has no identify machine",
        kit: &KIT,
        extensions: &[],
        radios: &PLAIN_RADIOS,
    };

    pub static PRODUCT: Product = Product {
        name: "rogue",
        version: "0",
        about: "A product whose pack misbehaves",
        kit: &KIT,
        extensions: &[],
        radios: &RADIOS,
    };
}

#[test]
fn a_write_with_a_pack_whose_radio_owned_hook_differs_from_its_dictionary_is_refused_before_any_frame(
) {
    for live in [false, true] {
        let sessions = scenario("toyclone", "success");
        let all: Vec<_> = sessions.iter().map(|(_, t)| t.clone()).collect();
        let rig = Rig::new(all, vec![]);
        let d = Dir::new("hookless");
        std::fs::create_dir(d.0.join("bk")).unwrap();
        let image = image_of("toyclone", "success");
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut args: Vec<String> = ["hookless", "write", "--json", "--port", "p"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        if live {
            args.extend(["--live".to_string()]);
            args.extend(["--backup-dir".to_string(), d.path("bk")]);
        }
        args.push(image);
        let code =
            rigpack_cli::run_with(&rogue::HOOKLESS, &args, &mut rig.io(), &mut out, &mut err);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out),
            String::from_utf8_lossy(&err)
        );
        assert_ne!(code, 0, "{text}");
        assert!(text.contains("radio_owned"), "{text}");
        assert_eq!(rig.opens(), 0, "{text}");
        assert!(rig.sent().is_empty(), "{text}");
        assert_eq!(std::fs::read_dir(d.0.join("bk")).unwrap().count(), 0);
    }
}

#[test]
fn a_write_machine_outside_the_write_set_is_refused_by_the_gate() {
    let sessions = scenario("toyclone", "success");
    let backup_only: Vec<_> = sessions.iter().take(2).map(|(_, t)| t.clone()).collect();
    let rig = Rig::new(backup_only, vec![]);
    let d = Dir::new("rogue");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let image = image_of("toyclone", "success");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let args: Vec<String> = [
        "rogue",
        "write",
        "--json",
        "--live",
        "--port",
        "p",
        "--backup-dir",
        &d.path("bk"),
        &image,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let code = rigpack_cli::run_with(&rogue::PRODUCT, &args, &mut rig.io(), &mut out, &mut err);
    assert_eq!(code, 4, "{}", String::from_utf8_lossy(&err));
    let j: Value = serde_json::from_slice(&out).unwrap();
    machine_schema("driver_error", &j);
    assert_eq!(j["code"], "gate-refused");
    // only read-path frames of the backup reached the fake; nothing of the write session
    assert!(rig
        .sent()
        .iter()
        .all(|(p, f)| *p == GatePath::Read && f != &[0xde, 0xad, 0xbe, 0xef]));
}

// --- capture and progress ---------------------------------------------------------------------------------------

#[test]
fn a_read_capture_parses_back_and_holds_the_frames() {
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let d = Dir::new("cap-read");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let mut args = read_args("toyclone", "TC1A", &d.path("img"), &d.path("bk"));
    args.extend(["--capture".to_string(), d.path("cap")]);
    let o = go(&rig, &args);
    assert_eq!(o.code, 0, "{}", o.err);
    let t = parse_capture(&String::from_utf8(d.get("cap")).unwrap(), Kind::Stream).unwrap();
    let frames: Vec<Vec<u8>> = t
        .events
        .iter()
        .filter_map(|e| match e {
            rigpack_io::Event::Send(b) => Some(b.clone()),
            _ => None,
        })
        .collect();
    let sent: Vec<Vec<u8>> = rig.sent().into_iter().map(|(_, f)| f).collect();
    assert!(!frames.is_empty());
    assert_eq!(frames, sent);
    // an existing capture is refused with exit 1, before any open, and stays as it is
    let again = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let before = d.get("cap");
    let o = go(&again, &args);
    assert_eq!((o.code, again.opens()), (1, 0), "{}", o.err);
    assert_eq!(d.get("cap"), before);
}

#[test]
fn a_dry_run_capture_is_written_and_an_existing_one_needs_force_capture() {
    let rig = Rig::none();
    let d = Dir::new("cap-dry");
    let image = image_of("toyclone", "success");
    let o = rig.run(&["write", &image, "--capture", &d.path("cap")]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(parse_capture(&String::from_utf8(d.get("cap")).unwrap(), Kind::Stream).is_ok());
    let o = rig.run(&["write", &image, "--capture", &d.path("cap")]);
    assert_eq!(o.code, 1);
    let o = rig.run(&[
        "write",
        &image,
        "--capture",
        &d.path("cap"),
        "--force-capture",
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let o = rig.run(&["write", &image, "--capture", "/no/such/dir/cap"]);
    assert_eq!(o.code, 1, "an unwritable capture is exit 1: {}", o.err);
}

#[test]
fn progress_goes_to_stderr_with_a_line_per_phase_and_at_most_eleven_percent_lines() {
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let d = Dir::new("progress");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let mut args = read_args("toyclone", "TC1A", &d.path("img"), &d.path("bk"));
    args.push("--progress".into());
    let o = go(&rig, &args);
    assert_eq!(o.code, 0, "{}", o.err);
    let lines: Vec<&str> = o.err.lines().filter(|l| l.starts_with("read:")).collect();
    assert!(!lines.is_empty() && lines.len() <= 11, "{lines:?}");
    assert!(o.err.contains("(100%)"), "{}", o.err);
    machine_schema("read", &one_json(&o));
    assert!(!o.out.contains("read:"), "stdout holds only the result");
    // a live write shows its three phases
    let sessions = scenario("toyclone", "success");
    let rig = Rig::new(sessions.iter().map(|(_, t)| t.clone()).collect(), vec![]);
    let image = image_of("toyclone", "success");
    let o = rig.run(&[
        "write",
        "--live",
        "--progress",
        "--port",
        "p",
        "--backup-dir",
        &d.path("bk"),
        &image,
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    for phase in ["backup:", "write:", "read-back:"] {
        assert!(o.err.contains(phase), "{phase}: {}", o.err);
    }
}

// --- capture decode -----------------------------------------------------------------------------------------------

#[test]
fn decoding_a_write_transcript_admits_every_frame_on_the_write_path() {
    let rig = Rig::none();
    let transcript = path("toyclone/driver/success/02-write.json");
    let target = image_of("toyclone", "success");
    let o = rig.run(&[
        "capture",
        "decode",
        "--json",
        &transcript,
        "--target",
        &target,
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let j = one_json(&o);
    assert_cli("capture_decode", &j);
    let frames = j["frames"].as_array().unwrap();
    assert!(!frames.is_empty());
    for f in frames {
        assert_eq!(f["write"]["verdict"], "admitted", "{f}");
        assert!(f["read"]["verdict"].is_string());
    }
    assert_eq!(
        j["target"]["model"],
        tc_identity(&bytes("toyclone/files/image_a_edit.tcimg"))
            .unwrap()
            .model
    );
    assert_eq!(rig.opens(), 0);
    let t = rig.run(&[
        "capture",
        "decode",
        &transcript,
        "--radio",
        "toyclone",
        "--target",
        &target,
    ]);
    assert_eq!(t.code, 0, "{}", t.err);
    assert!(t.out.contains("write admitted by"), "{}", t.out);
}

#[test]
fn a_frame_outside_the_allowlist_is_marked_refused_with_the_reason() {
    let rig = Rig::none();
    let d = Dir::new("decode-bad");
    let text = "0 send deadbeef\n5 recv 00\n";
    fs::write(d.0.join("cap"), text).unwrap();
    let o = rig.run(&[
        "capture",
        "decode",
        "--json",
        "--radio",
        "toyclone",
        &d.path("cap"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let j = one_json(&o);
    assert_cli("capture_decode", &j);
    assert_eq!(j["target"], Value::Null);
    let f = &j["frames"][0];
    assert_eq!(f["read"]["verdict"], "refused");
    assert!(
        f["read"]["reason"]
            .as_str()
            .unwrap()
            .contains("not admitted"),
        "{f}"
    );
    assert!(f.get("write").is_none());
    let t = rig.run(&["capture", "decode", "--radio", "toyclone", &d.path("cap")]);
    assert!(t.out.contains("read refused:"), "{}", t.out);
}

#[test]
fn capture_decode_refuses_what_it_cannot_decode() {
    let rig = Rig::none();
    let d = Dir::new("decode-refuse");
    fs::write(d.0.join("bad"), "not a capture").unwrap();
    fs::write(d.0.join("junk"), b"junk").unwrap();
    let cases: Vec<(Vec<String>, u8)> = vec![
        (vec!["capture".into(), "list".into(), d.path("bad")], 2),
        (
            vec![
                "capture".into(),
                "decode".into(),
                d.path("bad"),
                "--radio".into(),
                "toyclone".into(),
            ],
            1,
        ),
        (vec!["capture".into(), "decode".into(), d.path("bad")], 2),
        (
            vec![
                "capture".into(),
                "decode".into(),
                d.path("missing"),
                "--radio".into(),
                "toyclone".into(),
            ],
            1,
        ),
        (
            vec![
                "capture".into(),
                "decode".into(),
                d.path("bad"),
                "--target".into(),
                d.path("missing"),
            ],
            1,
        ),
        (
            vec![
                "capture".into(),
                "decode".into(),
                d.path("bad"),
                "--radio".into(),
                "toyclone".into(),
                "--target".into(),
                d.path("junk"),
            ],
            1,
        ),
    ];
    for (args, want) in cases {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let o = rig.run(&refs);
        assert_eq!(o.code, want, "{args:?}: {}", o.err);
    }
    assert_eq!(rig.opens(), 0);
}

/// The variant scenario (P34): the radio holds the base image with the declared variant model code.
fn variant_write(live: bool, flag: bool, name: &str) -> (Out, Dir, Rig) {
    let sessions = scenario("toyclone", "variant_unconfirmed");
    let rig = Rig::new(sessions.into_iter().map(|(_, t)| t).collect(), vec![]);
    let d = Dir::new(name);
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let bk = d.path("bk");
    let image = image_of("toyclone", "variant_unconfirmed");
    let mut args = vec!["write", "--json", "--port", "p"];
    if live {
        args.extend(["--live", "--backup-dir", &bk]);
    }
    if flag {
        args.push("--confirm-variant");
    }
    args.push(&image);
    let o = rig.run(&args);
    (o, d, rig)
}

#[test]
fn a_variant_write_without_the_flag_ends_with_the_identity_refusal_code_and_saves_nothing() {
    let (o, d, rig) = variant_write(true, false, "variant-cli-unconfirmed");
    assert_eq!(o.code, 4, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("driver_error", &j);
    assert_eq!(j["code"], "variant-confirmation-required");
    let m = j["message"].as_str().unwrap();
    assert!(
        m.contains("TC1A") && m.contains("TC1D") && m.contains("output_stage"),
        "{m}"
    );
    // the same exit code as a model mismatch
    assert_eq!(rigpack_io::report::exit_of_code("model-mismatch"), 4);
    assert_eq!(std::fs::read_dir(d.0.join("bk")).unwrap().count(), 0);
    assert!(rig.sent().iter().all(|f| f.0 == GatePath::Read));
}

#[test]
fn a_variant_write_with_the_flag_passes_step_5_saves_the_backup_and_the_policy_refuses() {
    let (o, d, rig) = variant_write(true, true, "variant-cli-confirmed");
    assert_eq!(o.code, 4, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("driver_error", &j);
    assert_eq!(j["code"], "policy-refused");
    assert_eq!(std::fs::read_dir(d.0.join("bk")).unwrap().count(), 2);
    assert!(rig.sent().iter().all(|f| f.0 == GatePath::Read));
}

#[test]
fn the_variant_dry_run_lists_the_variants_and_whether_the_flag_was_given() {
    for flag in [false, true] {
        let (o, _d, rig) = variant_write(false, flag, "variant-cli-dry");
        assert_eq!(o.code, 0, "{} {}", o.out, o.err);
        let j = one_json(&o);
        machine_schema("dry_run", &j);
        assert_eq!(j["variants"][0]["model"], "TC1D");
        assert_eq!(
            j["variants"][0]["fields"],
            json!(["output_stage", "front_panel"])
        );
        assert_eq!(j["variant_confirmed"], flag);
        assert_eq!(rig.opens(), 0);
    }
    // an image whose model has no pair lists none
    let rig = Rig::none();
    let image = image_of("toyclone", "size_mismatch");
    let o = rig.run(&["write", "--json", &image]);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    let j = one_json(&o);
    assert_eq!(j["variants"], json!([]));
    assert_eq!(j["variant_confirmed"], false);
    // the text form names the variants
    let (o, _d, _) = variant_write(false, true, "variant-cli-text");
    assert_eq!(o.code, 0);
    let rig = Rig::none();
    let image = image_of("toyclone", "variant_unconfirmed");
    let t = rig.run(&["write", "--confirm-variant", &image]);
    assert!(
        t.out.contains("TC1D (output_stage, front_panel)")
            && t.out.contains("variant confirmed: true"),
        "{}",
        t.out
    );
}

#[test]
fn a_read_of_a_variant_radio_is_still_a_model_mismatch() {
    let sessions = scenario("toyclone", "variant_unconfirmed");
    let rig = Rig::new(sessions.into_iter().map(|(_, t)| t).collect(), vec![]);
    let d = Dir::new("variant-cli-read");
    let (bk, out) = (d.path("bk"), d.path("out.bin"));
    let o = rig.run(&[
        "read",
        "--json",
        "--radio",
        "toyclone",
        "--out",
        &out,
        "--port",
        "p",
        "--model",
        "TC1A",
        "--backup-dir",
        &bk,
    ]);
    assert_eq!(o.code, 4, "{} {}", o.out, o.err);
    assert_eq!(one_json(&o)["code"], "model-mismatch");
}

// --- the restore run (schema 0.3.17, P31, F25) ------------------------------------------------------------------

fn restore_transcripts(scenario: &str) -> Vec<rigpack_io::Transcript> {
    let dir = conformance("toyclone/restore").join(scenario);
    let mut files: Vec<std::path::PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().as_encoded_bytes()[0].is_ascii_digit())
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let v: Value = serde_json::from_slice(&fs::read(p).unwrap()).unwrap();
            rigpack_io::Transcript::from_json(&v).unwrap()
        })
        .collect()
}

fn restore_file(name: &str) -> String {
    path(&format!("toyclone/restore/inputs/{name}"))
}

fn step_names(j: &Value) -> Vec<&str> {
    j["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["step"].as_str().unwrap())
        .collect()
}

#[test]
fn a_dry_run_restore_prints_the_three_steps_and_opens_nothing() {
    let rig = Rig::new(restore_transcripts("full"), vec![]);
    let file = restore_file("container_radio_read.tcx");
    let o = rig.run(&[
        "restore",
        "--json",
        "--set",
        "backlight=high",
        "--set",
        "squelch=4",
        &file,
    ]);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("restore_report", &j);
    assert_eq!(j["kind"], "restore-dry-run");
    assert_eq!(step_names(&j), ["write", "restart", "live-set"]);
    assert_eq!(j["steps"][2]["plan"]["pairs"][0]["key"], "squelch");
    assert_eq!(j["steps"][2]["plan"]["pairs"][1]["key"], "backlight");
    assert_eq!(j["steps"][2]["temporary"], json!(["squelch"]));
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
    let t = rig.run(&["restore", "--set", "squelch=4", &file]);
    assert_eq!(t.code, 0, "{}", t.err);
    for word in ["step 1 write", "step 2 restart", "step 3 live-set"] {
        assert!(t.out.contains(word), "{}", t.out);
    }
}

#[test]
fn a_live_restore_on_the_fake_succeeds_and_returns_the_three_step_result() {
    let rig = Rig::new(restore_transcripts("full"), vec![]);
    let file = restore_file("container_radio_read.tcx");
    let o = rig.run(&[
        "restore",
        "--json",
        "--live",
        "--allow-unverified",
        "--port",
        "p",
        "--set",
        "backlight=high",
        "--set",
        "squelch=4",
        &file,
    ]);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("restore_report", &j);
    assert_eq!(j["kind"], "restore");
    assert_eq!(j["events"], serde_json::json!([]));
    assert_eq!(step_names(&j), ["write", "restart", "live-set"]);
    assert_eq!(j["steps"][1]["probes"], 3);
    let sent: Vec<String> = rig
        .sent()
        .iter()
        .map(|f| String::from_utf8_lossy(&f.1).into_owned())
        .collect();
    let sets: Vec<&String> = sent
        .iter()
        .filter(|f| f.starts_with("SQL ") || f.starts_with("BL "))
        .collect();
    assert_eq!(sets, ["SQL 4\r", "SQL 2\r", "BL 2\r"]);
}

#[test]
fn a_restore_of_the_new_file_container_ends_with_backup_not_radio_read_before_any_line() {
    let file = restore_file("container_new_file.tcx");
    for live in [false, true] {
        let rig = Rig::new(vec![], vec![]);
        let mut args = vec!["restore", "--json", "--set", "squelch=4"];
        if live {
            args.extend(["--live", "--port", "p"]);
        }
        args.push(&file);
        let o = rig.run(&args);
        assert_eq!(o.code, 4, "{} {}", o.out, o.err);
        let j = one_json(&o);
        machine_schema("driver_error", &j);
        assert_eq!(j["code"], "backup-not-radio-read");
        assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
        assert!(!rig.default_backups().exists());
    }
}

#[test]
fn a_live_restore_without_a_port_is_refused_before_any_line() {
    let rig = Rig::new(restore_transcripts("full"), vec![]);
    let file = restore_file("container_radio_read.tcx");
    let o = rig.run(&["restore", "--live", "--set", "squelch=4", &file]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert!(o.err.contains("--port"), "{}", o.err);
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
    // a malformed --set is refused as well
    let o = rig.run(&["restore", "--set", "squelch", &file]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert_eq!(rig.opens(), 0);
}

#[test]
fn a_failed_restart_names_its_step_and_exits_with_the_code_of_its_error() {
    let rig = Rig::new(restore_transcripts("restart_timeout"), vec![]);
    let file = restore_file("container_radio_read.tcx");
    let o = rig.run(&[
        "restore",
        "--json",
        "--live",
        "--allow-unverified",
        "--port",
        "p",
        "--set",
        "squelch=4",
        &file,
    ]);
    assert_eq!(o.code, 1, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("driver_error", &j);
    assert_eq!(
        (j["code"].as_str(), j["step"].as_str()),
        (Some("restore-restart-timeout"), Some("restart"))
    );
}

// --- the restore run over packets -----------------------------------------------------------------------------

/// The arguments of a toypacket restore of the input `file`, items in reverse of the declared order, no port.
fn packet_restore_args<'a>(file: &'a str, more: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "restore",
        "--radio",
        "toypacket",
        "--set",
        "gain=12",
        "--set",
        "tone=5",
    ];
    args.extend_from_slice(more);
    args.push(file);
    args
}

#[test]
fn a_dry_run_packet_restore_needs_no_port_and_opens_nothing() {
    let rig = Rig::new(vec![], packet_restore("full"));
    let file = path("toypacket/restore/inputs/radio_edit.tpimg");
    let o = rig.run(&packet_restore_args(&file, &["--json"]));
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("restore_report", &j);
    assert_eq!(j["kind"], "restore-dry-run");
    assert_eq!(step_names(&j), ["write", "restart", "live-set"]);
    assert_eq!(j["steps"][2]["plan"]["pairs"][0]["key"], "tone");
    assert_eq!(j["steps"][2]["plan"]["pairs"][1]["key"], "gain");
    let t = rig.run(&packet_restore_args(&file, &[]));
    assert_eq!(t.code, 0, "{}", t.err);
    for word in ["probe every 250 ms, for at most 3000 ms", "tone, gain"] {
        assert!(t.out.contains(word), "{}", t.out);
    }
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
}

#[test]
fn a_live_packet_restore_needs_no_port_and_reports_the_three_steps() {
    let dir = Dir::new("packet-restore");
    let backups = dir.path("");
    let file = path("toypacket/restore/inputs/radio_edit.tpimg");
    let rig = Rig::new(vec![], packet_restore("full"));
    let o = rig.run(&packet_restore_args(
        &file,
        &["--json", "--live", "--backup-dir", &backups],
    ));
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("restore_report", &j);
    assert_eq!(j["kind"], "restore");
    assert_eq!(step_names(&j), ["write", "restart", "live-set"]);
    assert_eq!(j["steps"][1]["probes"], 3);
    let rig = Rig::new(vec![], packet_restore("full"));
    let t = rig.run(&packet_restore_args(
        &file,
        &["--live", "--backup-dir", &backups],
    ));
    assert_eq!(t.code, 0, "{} {}", t.out, t.err);
    for word in ["restored: write done", "3 probes", "2 items set"] {
        assert!(t.out.contains(word), "{}", t.out);
    }
}

#[test]
fn each_failing_packet_restore_exits_with_its_code_and_names_the_step() {
    for (name, input, code, step) in [
        (
            "restart_timeout",
            "radio_edit",
            "restore-restart-timeout",
            Some("restart"),
        ),
        (
            "other_model",
            "radio_edit",
            "model-mismatch",
            Some("restart"),
        ),
        (
            "write_failed",
            "radio_edit",
            "readback-mismatch",
            Some("write"),
        ),
        (
            "live_set_failed",
            "radio_edit",
            "machine-failed",
            Some("live-set"),
        ),
        (
            "undeclared_model",
            "radio_edit_tp1b",
            "restore-not-declared",
            None,
        ),
    ] {
        let dir = Dir::new(&format!("packet-restore-{name}"));
        let backups = dir.path("");
        let file = path(&format!("toypacket/restore/inputs/{input}.tpimg"));
        let handed = packet_restore(name);
        let count = handed.len();
        let rig = Rig::new(vec![], handed);
        let o = rig.run(&packet_restore_args(
            &file,
            &["--json", "--live", "--backup-dir", &backups],
        ));
        assert_eq!(
            o.code,
            rigpack_io::report::exit_of_code(code),
            "{name}: {} {}",
            o.out,
            o.err
        );
        let j = one_json(&o);
        assert_eq!(
            (j["code"].as_str(), j["step"].as_str()),
            (Some(code), step),
            "{name}"
        );
        assert_eq!(rig.opens(), count, "{name}");
    }
}

#[test]
fn a_live_restore_of_a_serial_radio_without_a_port_is_still_refused() {
    let rig = Rig::new(restore_transcripts("full"), vec![]);
    let file = restore_file("container_radio_read.tcx");
    let o = rig.run(&["restore", "--live", "--set", "squelch=4", &file]);
    assert_eq!(o.code, 4, "{} {}", o.out, o.err);
    assert!(o.err.contains("--port"), "{}", o.err);
    assert_eq!(rig.opens(), 0);
}

// --- the wire log (P50) -----------------------------------------------------------------------------------------

fn wire_events(d: &Dir, name: &str) -> rigpack_io::PcapngRead {
    let r = rigpack_io::pcapng::import(&d.get(name)).unwrap();
    assert_eq!(
        r.cut_off, None,
        "a finished run leaves a log that is not cut off"
    );
    r
}

#[test]
fn an_identify_and_a_read_wire_log_read_to_the_frames_of_the_capture_text() {
    let d = Dir::new("wire-identify");
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let o = rig.run(&[
        "identify",
        "--radio",
        "toyclone",
        "--port",
        "p",
        "--capture",
        &d.path("cap"),
        "--wire-log",
        &d.path("wire"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let cap = parse_capture(&String::from_utf8(d.get("cap")).unwrap(), Kind::Stream).unwrap();
    assert!(!cap.events.is_empty());
    assert_eq!(wire_events(&d, "wire").transcript.events, cap.events);
    // the same run without the log sends the same frames
    let bare = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let o = bare.run(&["identify", "--radio", "toyclone", "--port", "p"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(rig.sent(), bare.sent());

    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let mut args = read_args("toyclone", "TC1A", &d.path("img"), &d.path("bk"));
    args.extend([
        "--capture".to_string(),
        d.path("rcap"),
        "--wire-log".to_string(),
        d.path("rwire"),
    ]);
    let o = go(&rig, &args);
    assert_eq!(o.code, 0, "{}", o.err);
    let cap = parse_capture(&String::from_utf8(d.get("rcap")).unwrap(), Kind::Stream).unwrap();
    assert_eq!(wire_events(&d, "rwire").transcript.events, cap.events);
}

#[test]
fn an_existing_wire_log_is_refused_before_any_open_and_force_overwrites_it() {
    let d = Dir::new("wire-exists");
    std::fs::write(d.0.join("wire"), b"keep").unwrap();
    let rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    let args = [
        "identify",
        "--radio",
        "toyclone",
        "--port",
        "p",
        "--wire-log",
        &d.path("wire"),
    ];
    let o = rig.run(&args);
    assert_eq!((o.code, rig.opens()), (1, 0), "{}", o.err);
    assert!(rig.sent().is_empty());
    assert_eq!(d.get("wire"), b"keep");
    let mut forced = args.to_vec();
    forced.push("--force");
    assert_eq!(rig.run(&forced).code, 0);
    assert!(!wire_events(&d, "wire").transcript.events.is_empty());
    // a write names its own overwrite flag
    let image = image_of("toyclone", "success");
    let rig = Rig::none();
    let o = rig.run(&["write", &image, "--wire-log", &d.path("wire")]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("--force-capture"), "{}", o.err);
}

#[test]
fn a_dry_run_write_leaves_a_log_with_no_events() {
    let d = Dir::new("wire-dry");
    let rig = Rig::none();
    let image = image_of("toyclone", "success");
    let o = rig.run(&["write", &image, "--wire-log", &d.path("wire")]);
    assert_eq!(o.code, 0, "{}", o.err);
    let r = wire_events(&d, "wire");
    assert!(r.transcript.events.is_empty());
    assert_eq!(rig.opens(), 0);
}

#[test]
fn a_restore_of_an_unverified_model_is_refused_without_the_flag_and_runs_with_it() {
    let file = restore_file("container_radio_read.tcx");
    // without the flag: refused after the backup read, no write-path frame
    let rig = Rig::new(restore_transcripts("unverified_refused"), vec![]);
    let o = rig.run(&[
        "restore",
        "--json",
        "--live",
        "--port",
        "p",
        "--set",
        "squelch=4",
        &file,
    ]);
    assert_eq!(o.code, 4, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("driver_error", &j);
    assert_eq!(
        (
            j["code"].as_str(),
            j["model"].as_str(),
            j["status"].as_str()
        ),
        (Some("model-unverified"), Some("TC1F"), Some("unverified"))
    );
    assert_eq!(j["step"], "write");
    assert!(rig
        .sent()
        .iter()
        .all(|f| f.0 == rigpack_proto::GatePath::Read));
    // the dry run reports the status and the flag
    let rig = Rig::new(restore_transcripts("full"), vec![]);
    for (extra, set) in [(None, false), (Some("--allow-unverified"), true)] {
        let mut args = vec!["restore", "--json", "--set", "squelch=4"];
        args.extend(extra);
        args.push(&file);
        let o = rig.run(&args);
        assert_eq!(o.code, 0, "{} {}", o.out, o.err);
        let j = one_json(&o);
        machine_schema("restore_report", &j);
        let plan = &j["steps"][0]["plan"];
        assert_eq!(plan["model_status"], "unverified");
        assert_eq!(plan["allow_unverified"], set);
    }
}

#[test]
fn a_compatibility_scenario_reports_its_outcome_in_json_and_text_and_a_dry_run_lists_the_pairs() {
    for (name, outcome) in [
        ("compat_as_is", "write-as-is"),
        ("compat_convert", "convert"),
    ] {
        let sessions = scenario("toyclone", name);
        let image = image_of("toyclone", name);
        // the text report names the outcome and both models
        let rig = Rig::new(sessions.iter().map(|(_, t)| t.clone()).collect(), vec![]);
        let d = Dir::new(&format!("compat-text-{name}"));
        std::fs::create_dir(d.0.join("bk")).unwrap();
        let bk = d.path("bk");
        let mut args = vec!["write", "--live", "--port", "p", "--backup-dir", &bk];
        if name == "compat_convert" {
            args.push("--allow-unverified");
        }
        args.push(&image);
        let o = rig.run(&args);
        assert_eq!(o.code, 0, "{name}: {} {}", o.out, o.err);
        let line = format!(
            "model compatibility: {outcome} (image {}, radio TC1A)",
            if name == "compat_as_is" {
                "TC1E"
            } else {
                "TC1F"
            }
        );
        assert!(o.out.contains(&line), "{name}: {}", o.out);
        // the dry run lists the pairs declared for the image's model
        let rig = Rig::new(vec![], vec![]);
        let o = rig.run(&["write", "--json", &image]);
        assert_eq!(o.code, 0, "{name}: {} {}", o.out, o.err);
        let j = one_json(&o);
        machine_schema("report", &j);
        assert_eq!(j["compatibility"][0]["radio"], "TC1A", "{name}");
        assert_eq!(j["compatibility"][0]["outcome"], outcome, "{name}");
        assert_eq!(rig.opens(), 0);
    }
}

#[test]
fn a_preserve_scenario_names_its_set_and_parts_in_text_and_a_dry_run_lists_the_declaration() {
    for name in ["preserve_merge", "preserve_clone"] {
        let sessions = scenario("toyclone", name);
        let image = image_of("toyclone", name);
        let clone = name == "preserve_clone";
        let rig = Rig::new(sessions.iter().map(|(_, t)| t.clone()).collect(), vec![]);
        let d = Dir::new(&format!("preserve-text-{name}"));
        std::fs::create_dir(d.0.join("bk")).unwrap();
        let bk = d.path("bk");
        let mut args = vec!["write", "--live", "--port", "p", "--backup-dir", &bk];
        if clone {
            args.push("--clone");
        }
        args.push(&image);
        let o = rig.run(&args);
        assert_eq!(o.code, 0, "{name}: {} {}", o.out, o.err);
        assert!(
            o.out.contains("radio-owned parts: set marked"),
            "{name}: {}",
            o.out
        );
        for part in sessions[0].0["driver"]["preserve"]["parts"]
            .as_array()
            .unwrap()
        {
            let line = format!(
                "{} {} (start {}, length {}): {} bytes changed",
                part["kind"].as_str().unwrap(),
                part["id"].as_str().unwrap(),
                part["start"],
                part["length"],
                part["changed"]
            );
            assert!(o.out.contains(&line), "{name}: {line}\n{}", o.out);
        }
        // the dry run lists the declared sets and, with the option, the clone parts; it opens nothing
        let rig = Rig::new(vec![], vec![]);
        let mut args = vec!["write", "--json"];
        if clone {
            args.push("--clone");
        }
        args.push(&image);
        let o = rig.run(&args);
        assert_eq!(o.code, 0, "{name}: {} {}", o.out, o.err);
        let j = one_json(&o);
        machine_schema("report", &j);
        assert_eq!(j["preserve"]["sets"][0]["id"], "marked", "{name}");
        assert_eq!(
            j["preserve"]["sets"][0]["markers"][0]["value"], "3905",
            "{name}"
        );
        assert_eq!(
            j["preserve"]["kind"],
            if clone { json!("clone") } else { json!(null) }
        );
        assert_eq!(j["preserve"]["kind_parts"].is_object(), clone, "{name}");
        assert_eq!(rig.opens(), 0);
    }
}

// --- the stored payload and plan (schema 0.1.16, P49) -------------------------------------------------------------

fn payload_write(name: &str, bk_name: &str, d: &Dir, extra: &[&str]) -> (Out, Rig) {
    let sessions = scenario("toyclone", name);
    let rig = Rig::new(sessions.into_iter().map(|(_, t)| t).collect(), vec![]);
    std::fs::create_dir_all(d.0.join(bk_name)).unwrap();
    let bk = d.path(bk_name);
    let image = image_of("toyclone", name);
    let mut args = vec![
        "write",
        "--json",
        "--port",
        "p",
        "--live",
        "--backup-dir",
        &bk,
    ];
    args.extend(extra);
    args.push(&image);
    let o = rig.run(&args);
    (o, rig)
}

fn sha_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn a_live_write_prints_the_stored_payload_and_plan_and_the_text_names_them() {
    let d = Dir::new("payload-cli");
    let (o, _) = payload_write("payload_stored", "bk", &d, &[]);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("report", &j);
    let s = &j["stored_payload"];
    let payload = std::fs::read(s["payload"].as_str().unwrap()).unwrap();
    assert_eq!(s["sha256"], sha_hex(&payload));
    assert_eq!(s["size"], payload.len());
    let plan = std::fs::read(s["plan"].as_str().unwrap()).unwrap();
    assert_eq!(s["plan_sha256"], sha_hex(&plan));
    // the text form names both files
    let d2 = Dir::new("payload-cli-text");
    std::fs::create_dir(d2.0.join("bk")).unwrap();
    let sessions = scenario("toyclone", "payload_stored");
    let rig = Rig::new(sessions.into_iter().map(|(_, t)| t).collect(), vec![]);
    let (bk, image) = (d2.path("bk"), image_of("toyclone", "payload_stored"));
    let o = rig.run(&[
        "write",
        "--port",
        "p",
        "--live",
        "--backup-dir",
        &bk,
        &image,
    ]);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
    assert!(
        o.out.contains("stored payload") && o.out.contains("plan "),
        "{}",
        o.out
    );
}

#[test]
fn a_planted_different_payload_file_ends_with_payload_exists_different_and_no_write_frame() {
    let probe = Dir::new("payload-cli-probe");
    let (o, _) = payload_write("payload_stored", "bk", &probe, &[]);
    let name = std::path::Path::new(one_json(&o)["stored_payload"]["payload"].as_str().unwrap())
        .file_name()
        .unwrap()
        .to_owned();
    let d = Dir::new("payload-cli-planted");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let planted = d.0.join("bk").join(name);
    std::fs::write(&planted, b"other").unwrap();
    let (o, rig) = payload_write("payload_stored", "bk", &d, &[]);
    assert_eq!(o.code, 1, "{} {}", o.out, o.err);
    let j = one_json(&o);
    machine_schema("driver_error", &j);
    assert_eq!(j["code"], "payload-exists-different");
    assert_eq!(std::fs::read(&planted).unwrap(), b"other");
    assert_eq!(rig.opens(), 1);
    assert!(rig.sent().iter().all(|f| f.0 == GatePath::Read));
}
