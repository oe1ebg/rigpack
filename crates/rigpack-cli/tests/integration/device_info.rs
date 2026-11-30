//! The `device-info` subcommand over the toypacket fake radio (SPEC R13; schema 0.3.21, capability P47): private
//! entries stay out unless `--include-private`, the wire log holds placeholders at their bytes in both cases, a pack
//! without a list is refused before a port opens, and a record that holds a private entry is not readable by
//! `read-record`.

use rigpack_io::pcapng::import;
use rigpack_io::{Event, RedactionKind, Transcript};
use rigpack_pack_toypacket::driver::identity as tp_identity;
use serde_json::Value;

use crate::common::{conformance, Dir, Out, Rig};

const TP_RADIO: &str = "toypacket/proto/radio_normal.tpimg";
const SECRETS: [&str; 2] = ["SN4711", "Mx Owl"];

fn model() -> String {
    tp_identity(&std::fs::read(conformance(TP_RADIO)).unwrap())
        .unwrap()
        .model
}

fn session(n: usize) -> Transcript {
    let text = std::fs::read(conformance(&format!(
        "toypacket/device_info/ok/{n:02}-record.json"
    )))
    .unwrap();
    Transcript::from_json(&serde_json::from_slice(&text).unwrap()).unwrap()
}

fn rig() -> Rig {
    Rig::new(vec![], vec![session(1), session(2), session(3)])
}

fn expected() -> Value {
    serde_json::from_slice(
        &std::fs::read(conformance("toypacket/device_info/ok/expected.json")).unwrap(),
    )
    .unwrap()
}

fn json_of(o: &Out) -> Value {
    let lines = o.json_lines();
    assert_eq!(lines.len(), 1, "{}", o.out);
    lines.into_iter().next().unwrap()
}

fn nothing_private(o: &Out) {
    for s in SECRETS {
        assert!(!o.out.contains(s) && !o.err.contains(s), "{s} shown");
    }
}

#[test]
fn without_the_option_the_private_entries_are_left_out_of_the_output() {
    let m = model();
    let r = rig();
    let o = r.run(&[
        "device-info",
        "--json",
        "--radio",
        "toypacket",
        "--model",
        &m,
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(json_of(&o), expected()["without_private"]);
    nothing_private(&o);
    assert_eq!(
        json_of(&o)["left_out"],
        serde_json::json!(["info.serial", "info.owner"])
    );
    assert_eq!(r.packet.borrow().attempts(), 3);
    assert!(r
        .sent()
        .iter()
        .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
    // the text form: one line per entry, the left-out names, no private value
    let o = rig().run(&["device-info", "--radio", "toypacket", "--model", &m]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.out.lines().filter(|l| l.contains('[')).count(), 5);
    assert!(o.out.contains("info.serial") && o.out.contains("left out"));
    nothing_private(&o);
}

#[test]
fn with_the_option_every_entry_is_shown_and_the_private_ones_are_marked() {
    let m = model();
    let o = rig().run(&[
        "device-info",
        "--json",
        "--include-private",
        "--radio",
        "toypacket",
        "--model",
        &m,
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let j = json_of(&o);
    assert_eq!(j, expected()["with_private"]);
    let private: Vec<_> = j["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["private"] == true)
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(private, ["info.serial", "info.owner"]);
    let o = rig().run(&[
        "device-info",
        "--include-private",
        "--radio",
        "toypacket",
        "--model",
        &m,
    ]);
    assert!(
        o.out.contains("(private)") && o.out.contains("SN4711"),
        "{}",
        o.out
    );
}

#[test]
fn the_wire_log_holds_placeholder_bytes_at_the_private_spans_in_both_cases() {
    let m = model();
    let d = Dir::new("device-info-wire");
    for (i, extra) in [vec![], vec!["--include-private"]].into_iter().enumerate() {
        let log = d.path(&format!("run{i}.pcapng"));
        let mut args = vec![
            "device-info",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            &m,
        ];
        args.extend(extra);
        args.extend(["--wire-log", &log]);
        let o = rig().run(&args);
        assert_eq!(o.code, 0, "{}", o.err);
        let bytes = d.get(&format!("run{i}.pcapng"));
        let t = import(&bytes).unwrap().transcript;
        let privates: Vec<_> = t
            .redactions
            .iter()
            .filter(|r| r.kind == RedactionKind::Private)
            .collect();
        assert_eq!(privates.len(), 2, "run {i}");
        for r in &privates {
            let Some(Event::Recv { bytes, .. }) = t.events.get(r.event) else {
                panic!("not a received frame");
            };
            assert!(bytes[r.offset..r.offset + r.size]
                .iter()
                .all(|b| *b == 0x2a));
        }
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        assert!(
            !hex.contains("534e34373131"),
            "run {i}: the serial is in the log"
        );
    }
}

#[test]
fn a_pack_without_a_list_is_refused_before_any_port_opens() {
    let r = Rig::none();
    let o = r.run(&[
        "device-info",
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
        "--port",
        "p",
    ]);
    assert_eq!(o.code, 4, "{}", o.err);
    assert!(o.err.contains("no device-info"), "{}", o.err);
    assert_eq!(r.opens(), 0);
    assert!(r.asked.borrow().is_empty());
}

#[test]
fn read_record_refuses_a_record_that_holds_a_private_entry_and_opens_nothing() {
    let m = model();
    let r = rig();
    for (id, sub) in [("1", "4"), ("2", "5")] {
        let o = r.run(&[
            "read-record",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            &m,
            "--id",
            id,
            "--sub",
            sub,
        ]);
        assert_eq!(o.code, 4, "{}", o.err);
        assert!(o.out.is_empty(), "{}", o.out);
        assert!(o.err.contains("device-info"), "{}", o.err);
        assert_eq!(r.opens(), 0);
    }
    // a record without a private entry is read as before
    let r = Rig::new(vec![], vec![session(3)]);
    let o = r.run(&[
        "read-record",
        "--json",
        "--radio",
        "toypacket",
        "--model",
        &m,
        "--id",
        "3",
        "--sub",
        "6",
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(r.opens(), 1);
}
