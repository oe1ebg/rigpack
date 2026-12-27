//! The `report` subcommand (SPEC R13.12) over the synthetic packs: a report of every fixture file and of the fake radios
//! follows the support report schema, holds no message text, no frame bytes, no secret and no private device-info
//! value, and a failed session still gives a report.

use std::fs;

use rigpack_conformance::assert_result;
use rigpack_io::Transcript;
use rigpack_pack_toypacket::driver::identity as tp_identity;
use serde_json::{json, Value};

use crate::common::{cli, conformance, files, s, scenario, transcripts, Dir, Out, Rig, PACKS};

const TP_RADIO: &str = "toypacket/proto/radio_normal.tpimg";

fn schema(report: &Value, what: &str) {
    assert_result("support_report.schema.json", None, report, what);
}

fn load(d: &Dir, name: &str) -> Value {
    serde_json::from_slice(&d.get(name)).unwrap()
}

fn tp_model() -> String {
    tp_identity(&fs::read(conformance(TP_RADIO)).unwrap())
        .unwrap()
        .model
}

/// The names of the keys of every object in `v`.
fn keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.push(k.clone());
                keys(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| keys(x, out)),
        _ => {}
    }
}

fn tc_args<'a>(out: &'a str, dir: &'a str) -> Vec<&'a str> {
    vec![
        "report",
        "--json",
        "--port",
        "/dev/fake",
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
        "-o",
        out,
        "--backup-dir",
        dir,
    ]
}

fn toyclone_rig() -> Rig {
    Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![])
}

#[test]
fn a_report_of_every_fixture_file_follows_the_schema_and_names_the_versions() {
    let d = Dir::new("report-files");
    let version = cli(&["version", "--json"]).json_lines()[0].clone();
    let mut n = 0;
    for (pack, exts) in PACKS {
        for (name, path) in files(pack, exts) {
            let out = d.path("r.json");
            let _ = fs::remove_file(&out);
            let o = cli(&["report", "--json", &s(&path), "-o", &out]);
            assert_eq!(o.code, 0, "{pack}/{name}: {}", o.err);
            assert_eq!(
                o.json_lines(),
                [json!({"source": "file", "output": out})],
                "{name}"
            );
            let r = load(&d, "r.json");
            schema(&r, &format!("{pack}/{name}"));
            assert_eq!(r["source"], "file");
            assert_eq!(r["failure"], Value::Null);
            assert_eq!(r["kit_version"], version["kit_version"]);
            assert_eq!(r["pack"]["id"], pack);
            let want = version["packs"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["id"] == pack)
                .unwrap();
            assert_eq!(r["pack"]["spec_version"], want["spec_version"], "{name}");
            assert_eq!(r["unexplained_frames"], json!([]));
            assert_eq!(r["exchange"], json!([]));
            let detect = cli(&["detect", "--json", &s(&path)]).json_lines()[0].clone();
            assert_eq!(r["identity"]["size"], detect["size"], "{name}");
            assert_eq!(r["identity"]["model"], detect["model"], "{name}");
            assert_eq!(r["model_status"], detect["model_status"], "{name}");
            n += 1;
        }
    }
    assert!(n > 20, "{n} reports");
}

#[test]
fn a_report_of_a_listed_but_unverified_model_names_that_status() {
    let d = Dir::new("report-unverified");
    let path = conformance("toyclone/files/image_b_unverified.tcimg");
    let o = cli(&["report", &s(&path), "-o", &d.path("r.json")]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(load(&d, "r.json")["model_status"], "unverified");
}

#[test]
fn an_existing_report_is_refused_without_force_and_stays_as_it_was() {
    let d = Dir::new("report-force");
    let path = s(&conformance("toyclone/files/image_a_basic.tcimg"));
    let out = d.path("r.json");
    fs::write(&out, b"mine").unwrap();
    let o = cli(&["report", &path, "-o", &out]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("--force"), "{}", o.err);
    assert_eq!(d.get("r.json"), b"mine");
    let o = cli(&["report", &path, "-o", &out, "--force"]);
    assert_eq!(o.code, 0, "{}", o.err);
    schema(&load(&d, "r.json"), "forced");
    // the text form names the output
    let o = cli(&["report", &path, "-o", &out, "--force"]);
    assert!(o.out.contains(&out), "{}", o.out);
}

#[test]
fn a_report_needs_one_source_and_an_output() {
    let d = Dir::new("report-usage");
    let path = s(&conformance("toyclone/files/image_a_basic.tcimg"));
    let both = cli(&[
        "report",
        &path,
        "--radio",
        "toyclone",
        "-o",
        &d.path("r.json"),
    ]);
    assert_eq!(both.code, 2, "{}", both.err);
    let none = cli(&["report", "-o", &d.path("r.json")]);
    assert_eq!(none.code, 2, "{}", none.err);
    let no_out = cli(&["report", &path]);
    assert_eq!(no_out.code, 2, "{}", no_out.err);
    let missing = cli(&["report", "/no/such/file.bin", "-o", &d.path("r.json")]);
    assert_eq!(missing.code, 1);
    assert!(!d.has("r.json"));
    let junk = d.path("junk.bin");
    fs::write(&junk, b"not a radio file").unwrap();
    let o = cli(&["report", &junk, "-o", &d.path("r.json")]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(!d.has("r.json"));
}

#[test]
fn the_findings_of_a_report_are_those_of_check_without_their_texts() {
    let d = Dir::new("report-findings");
    let path = conformance("toyclone/check/unseen_vendor_content.tcimg");
    let p = s(&path);
    let o = cli(&["report", &p, "-o", &d.path("r.json")]);
    assert_eq!(o.code, 0, "{}", o.err);
    let r = load(&d, "r.json");
    schema(&r, "unseen vendor");
    let check = cli(&["check", "--json", &p]).json_lines()[0].clone();
    let rows = |v: &Value| -> Vec<(Value, Value, Value, Value)> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|f| {
                (
                    f["code"].clone(),
                    f["severity"].clone(),
                    f["region"].clone(),
                    f["offset"].clone(),
                )
            })
            .collect()
    };
    assert_eq!(rows(&r["findings"]), rows(&check["findings"]));
    assert!(!r["findings"].as_array().unwrap().is_empty());
    let mut all = Vec::new();
    keys(&r, &mut all);
    assert!(!all.iter().any(|k| k == "message"), "{all:?}");
    // the range that the pack has not seen, with its key, place and content; nothing else of the file
    let bytes = fs::read(&path).unwrap();
    assert_eq!(
        r["unseen_values"],
        json!([{
            "key": "tc_image.vendor", "region": "tc_image.vendor", "offset": 1722, "size": 12,
            "content": bytes[1722..1734].iter().map(|b| format!("{b:02x}")).collect::<String>(),
        }])
    );
    // a fixture whose vendor content is in values_seen lists none
    let seen = conformance("toyclone/files/image_a_basic.tcimg");
    let o = cli(&["report", &s(&seen), "-o", &d.path("seen.json"), "--force"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(load(&d, "seen.json")["unseen_values"], json!([]));
    // no decoded value of the file: no key of a channel, a setting or a name
    assert!(!all.iter().any(|k| k == "channels" || k == "settings"));
}

/// `container_a.tcx` with content in the vendor range of its embedded image that the pack has not seen, and with its
/// checksum right; and the offset of that range in the file.
fn container_with_unseen_vendor() -> (Vec<u8>, usize) {
    let mut b = fs::read(conformance("toyclone/files/container_a.tcx")).unwrap();
    let at = 212 + 1722;
    b[at..at + 12].copy_from_slice(b"ABCDEFGHIJKL");
    let n = b.len() - 2;
    let sum = b[..n].iter().fold(0u16, |a, x| a.wrapping_add((*x).into()));
    b[n..].copy_from_slice(&sum.to_le_bytes());
    (b, at)
}

#[test]
fn a_report_lists_the_unseen_ranges_of_an_image_inside_a_container() {
    let d = Dir::new("report-container");
    let (bytes, at) = container_with_unseen_vendor();
    let f = d.path("c.tcx");
    fs::write(&f, &bytes).unwrap();
    let o = cli(&["report", &f, "-o", &d.path("r.json")]);
    assert_eq!(o.code, 0, "{}", o.err);
    let r = load(&d, "r.json");
    schema(&r, "container");
    // the offset is the one the finding of the range has
    assert_eq!(r["findings"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["findings"][0]["offset"], at);
    assert_eq!(
        r["unseen_values"],
        json!([{"key": "tc_image.vendor", "region": "tc_image.vendor", "offset": at, "size": 12,
                "content": "4142434445464748494a4b4c"}])
    );
}

#[test]
fn a_report_never_overwrites_the_file_it_reports_on() {
    let d = Dir::new("report-same");
    let image = fs::read(conformance("toyclone/files/image_a_basic.tcimg")).unwrap();
    let f = d.path("mine.tcimg");
    fs::write(&f, &image).unwrap();
    fs::create_dir(d.0.join("sub")).unwrap();
    #[cfg_attr(not(unix), allow(unused_mut))] // only the unix block below extends it
    let mut others = vec![f.clone(), d.path("sub/../mine.tcimg")];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&f, d.path("soft")).unwrap();
        fs::hard_link(&f, d.path("hard")).unwrap();
        others.extend([d.path("soft"), d.path("hard")]);
    }
    for out in &others {
        let o = cli(&["report", &f, "-o", out, "--force"]);
        assert_eq!(o.code, 2, "{out}: {}", o.err);
        assert_eq!(d.get("mine.tcimg"), image, "{out}");
    }
}

#[test]
fn a_written_report_comes_with_the_hint_to_check_it_before_it_is_sent() {
    let d = Dir::new("report-hint");
    let path = s(&conformance("toyclone/files/image_a_basic.tcimg"));
    for json in [&["--json"][..], &[]] {
        let mut args = vec!["report", &path, "--force", "-o"];
        let out = d.path("r.json");
        args.push(&out);
        args.extend(json);
        let o = cli(&args);
        assert_eq!(o.code, 0, "{}", o.err);
        assert_eq!(o.err.lines().count(), 1, "{}", o.err);
        assert!(o.err.contains("raw bytes"), "{}", o.err);
        assert!(o.err.contains("before you send"), "{}", o.err);
    }
    let o = cli(&["report", "/no/such/file", "-o", &d.path("n.json")]);
    assert!(
        !o.err.contains("before you send"),
        "no report, no hint: {}",
        o.err
    );
}

#[test]
fn a_report_of_a_file_with_secrets_holds_no_secret_value() {
    let d = Dir::new("report-secret-file");
    let mut checked = 0;
    for (name, path) in files("toyclone", &["tcimg", "tcx", "tcb", "tcn"]) {
        let doc: Value =
            serde_json::from_slice(&fs::read(path.with_extension("secrets.json")).unwrap())
                .unwrap();
        let values: Vec<String> = doc["secrets"]
            .as_object()
            .unwrap()
            .values()
            .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
            .filter(|t| t.len() >= 4)
            .collect();
        if values.is_empty() {
            continue;
        }
        let o = cli(&["report", &s(&path), "-o", &d.path("r.json"), "--force"]);
        assert_eq!(o.code, 0, "{name}: {}", o.err);
        let text = String::from_utf8(d.get("r.json")).unwrap();
        for v in &values {
            let hex: String = v.bytes().map(|b| format!("{b:02x}")).collect();
            assert!(!text.contains(v.as_str()), "{name}: {v}");
            assert!(!text.contains(&hex), "{name}: {v} as hex");
            assert!(!o.out.contains(v.as_str()) && !o.err.contains(v.as_str()));
        }
        checked += 1;
    }
    assert!(checked >= 5, "{checked}");
}

#[test]
fn a_toyclone_radio_report_holds_the_session_and_sends_on_the_read_path_only() {
    let rig = toyclone_rig();
    let d = Dir::new("report-tc");
    fs::create_dir(d.0.join("bk")).unwrap();
    let out = d.path("r.json");
    let o = rig.run(&tc_args(&out, &d.path("bk")));
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.json_lines(), [json!({"source": "radio", "output": out})]);
    let r = load(&d, "r.json");
    schema(&r, "toyclone radio");
    assert_eq!(r["source"], "radio");
    assert_eq!(r["failure"], Value::Null);
    assert_eq!(r["pack"]["id"], "toyclone");
    assert_eq!(r["identity"]["model"], "TC1A");
    assert_eq!(r["model_status"], "verified");
    assert_eq!(r["device_info"], Value::Null);
    assert!(rig
        .sent()
        .iter()
        .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
    // one entry per event of the recorded session, in order; a send names the read path and its entry
    let script = &scenario("toyclone", "success")[0].0["events"];
    let ex: Vec<&Value> = r["exchange"].as_array().unwrap().iter().collect();
    assert_eq!(ex.len(), script.as_array().unwrap().len());
    for (e, want) in ex.iter().zip(script.as_array().unwrap()) {
        if want.get("control").is_some() {
            assert_eq!(e["direction"], "control");
            assert_eq!(e["length"], 0);
            continue;
        }
        if let Some(hex) = want.get("send") {
            assert_eq!(e["direction"], "send");
            assert_eq!(e["length"], hex.as_str().unwrap().len() / 2);
            assert_eq!(e["gate"]["path"], "read");
            assert!(e["gate"]["entry"].as_str().unwrap().starts_with("rd_"));
        } else {
            assert_eq!(e["direction"], "recv");
            assert_eq!(e["length"], want["recv"].as_str().unwrap().len() / 2);
        }
    }
    let mut all = Vec::new();
    keys(&r, &mut all);
    assert!(!all
        .iter()
        .any(|k| k == "bytes" || k == "hex" || k == "data"));
    // the first receive is the answer to the ident request
    assert_eq!(ex[2]["step"], "ident");
    assert_eq!(r["unexplained_frames"], json!([]));
    assert!(!rig.base().exists(), "only the named backup folder is used");
}

#[test]
fn a_radio_report_without_a_model_asks_the_radio_first() {
    let mut sessions = transcripts("toyclone", "identify");
    sessions.extend(transcripts("toyclone", "success")[..1].to_vec());
    let rig = Rig::new(sessions, vec![]);
    let d = Dir::new("report-tc-ask");
    fs::create_dir(d.0.join("bk")).unwrap();
    let out = d.path("r.json");
    let o = rig.run(&[
        "report",
        "--port",
        "/dev/fake",
        "--radio",
        "toyclone",
        "-o",
        &out,
        "--backup-dir",
        &d.path("bk"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let r = load(&d, "r.json");
    schema(&r, "asked");
    assert_eq!(r["identity"]["model"], "TC1A");
    assert_eq!(rig.opens(), 2);
    assert!(rig
        .sent()
        .iter()
        .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
}

#[test]
fn a_toypacket_radio_report_holds_the_public_device_info_and_names_the_private_ones() {
    let session = |n: usize| {
        let text = fs::read(conformance(&format!(
            "toypacket/device_info/ok/{n:02}-record.json"
        )))
        .unwrap();
        Transcript::from_json(&serde_json::from_slice(&text).unwrap()).unwrap()
    };
    let mut packet = transcripts("toypacket", "success")[..1].to_vec();
    packet.extend([session(1), session(2), session(3)]);
    let rig = Rig::new(vec![], packet);
    let d = Dir::new("report-tp");
    fs::create_dir(d.0.join("bk")).unwrap();
    let out = d.path("r.json");
    let o = rig.run(&[
        "report",
        "--json",
        "--radio",
        "toypacket",
        "--model",
        &tp_model(),
        "-o",
        &out,
        "--backup-dir",
        &d.path("bk"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let r = load(&d, "r.json");
    schema(&r, "toypacket radio");
    let info = r["device_info"].as_array().unwrap();
    assert_eq!(info.len(), 7);
    let redacted: Vec<&str> = info
        .iter()
        .filter(|e| e.get("redacted").is_some())
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(redacted, ["info.serial", "info.owner"]);
    assert!(info
        .iter()
        .filter(|e| e.get("redacted").is_some())
        .all(|e| e.as_object().unwrap().len() == 2));
    let text = String::from_utf8(d.get("r.json")).unwrap();
    for secret in ["SN4711", "Mx Owl"] {
        assert!(!text.contains(secret), "{secret} in the report");
        assert!(!o.out.contains(secret) && !o.err.contains(secret));
    }
    assert!(rig
        .sent()
        .iter()
        .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
    // every send of the packet session names the read path and an entry of the read allowlist
    assert!(r["exchange"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["direction"] == "send")
        .all(|e| e["gate"]["path"] == "read"));
}

fn run_failed(sessions: Vec<Transcript>, extra: &[&str]) -> (Out, Value, Dir) {
    let rig = Rig::new(sessions, vec![]);
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = Dir::new(&format!("report-failed-{n}"));
    fs::create_dir(d.0.join("bk")).unwrap();
    let out = d.path("r.json");
    let bk = d.path("bk");
    let mut args = tc_args(&out, &bk);
    args.extend(extra);
    let o = rig.run(&args);
    let r = if d.has("r.json") {
        load(&d, "r.json")
    } else {
        Value::Null
    };
    (o, r, d)
}

fn cut(events: usize) -> Transcript {
    let mut doc = scenario("toyclone", "success")[0].0.clone();
    let list = doc["events"].as_array().unwrap()[..events].to_vec();
    doc["events"] = Value::Array(list);
    Transcript::from_json(&doc).unwrap()
}

#[test]
fn a_session_that_fails_still_gives_a_report_with_the_failure_and_the_missing_parts() {
    // the radio answers the ident request and then goes silent on the first block request
    let (o, r, _d) = run_failed(vec![cut(4)], &[]);
    assert_ne!(o.code, 0);
    assert_eq!(o.json_lines().len(), 1, "{}", o.out);
    schema(&r, "failed");
    let f = &r["failure"];
    assert_eq!(f["code"], "machine-failed");
    assert_eq!(f["reason"], "timeout");
    assert_eq!(f["step"], "read_block");
    assert_eq!(
        f["missing"],
        json!(["identity", "model_status", "findings", "unseen_values"])
    );
    // the list of missing parts is the list of the null parts
    let nulls: Vec<&str> = [
        "identity",
        "model_status",
        "device_info",
        "findings",
        "unseen_values",
    ]
    .into_iter()
    .filter(|k| r[*k].is_null())
    .collect();
    let missing: Vec<&str> = f["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert_eq!(
        nulls
            .iter()
            .copied()
            .filter(|k| *k != "device_info")
            .collect::<Vec<_>>(),
        missing
    );
    // what happened until the failure stays: the line setting, the ident request and its answer, the first block
    // request and the timeout
    let ex = r["exchange"].as_array().unwrap();
    let kinds: Vec<&str> = ex
        .iter()
        .map(|e| e["direction"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["control", "send", "recv", "send", "timeout"]);
}

#[test]
fn a_session_that_fails_before_the_first_step_has_no_step() {
    let (o, r, _d) = run_failed(vec![cut(0)], &[]);
    assert_ne!(o.code, 0);
    schema(&r, "failed first");
    assert_eq!(r["failure"]["step"], Value::Null);
    assert_eq!(
        r["failure"]["missing"],
        json!(["identity", "model_status", "findings", "unseen_values"])
    );
    assert!(r["identity"].is_null() && r["model_status"].is_null());
}

#[cfg(feature = "usb")]
mod observed {
    //! The observed endpoint of a USB radio (P36) in the debug capture and in the report, over the fake USB backend.

    use rigpack_cli::{Product, RadioEntry, SecretIo};
    use rigpack_io::usb::fake::{FakeUsb, InStep};
    use rigpack_io::{Clock, PacketOpener};
    use rigpack_pack_toypacket::fake_radio::{FakeRadio, Reply, Who};
    use rigpack_pack_toypacket::proto::protocol;

    use super::*;

    struct Idle;

    impl Clock for Idle {
        fn sleep(&mut self, _ms: u64) {}
    }

    /// A toypacket radio on the fake USB bus; with `extra`, a packet arrives on the observed endpoint after every
    /// transfer to the device.
    fn bus(extra: bool) -> FakeUsb {
        let image = fs::read(conformance(TP_RADIO)).unwrap();
        let s = protocol().usb().unwrap().clone();
        let fake = FakeUsb::new();
        fake.plug(s.device.vendor_id, s.device.product_id, 64);
        if extra {
            let mut n = 0u8;
            fake.respond_on(s.observed_endpoint_in.unwrap(), move |_| {
                n += 1;
                vec![InStep::Packet(vec![0xEE, n])]
            });
        }
        let mut radio = FakeRadio::new(image, Who::Normal);
        fake.respond_with_steps(move |out| match radio.handle(out) {
            Reply::Packet(p) => vec![InStep::Packet(p)],
            Reply::Silence => vec![],
            Reply::Gone => vec![InStep::Disconnect],
        });
        fake
    }

    fn run(fake: &FakeUsb, args: &[&str]) -> Out {
        run_as(&crate::common::PRODUCT, fake, args, SecretIo::none())
    }

    fn run_as(product: &Product, fake: &FakeUsb, args: &[&str], secrets: SecretIo) -> Out {
        let rig = Rig::none();
        let mut io = rig.io();
        io.secrets = secrets;
        let fake = fake.clone();
        io.packet = Some(Box::new(move |settings| {
            Box::new(fake.opener(settings.clone(), Box::new(Idle))) as Box<dyn PacketOpener>
        }));
        let mut full = vec!["toykit".to_owned()];
        full.extend(args.iter().map(|s| (*s).to_owned()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = rigpack_cli::run_with(product, &full, &mut io, &mut out, &mut err);
        Out {
            code,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
        }
    }

    fn read_capture(fake: &FakeUsb, name: &str) -> String {
        let d = Dir::new(name);
        fs::create_dir(d.0.join("bk")).unwrap();
        let o = run(
            fake,
            &[
                "read",
                "--radio",
                "toypacket",
                "--model",
                &tp_model(),
                "-o",
                &d.path("img"),
                "--backup-dir",
                &d.path("bk"),
                "--capture",
                &d.path("cap.txt"),
            ],
        );
        assert_eq!(o.code, 0, "{}", o.err);
        String::from_utf8(d.get("cap.txt")).unwrap()
    }

    #[test]
    fn the_capture_holds_the_observed_packets_and_replays_without_them() {
        let plain = read_capture(&bus(false), "obs-plain");
        let extra = read_capture(&bus(true), "obs-extra");
        assert!(!plain.contains("observe"), "no observed endpoint, no line");
        let observed: Vec<&str> = extra.lines().filter(|l| l.contains(" observe ")).collect();
        assert!(!observed.is_empty());
        for (i, l) in observed.iter().enumerate() {
            let words: Vec<&str> = l.split(' ').collect();
            assert_eq!(words[1], "observe", "{l}");
            assert_eq!(words[2], "0x83", "{l}");
            assert_eq!(words[3], format!("ee{:02x}", i + 1), "{l}");
        }
        let without: String = extra
            .lines()
            .filter(|l| !l.contains(" observe "))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(without, plain, "the same session, line for line");
        // `capture decode` lists the same host frames
        let d = Dir::new("obs-decode");
        fs::write(d.path("plain.txt"), plain).unwrap();
        fs::write(d.path("extra.txt"), extra).unwrap();
        let decode = |f: &str| {
            let o = cli(&["capture", "decode", "--radio", "toypacket", &d.path(f)]);
            assert_eq!(o.code, 0, "{}", o.err);
            o.out
        };
        assert_eq!(decode("plain.txt"), decode("extra.txt"));
    }

    #[test]
    fn a_radio_report_lists_the_observed_packets_by_length_without_bytes() {
        let d = Dir::new("obs-report");
        fs::create_dir(d.0.join("bk")).unwrap();
        let o = run(
            &bus(true),
            &[
                "report",
                "--radio",
                "toypacket",
                "--model",
                &tp_model(),
                "-o",
                &d.path("r.json"),
                "--backup-dir",
                &d.path("bk"),
            ],
        );
        let r = load(&d, "r.json");
        schema(&r, "observed");
        let observed: Vec<&Value> = r["unexplained_frames"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["reason"] == "observed_endpoint")
            .collect();
        assert!(!observed.is_empty(), "{o:?}", o = o.err);
        for f in &observed {
            assert_eq!(f["length"], 2);
            assert_eq!(f["side"], "radio");
            assert_eq!(f.as_object().unwrap().len(), 4);
        }
        let n = r["exchange"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["direction"] == "observe")
            .count();
        assert_eq!(n, observed.len());
        assert!(!String::from_utf8(d.get("r.json")).unwrap().contains("ee01"));
    }

    /// The secret of the recorded session of the locked toy radio, and its bytes in hex.
    const SECRET: &str = "ok";
    const SECRET_HEX: &str = "6f6b";

    /// The identity of the locked toy radio, which takes the unlock frame.
    fn locked(model: &str) -> Option<rigpack_proto::Identity> {
        (model == "TP1A").then(|| rigpack_proto::Identity {
            model: model.into(),
            firmware: "LK-1.0".into(),
            size: 172,
        })
    }

    static LOCKED_RADIOS: [RadioEntry; 1] =
        [RadioEntry::of::<rigpack_pack_toypacket::TpGate>(locked)];
    static LOCKED: Product = Product {
        radios: &LOCKED_RADIOS,
        ..crate::common::PRODUCT
    };

    /// The locked toy radio on the fake bus, which plays the recorded session `unlock_accepted` and echoes every
    /// packet it gets on the observed endpoint; and the packets it got.
    fn locked_bus() -> (FakeUsb, std::rc::Rc<std::cell::RefCell<Vec<Vec<u8>>>>) {
        let file = conformance("toypacket/unlock/unlock_accepted/01-read.json");
        let doc: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        let bytes = |v: &Value| -> Vec<u8> {
            let h = v.as_str().unwrap();
            (0..h.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
                .collect()
        };
        let play: Vec<(Vec<u8>, Vec<u8>)> = doc["events"]
            .as_array()
            .unwrap()
            .chunks(2)
            .map(|e| (bytes(&e[0]["send"]), bytes(&e[1]["recv"])))
            .collect();
        let s = protocol().usb().unwrap().clone();
        let fake = FakeUsb::new();
        fake.plug(s.device.vendor_id, s.device.product_id, 64);
        fake.respond_on(s.observed_endpoint_in.unwrap(), |out| {
            vec![InStep::Packet(out.to_vec())]
        });
        let got = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = got.clone();
        fake.respond_with_steps(move |out| {
            let mut seen = seen.borrow_mut();
            let answer = play.get(seen.len()).filter(|(send, _)| send == out);
            seen.push(out.to_vec());
            answer.map_or_else(Vec::new, |(_, a)| vec![InStep::Packet(a.clone())])
        });
        (fake, got)
    }

    fn from_env() -> SecretIo {
        SecretIo {
            env: Box::new(|_| Ok(SECRET.to_owned())),
            ..SecretIo::none()
        }
    }

    #[test]
    fn a_run_secret_that_is_sent_and_echoed_is_in_no_report_and_no_capture() {
        let (d, model) = (Dir::new("report-secret"), "TP1A");
        fs::create_dir(d.0.join("bk")).unwrap();
        let (out, cap, bk) = (d.path("r.json"), d.path("cap.txt"), d.path("bk"));
        for (cmd, more) in [("report", &["--json"][..]), ("read", &["--capture", &cap])] {
            let (fake, got) = locked_bus();
            let mut args = vec![cmd, "--radio", "toypacket", "--model", model];
            args.extend(["--secret-env", "S", "--backup-dir", &bk, "--force", "-o"]);
            args.push(&out);
            args.extend(more);
            let o = run_as(&LOCKED, &fake, &args, from_env());
            // the secret really went out, and the image was read
            assert_eq!(got.borrow()[0], b"\xb1ok  \xcb", "{cmd}: {}", o.err);
            for text in [&o.out, &o.err] {
                assert!(!text.contains(SECRET_HEX), "{cmd}: {text}");
            }
            if cmd == "read" {
                assert_eq!(o.code, 0, "{}", o.err);
                continue;
            }
            let r = load(&d, "r.json");
            schema(&r, "locked radio");
            assert!(r["findings"].is_array(), "{r}");
            assert_eq!(r["identity"]["firmware"], "LK-1.0");
            // the length of the echo is in the report, its bytes are not
            assert_eq!(r["unexplained_frames"][0]["length"], 6);
            assert!(!r.to_string().contains(SECRET_HEX));
        }
        let cap = String::from_utf8(d.get("cap.txt")).unwrap();
        let masked = |l: &&str| l.contains("b12a2a");
        assert_eq!(cap.lines().filter(masked).count(), 2, "{cap}");
        assert!(!cap.contains(SECRET_HEX), "{cap}");
        let times: Vec<u64> = cap
            .lines()
            .map(|l| l.split(' ').next().unwrap().parse().unwrap())
            .collect();
        assert!(times.is_sorted(), "{cap}");
    }
}
