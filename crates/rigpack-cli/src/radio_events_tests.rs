//! Decoded event bodies in the CLI output (ADR 0040 WP-E3, P61): a pack type that extends toypacket with a body on one
//! event, a made-up packet link that puts a longer made-up event frame in front of the first answer, and the pack's
//! own fake radio. The definitions come from the entry's pack type, never from the command line.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rigpack_io::{Clock, Control, IoError, PacketOpener, PacketTransport};
use rigpack_pack_toypacket::fake_radio::{FakeRadio, Reply, Who};
use rigpack_proto::{DriverPack, EventDef, GatedFrame, Millis, Protocol};
use serde_json::{json, Value};

use rigpack_codec::Kit;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::TOYPACKET;

use crate::{Product, RadioEntry};

static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

/// A radio side with a port list and no transport.
fn dead_io(ports: Result<Vec<Value>, String>) -> crate::RadioIo {
    struct Never;
    impl Clock for Never {
        fn sleep(&mut self, _ms: u64) {}
    }
    crate::RadioIo {
        list_ports: Box::new(move || ports.clone()),
        stream: Box::new(|_, _, _| panic!("a unit test opens no serial line")),
        packet: None,
        clock: Box::new(Never),
        progress_out: None,
        progress_terminal: false,
        data_base: Box::new(|| Err("no data folder in this test".to_owned())),
        sources: Box::new(|h, a| rigpack_io::sources::fixed().with_host(h, a)),
        interrupt: None,
        secrets: crate::SecretIo::none(),
    }
}

/// The events of toypacket with a made-up body on `link_alert`: a `tp.list` record after the command word.
fn declared() -> Vec<EventDef> {
    let spec = rigpack_pack_toypacket::tp_spec();
    let mut v = spec.dictionary("protocol.json").unwrap().clone();
    v["schema_version"] = json!("0.3.33");
    let alert = v["events"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["id"] == "link_alert")
        .unwrap();
    alert["body"] = json!({"record": "tp.list", "offset": 5, "bit_order": "msb0"});
    Protocol::from_value_in(&v, spec).unwrap().events().to_vec()
}

fn alert_frame(payload_len: usize, status: u8) -> Vec<u8> {
    let mut payload = vec![0u8; payload_len];
    payload[0] = 0x7f;
    payload[1] = 0x01;
    if let Some(b) = payload.get_mut(2 + 20) {
        *b = status;
    }
    rigpack_pack_toypacket::proto::packet(&payload)
}

#[derive(Clone)]
struct Bench {
    radio: Rc<RefCell<FakeRadio>>,
    now: Rc<Cell<Millis>>,
    event: Vec<u8>,
    delivered: Rc<Cell<bool>>,
}

impl Bench {
    fn new(event: Vec<u8>) -> Bench {
        let image = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../conformance/toypacket/proto/radio_edit.tpimg"),
        )
        .unwrap();
        Bench {
            radio: Rc::new(RefCell::new(FakeRadio::new(image, Who::Normal))),
            now: Rc::default(),
            event,
            delivered: Rc::default(),
        }
    }
}

impl Clock for Bench {
    fn sleep(&mut self, ms: Millis) {
        self.now.set(self.now.get() + ms);
    }
}

struct Link {
    bench: Bench,
    pending: Option<Vec<u8>>,
}

impl PacketOpener for Bench {
    fn open(&mut self) -> rigpack_io::Result<Box<dyn PacketTransport>> {
        Ok(Box::new(Link {
            bench: self.clone(),
            pending: None,
        }))
    }
}

impl PacketTransport for Link {
    fn send(&mut self, frame: GatedFrame) -> rigpack_io::Result<()> {
        let b = self.bench.clone();
        let bytes = frame.into_send();
        self.pending = match b.radio.borrow_mut().handle(&bytes) {
            Reply::Packet(p) if !b.delivered.replace(true) => Some([b.event.clone(), p].concat()),
            Reply::Packet(p) => Some(p),
            Reply::Silence | Reply::Gone => None,
        };
        Ok(())
    }

    fn recv(&mut self, timeout: Millis, _max_len: usize) -> rigpack_io::Result<Vec<u8>> {
        let b = &self.bench;
        match self.pending.take() {
            Some(bytes) => {
                b.now.set(b.now.get() + 3);
                Ok(bytes)
            }
            None => {
                b.now.set(b.now.get() + timeout);
                Err(IoError::Timeout)
            }
        }
    }

    fn now(&self) -> Millis {
        self.bench.now.get()
    }

    fn apply(&mut self, _control: Control) -> rigpack_io::Result<()> {
        Ok(())
    }

    fn reset(&mut self) -> rigpack_io::Result<()> {
        Ok(())
    }
}

fn entry(with_body: bool) -> RadioEntry {
    let e = RadioEntry::of::<rigpack_pack_toypacket::gate::TpGate>(
        rigpack_pack_toypacket::driver::expected_identity,
    );
    if with_body {
        e.with_event_defs(declared)
    } else {
        e
    }
}

/// `(exit code, stdout, stderr)` of an identify or a read of the toypacket radio of a product.
fn run(with_body: bool, event: Vec<u8>, json: bool, command: &str) -> (u8, String, String) {
    let radios: &'static [RadioEntry] = Box::leak(Box::new([entry(with_body)]));
    let product = Product {
        name: "evkit",
        version: "0",
        about: "A product with a toypacket radio",
        kit: &KIT,
        extensions: &[],
        radios,
    };
    let dir = std::env::temp_dir().join(format!(
        "rigpack-cli-{}-events-{with_body}-{json}-{command}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bench = Bench::new(event);
    let mut io = dead_io(Ok(vec![]));
    io.clock = Box::new(bench.clone());
    let opener = bench.clone();
    io.packet = Some(Box::new(move |_| Box::new(opener.clone())));
    let folder = dir.to_str().unwrap().to_owned();
    let image = dir.join("img").to_str().unwrap().to_owned();
    let mut args: Vec<String> = vec!["evkit".to_owned()];
    if json {
        args.push("--json".to_owned());
    }
    args.push(command.to_owned());
    args.extend(["--radio".to_owned(), "toypacket".to_owned()]);
    if command == "read" {
        args.extend(
            ["--model", "TP1A", "-o", &image, "--backup-dir", &folder]
                .iter()
                .map(|s| (*s).to_owned()),
        );
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::run_with(&product, &args, &mut io, &mut out, &mut err);
    std::fs::remove_dir_all(&dir).unwrap();
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn json_of(out: &str) -> Value {
    serde_json::from_str(out.lines().next().unwrap()).unwrap()
}

#[test]
fn a_read_report_json_carries_the_decoded_entries_of_the_pack_type() {
    for command in ["read", "identify"] {
        let (code, out, err) = run(true, alert_frame(23, 0x02), true, command);
        assert_eq!(code, 0, "{command}: {err}");
        let v = json_of(&out);
        let decoded = v["events"][0]["decoded"].as_array().unwrap();
        let in_use = decoded
            .iter()
            .find(|d| d["field"] == "tp.list.in_use")
            .unwrap();
        assert_eq!(
            (&in_use["bits"], &in_use["value"]),
            (&json!([166]), &json!(true))
        );
        let (_, plain_out, _) = run(false, alert_frame(23, 0x02), true, command);
        let mut stripped = v.clone();
        stripped["events"][0]
            .as_object_mut()
            .unwrap()
            .remove("decoded");
        let plain = json_of(&plain_out);
        assert_eq!(stripped["events"], plain["events"], "{command}");
        assert!(plain["events"][0].get("decoded").is_none());
        assert_eq!(v["kind"], plain["kind"]);
    }
}

#[test]
fn a_text_output_appends_the_decoded_pairs_to_the_event_line_only() {
    let (code, out, err) = run(true, alert_frame(23, 0x01), false, "identify");
    assert_eq!(code, 0, "{err}");
    let (_, plain, _) = run(false, alert_frame(23, 0x01), false, "identify");
    let lines: Vec<&str> = out.lines().collect();
    let plain_lines: Vec<&str> = plain.lines().collect();
    assert_eq!(lines.len(), plain_lines.len());
    for (l, p) in lines.iter().zip(&plain_lines) {
        if p.starts_with("event: ") {
            assert!(l.starts_with(p) && l.contains("; decoded: "), "{l}");
            assert!(l.contains("tp.list.priority_is_first=true"), "{l}");
            assert!(l.contains("tp.list.in_use=false"), "{l}");
        } else {
            assert_eq!(l, p);
        }
    }
    assert!(lines.iter().any(|l| l.starts_with("event: ")));
}

#[test]
fn a_frame_too_short_prints_no_decoded_entries() {
    let (code, out, err) = run(true, alert_frame(10, 0x02), true, "identify");
    assert_eq!(code, 0, "{err}");
    assert!(json_of(&out)["events"][0].get("decoded").is_none());
}

#[test]
fn the_shipped_toypacket_and_toyclone_entries_declare_no_body() {
    assert!(entry(false).event_defs().iter().all(|e| e.body.is_none()));
    assert!(!entry(false).event_defs().is_empty());
    let clone = RadioEntry::of::<rigpack_pack_toyclone::gate::TcGate>(
        rigpack_pack_toyclone::driver::expected_identity,
    );
    assert!(clone.event_defs().is_empty());
    assert!(<rigpack_pack_toyclone::gate::TcGate as DriverPack>::event_defs().is_empty());
}

#[test]
fn no_option_supplies_event_definitions() {
    let (code, _, err) = run_with_extra("--events", "x");
    assert_ne!(code, 0, "{err}");
}

fn run_with_extra(flag: &str, value: &str) -> (u8, String, String) {
    let radios: &'static [RadioEntry] = Box::leak(Box::new([entry(false)]));
    let product = Product {
        name: "evkit",
        version: "0",
        about: "A product with a toypacket radio",
        kit: &KIT,
        extensions: &[],
        radios,
    };
    let args: Vec<String> = ["evkit", "identify", "--radio", "toypacket", flag, value]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::run_with(
        &product,
        &args,
        &mut dead_io(Ok(vec![])),
        &mut out,
        &mut err,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}
