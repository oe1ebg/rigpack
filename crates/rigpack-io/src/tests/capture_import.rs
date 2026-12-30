//! Unit tests of the foreign capture import: both formats, reassembly, pairing, the missing answer, the unexplained
//! frames, the image rebuild and the compare. All data is built here; no file is read except the module's own source
//! for the offline guard.

use std::fs;
use std::path::Path;

use rigpack_pack_toyclone::driver::expected_identity;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::checksum;
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, GatePack, Identity, Machine, Outcome, ProtoError,
    Refinement, Resolver, Session,
};
use rigpack_spec::Region;
use serde_json::json;

use crate::capture_import::{
    import_text, parse_foreign, parse_foreign_with, parse_wire_log, wire_tokens, CaptureFormat,
    Side, Verdict, WireTokens,
};

const IDENT_REQ: &[u8] = b"TC?\r\n";
const IDENT_ANS: &[u8] = b"TCOK TC1A\r\n";
const SIZE: usize = 1734;

fn seal(mut b: Vec<u8>) -> Vec<u8> {
    b.push(checksum(&b));
    b
}

fn head(kind: u8, addr: usize, n: usize) -> Vec<u8> {
    vec![
        kind,
        (addr >> 8) as u8,
        (addr & 0xff) as u8,
        (n >> 8) as u8,
        (n & 0xff) as u8,
    ]
}

fn image() -> Vec<u8> {
    (0..SIZE).map(|i| (i * 7 + 3) as u8).collect()
}

fn blocks() -> Vec<(usize, usize)> {
    (0..SIZE)
        .step_by(256)
        .map(|a| (a, 256.min(SIZE - a)))
        .collect()
}

fn read_req(a: usize, n: usize) -> Vec<u8> {
    seal(head(0x52, a, n))
}

fn read_ans(a: usize, data: &[u8]) -> Vec<u8> {
    let mut b = head(0x41, a, data.len());
    b.extend_from_slice(data);
    seal(b)
}

fn identity() -> Identity {
    expected_identity("TC1A").unwrap()
}

/// `(side, bytes)` of a full read; answers are cut into `chunk`-byte pieces.
fn session(chunk: usize) -> Vec<(Side, Vec<u8>)> {
    let img = image();
    let mut out = vec![(Side::Host, IDENT_REQ.to_vec())];
    out.extend(IDENT_ANS.chunks(chunk).map(|p| (Side::Radio, p.to_vec())));
    for (a, n) in blocks() {
        out.push((Side::Host, read_req(a, n)));
        for part in read_ans(a, &img[a..a + n]).chunks(chunk) {
            out.push((Side::Radio, part.to_vec()));
        }
    }
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn wire(events: &[(Side, Vec<u8>)]) -> String {
    let t = wire_tokens().unwrap();
    let mut text = String::from("# made-up log\n");
    for (i, (side, bytes)) in events.iter().enumerate() {
        let token = if *side == Side::Host {
            &t.host
        } else {
            &t.radio
        };
        text.push_str(&format!("{} {token} {}\n", 10 + i * 5, hex(bytes)));
    }
    text
}

fn usb_bulk(events: &[(Side, Vec<u8>)]) -> String {
    let records: Vec<_> = events
        .iter()
        .enumerate()
        .map(|(i, (side, bytes))| {
            json!({"time": 10 + i * 5, "kind": "bulk",
                   "direction": if *side == Side::Host { "out" } else { "in" },
                   "endpoint": 2, "data": hex(bytes)})
        })
        .collect();
    json!({"schema_version": "1.0.0", "format": "usb_monitor", "records": records}).to_string()
}

#[test]
fn a_usb_capture_keeps_controls_apart_and_drops_zero_length_records() {
    let doc = json!({"schema_version": "1.0.0", "format": "usb_monitor", "records": [
        {"time": 1, "kind": "control", "direction": "out", "endpoint": 0, "data": "",
         "setup": {"request_type": 64, "request": 1, "value": 3, "index": 0, "length": 0}},
        {"time": 2, "kind": "bulk", "direction": "out", "endpoint": 2, "data": "0102"},
        {"time": 3, "kind": "bulk", "direction": "in", "endpoint": 1, "data": ""},
        {"time": 4, "kind": "bulk", "direction": "in", "endpoint": 1, "data": "0a"},
        {"time": 5, "kind": "control", "direction": "in", "endpoint": 0, "data": "ff",
         "setup": {"request_type": 192, "request": 2, "value": 0, "index": 1, "length": 1}},
        {"time": 6, "kind": "bulk", "direction": "in", "endpoint": 1, "data": ""}
    ]});
    let c = parse_foreign(&doc.to_string()).unwrap().unwrap();
    assert_eq!(c.format, CaptureFormat::UsbMonitor);
    assert_eq!(c.chunks.len(), 2);
    assert_eq!(c.chunks[0].side, Side::Host);
    assert_eq!(c.chunks[0].bytes, [1, 2]);
    assert_eq!(c.chunks[1].side, Side::Radio);
    assert_eq!(c.dropped_zero_length, 2);
    assert_eq!(c.controls.len(), 2);
    assert!(c.controls[0].out && !c.controls[1].out);
    assert_eq!(c.controls[1].data, [0xff]);
    assert_eq!((c.controls[1].request, c.controls[1].index), (2, 1));
}

#[test]
fn an_invalid_usb_capture_is_refused_naming_the_record() {
    let no_records = json!({"schema_version": "1.0.0", "format": "usb_monitor"}).to_string();
    assert!(parse_foreign(&no_records)
        .unwrap_err()
        .to_string()
        .contains("records"));
    let no_setup = json!({"schema_version": "1.0.0", "format": "usb_monitor", "records": [
        {"time": 1, "kind": "bulk", "direction": "out", "endpoint": 2, "data": "01"},
        {"time": 2, "kind": "control", "direction": "out", "endpoint": 0, "data": ""}
    ]})
    .to_string();
    let e = parse_foreign(&no_setup).unwrap_err().to_string();
    assert!(e.contains("record 1") && e.contains("setup"), "{e}");
    let bad_hex = json!({"schema_version": "1.0.0", "format": "usb_monitor", "records": [
        {"time": 1, "kind": "bulk", "direction": "out", "endpoint": 2, "data": "0g"}
    ]})
    .to_string();
    assert!(parse_foreign(&bad_hex)
        .unwrap_err()
        .to_string()
        .contains("record 0"));
    let no_version = json!({"format": "usb_monitor", "records": []}).to_string();
    assert!(parse_foreign(&no_version).is_err());
}

#[test]
fn a_wire_log_gives_one_chunk_per_event_line() {
    let t = wire_tokens().unwrap();
    let text = format!(
        "{c} comment\n\n10 {h} 0102 03\n  \n20 {r} aabb\n{c} again\n30 {r} cc dd ee\n",
        c = t.comment,
        h = t.host,
        r = t.radio
    );
    let cap = parse_foreign(&text).unwrap().unwrap();
    assert_eq!(cap.format, CaptureFormat::TextLog);
    assert!(cap.controls.is_empty());
    let got: Vec<_> = cap
        .chunks
        .iter()
        .map(|c| (c.time, c.side, c.bytes.clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (10, Side::Host, vec![1, 2, 3]),
            (20, Side::Radio, vec![0xaa, 0xbb]),
            (30, Side::Radio, vec![0xcc, 0xdd, 0xee]),
        ]
    );
}

#[test]
fn a_bad_wire_log_line_is_refused_naming_the_line() {
    let t = wire_tokens().unwrap();
    let h = &t.host;
    for (text, line) in [
        (format!("1 {h} 01\nxx {h} 02\n"), "line 2"),
        (format!("1 {h} 01\n\n2 ?? 02\n"), "line 3"),
        (format!("1 {h} 012\n"), "line 1"),
        (format!("1 {h} 01\n2 {h} zz\n"), "line 2"),
        (format!("1 {h} 01\n2 {h}\n"), "line 2"),
    ] {
        let e = parse_wire_log(&text, &t).unwrap_err().to_string();
        assert!(e.contains(line), "{text:?}: {e}");
    }
}

#[test]
fn text_that_is_no_foreign_capture_is_not_one() {
    assert!(parse_foreign("0 send 0102\n5 recv 03\n").unwrap().is_none());
    assert!(parse_foreign("not a capture").unwrap().is_none());
    assert!(parse_foreign("").unwrap().is_none());
    assert!(parse_foreign(r#"{"events": []}"#).unwrap().is_none());
    assert!(parse_foreign("{broken").unwrap().is_none());
}

#[test]
fn the_wire_log_tokens_come_from_the_schema() {
    let t = wire_tokens().unwrap();
    assert_ne!(t.host, t.radio);
    let text = format!("# note\n1 {} 01\n2 {} 02\n", t.host, t.radio);
    assert!(parse_foreign(&text).unwrap().is_some());
    // another set of tokens changes what the parser accepts
    let other = WireTokens {
        host: "H".into(),
        radio: "R".into(),
        comment: "//".into(),
    };
    assert!(parse_foreign_with(&text, &other).unwrap().is_none());
    let mine = "// note\n1 H 01\n2 R 02\n";
    let c = parse_foreign_with(mine, &other).unwrap().unwrap();
    assert_eq!(c.chunks.len(), 2);
    assert!(parse_foreign(mine).unwrap().is_none());
}

#[test]
fn a_full_read_rebuilds_the_image_and_every_planned_frame_is_equal() {
    for text in [wire(&session(1)), usb_bulk(&session(100))] {
        let r = import_text::<TcGate>(&text, &identity()).unwrap();
        assert_eq!(r.pairs.len(), 1 + blocks().len());
        assert!(r.pairs.iter().all(|p| p.answer.is_some()));
        assert!(r.missing_answers.is_empty());
        assert!(r.unexplained.is_empty(), "{:?}", r.unexplained);
        let img = r.image.as_ref().expect("an image");
        assert_eq!(img.bytes, image());
        assert_eq!(
            img.sha256,
            rigpack_codec::format::walker::sha256_hex(&image())
        );
        assert!(r.image_failure.is_none());
        assert!(r.rows.iter().all(|x| x.verdict == Verdict::Equal));
        assert_eq!(r.summary.planned, r.summary.captured);
        assert_eq!(r.summary.planned, r.pairs.len());
        assert_eq!(r.summary.first_non_equal, None);
        assert!(r.summary.plan_complete);
    }
}

#[test]
fn an_answer_split_to_single_bytes_is_one_frame_naming_every_chunk() {
    let r = import_text::<TcGate>(&wire(&session(1)), &identity()).unwrap();
    let ident = &r.pairs[0];
    let answer = ident.answer.as_ref().unwrap();
    assert_eq!(answer.bytes, IDENT_ANS);
    assert_eq!(answer.chunks.len(), IDENT_ANS.len());
    assert_eq!(ident.request.chunks, vec![0]);
    assert_eq!(answer.chunks, (1..=IDENT_ANS.len()).collect::<Vec<_>>());
    // the time of an answer is the time of the chunk that completes it
    assert_eq!(answer.time, 10 + IDENT_ANS.len() as u64 * 5);
}

#[test]
fn a_request_split_over_two_host_chunks_is_the_planned_frame() {
    let mut ev = session(256);
    let req = ev[2].1.clone();
    ev[2] = (Side::Host, req[..2].to_vec());
    ev.insert(3, (Side::Host, req[2..].to_vec()));
    let r = import_text::<TcGate>(&usb_bulk(&ev), &identity()).unwrap();
    assert_eq!(r.pairs[1].request.bytes, req);
    assert_eq!(r.pairs[1].request.chunks, vec![2, 3]);
    assert!(r.unexplained.is_empty());
    assert_eq!(r.image.as_ref().unwrap().bytes, image());
}

/// A pack whose read machine plans two frames at once, to show that one host chunk with both is cut in two.
struct Pipelined;

impl GatePack for Pipelined {
    const ID: &'static str = TcGate::ID;
    const PROTOCOL: &'static str = TcGate::PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
}

struct TwoAtOnce(u8);

impl Machine for TwoAtOnce {
    fn start(&mut self, _: u64) -> Vec<Action> {
        vec![
            Action::Send(b"AAAA".to_vec()),
            Action::Send(b"BBBB".to_vec()),
            Action::Wait(100),
        ]
    }
    fn feed(&mut self, _: &[u8], _: u64) -> Vec<Action> {
        self.0 += 1;
        vec![Action::Done(Outcome::Image(vec![self.0]))]
    }
    fn tick(&mut self, _: u64) -> Vec<Action> {
        Vec::new()
    }
    fn disconnected(&mut self) -> Vec<Action> {
        Vec::new()
    }
}

impl DriverPack for Pipelined {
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
    fn read_machine(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        Ok(Box::new(TwoAtOnce(0)))
    }
    fn write_machine(i: &Identity, image: ApprovedImage) -> Result<Box<dyn Machine>, ProtoError> {
        TcGate::write_machine(i, image)
    }
    fn session(i: &Identity) -> Session<'_> {
        TcGate::session(i)
    }
    fn regions(i: &Identity) -> &'static [Region] {
        TcGate::regions(i)
    }
}

#[test]
fn two_planned_requests_in_one_host_chunk_are_two_frames() {
    let text = wire(&[(Side::Host, b"AAAABBBB".to_vec())]);
    let r = import_text::<Pipelined>(&text, &identity()).unwrap();
    assert_eq!(r.pairs.len(), 2);
    assert_eq!(r.pairs[0].request.bytes, b"AAAA");
    assert_eq!(r.pairs[1].request.bytes, b"BBBB");
    assert_eq!(r.pairs[1].request.chunks, vec![0]);
    assert!(r.unexplained.is_empty());
    assert!(r.rows.iter().all(|x| x.verdict == Verdict::Equal));
}

#[test]
fn radio_bytes_the_framer_does_not_complete_form_no_answer() {
    let mut ev = session(256);
    ev.truncate(4); // ident, its answer, block 0 request, ...
    let ans = read_ans(0, &image()[..256]);
    ev[3] = (Side::Radio, ans[..40].to_vec());
    let r = import_text::<TcGate>(&wire(&ev), &identity()).unwrap();
    assert_eq!(r.pairs[1].answer, None);
    assert_eq!(r.missing_answers.len(), 1);
    assert_eq!(r.missing_answers[0].index, 1);
    assert!(r.image.is_none());
    assert_eq!(r.image_failure.as_deref(), Some("short-answer"));
    assert!(!r.summary.plan_complete);
}

#[test]
fn a_capture_that_ends_after_a_request_names_the_missing_answer() {
    let mut ev = session(100);
    let last_request = ev.iter().rposition(|(s, _)| *s == Side::Host).unwrap();
    ev.truncate(last_request + 1);
    let r = import_text::<TcGate>(&wire(&ev), &identity()).unwrap();
    let n = blocks().len();
    assert_eq!(r.pairs.len(), 1 + n);
    assert_eq!(r.missing_answers.len(), 1);
    assert_eq!(r.missing_answers[0].index, n);
    assert!(r.pairs[..n].iter().all(|p| p.answer.is_some()));
    assert!(r.image.is_none());
    assert_eq!(r.image_failure.as_deref(), Some("timeout"));
    assert!(r.rows.iter().all(|x| x.verdict == Verdict::Equal));
    assert!(!r.summary.plan_complete);
    assert_eq!(r.summary.planned, 1 + n);
}

#[test]
fn an_unplanned_request_and_its_answer_are_unexplained_and_the_plan_goes_on() {
    let mut ev = session(1000);
    ev.insert(4, (Side::Host, b"TCXYZ\r\n".to_vec()));
    ev.insert(5, (Side::Radio, b"TCNO\r\n".to_vec()));
    let r = import_text::<TcGate>(&wire(&ev), &identity()).unwrap();
    assert_eq!(r.unexplained.len(), 2);
    assert_eq!(r.unexplained[0].side, Side::Host);
    assert_eq!(r.unexplained[0].reason, "not_planned");
    assert_eq!(r.unexplained[0].frame.bytes, b"TCXYZ\r\n");
    assert_eq!(r.unexplained[0].frame.time, 10 + 4 * 5);
    assert_eq!(r.unexplained[1].side, Side::Radio);
    assert_eq!(r.unexplained[1].reason, "not_planned");
    assert_eq!(r.unexplained[1].frame.bytes, b"TCNO\r\n");
    assert_eq!(r.pairs.len(), blocks().len() + 2);
    assert_eq!(r.pairs[2].step, None);
    assert_eq!(r.pairs[2].answer.as_ref().unwrap().bytes, b"TCNO\r\n");
    assert!(r.missing_answers.is_empty());
    assert!(r.rows.iter().all(|x| x.verdict == Verdict::Equal));
    assert_eq!(r.summary.captured, r.summary.planned + 1);
    assert_eq!(r.image.as_ref().unwrap().bytes, image());
}

#[test]
fn trailing_radio_bytes_after_a_complete_answer_are_unexplained() {
    let mut ev = session(256);
    ev[1].1.extend_from_slice(b"junk");
    let r = import_text::<TcGate>(&wire(&ev), &identity()).unwrap();
    assert_eq!(r.unexplained.len(), 1);
    assert_eq!(r.unexplained[0].reason, "extra_answer_bytes");
    assert_eq!(r.unexplained[0].side, Side::Radio);
    assert_eq!(r.unexplained[0].frame.bytes, b"junk");
    assert_eq!(r.pairs[0].answer.as_ref().unwrap().bytes, IDENT_ANS);
    assert!(r.image.is_some());
}

#[test]
fn a_first_request_that_differs_is_a_difference_at_row_zero() {
    let mut ev = session(256);
    ev[0] = (Side::Host, b"TC!\r\n".to_vec());
    let r = import_text::<TcGate>(&wire(&ev[..2]), &identity()).unwrap();
    assert_eq!(r.rows[0].verdict, Verdict::Differs);
    assert_eq!(r.rows[0].captured.as_deref(), Some(&b"TC!\r\n"[..]));
    assert_eq!(r.summary.first_non_equal, Some(0));
    assert!(r.image.is_none());
    assert_eq!(r.image_failure.as_deref(), Some("capture_ended"));
    // nothing was sent at all: the planned frame is missing
    let r = import_text::<TcGate>(&wire(&[(Side::Radio, vec![1])]), &identity()).unwrap();
    assert_eq!(r.rows[0].verdict, Verdict::Missing);
    assert_eq!(r.summary.first_non_equal, Some(0));
    assert_eq!(r.unexplained.len(), 1);
    assert_eq!(r.unexplained[0].reason, "extra_answer_bytes");
}

#[test]
fn requests_after_the_plan_ended_are_extra_rows() {
    let mut ev = session(256);
    ev.push((Side::Host, b"TCEXTRA\r\n".to_vec()));
    let r = import_text::<TcGate>(&wire(&ev), &identity()).unwrap();
    let last = r.rows.last().unwrap();
    assert_eq!(last.verdict, Verdict::Extra);
    assert_eq!(last.planned, None);
    assert_eq!(last.captured.as_deref(), Some(&b"TCEXTRA\r\n"[..]));
    assert_eq!(r.summary.first_non_equal, Some(r.rows.len() - 1));
    assert!(r.image.is_some());
}

#[test]
fn another_layout_shows_a_differing_compare_and_no_image() {
    // the capture of one radio replayed with the identity of a radio of another pack
    let other = rigpack_pack_toypacket::driver::expected_identity("TP1A").unwrap();
    let r = import_text::<rigpack_pack_toypacket::TpGate>(&wire(&session(256)), &other).unwrap();
    assert!(r.image.is_none());
    assert!(r.rows.iter().any(|x| x.verdict != Verdict::Equal));
    assert_eq!(r.summary.first_non_equal, Some(0));
}

#[test]
fn a_text_that_is_no_foreign_capture_is_refused_by_the_import() {
    let e = import_text::<TcGate>("0 send 01\n", &identity())
        .unwrap_err()
        .to_string();
    assert!(e.contains("not a foreign capture"), "{e}");
}

#[test]
fn control_requests_do_not_become_chunks_in_the_report() {
    let mut records = vec![json!({
        "time": 1, "kind": "control", "direction": "out", "endpoint": 0, "data": "",
        "setup": {"request_type": 64, "request": 1, "value": 3, "index": 0, "length": 0}})];
    for (i, (side, bytes)) in session(100).iter().enumerate() {
        records.push(json!({"time": 10 + i, "kind": "bulk",
            "direction": if *side == Side::Host { "out" } else { "in" },
            "endpoint": 2, "data": hex(bytes)}));
        records.push(
            json!({"time": 10 + i, "kind": "bulk", "direction": "in", "endpoint": 1, "data": ""}),
        );
    }
    let text =
        json!({"schema_version": "1.0.0", "format": "usb_monitor", "records": records}).to_string();
    let r = import_text::<TcGate>(&text, &identity()).unwrap();
    assert_eq!(r.controls.len(), 1);
    assert_eq!(r.dropped_zero_length, session(100).len());
    assert_eq!(r.host_chunks, 1 + blocks().len());
    let j = r.to_json("toyclone", &identity(), Some(&image()));
    assert_eq!(j["format"], "usb_monitor");
    assert_eq!(j["controls"].as_array().unwrap().len(), 1);
    assert_eq!(j["image"]["matches_expected"], true);
    assert_eq!(j["compare"]["summary"]["plan_complete"], true);
    let j = r.to_json("toyclone", &identity(), Some(&[0u8; 3]));
    assert_eq!(j["image"]["matches_expected"], false);
}

/// The import is an offline analysis: its source names no link to a radio, no gate entry point and no session loop.
#[test]
fn the_import_source_reaches_no_link_and_creates_no_gated_frame() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = vec![dir.join("capture_import.rs")];
    for entry in fs::read_dir(dir.join("capture_import")).unwrap() {
        sources.push(entry.unwrap().path());
    }
    assert!(sources.len() >= 2);
    let banned = [
        "Transport",
        "transport::",
        "Opener",
        "GatedFrame",
        "GatedVendorRequest",
        "Gate::",
        "Gate<",
        "run_session",
        "SessionLink",
        "StreamLink",
        "PacketLink",
        "serialport",
        "std::fs",
        "File::",
        "TcpStream",
        "pack_gate",
        "Driver::",
    ];
    for path in sources {
        let text = fs::read_to_string(&path).unwrap();
        for word in banned {
            assert!(!text.contains(word), "{} names {word}", path.display());
        }
    }
}
