//! Decoded event bodies in the reports of a read through the public driver (ADR 0040 WP-E3, P61; SPEC R16): the read
//! runs with the pack's own protocol and its declared event, a made-up packet link that puts a longer made-up event
//! frame in front of the first answer, and the pack's own fake radio. The body is declared in the test, on a toypacket
//! record with flag fields, and only reaches the report layer: the shipped spec and the conformance files stay as they
//! are, and the run itself does not change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde_json::{json, Value};

use rigpack_io::report::{
    event_lines, event_lines_with, exit_of_code, read_json, read_json_with, run_error_json,
    run_error_json_with,
};
use rigpack_io::{
    Clock, Control, Driver, DriverOptions, IoError, PacketOpener, PacketTransport, RadioEvent,
};
use rigpack_pack_toypacket::fake_radio::{FakeRadio, Fault, Reply, Who};
use rigpack_pack_toypacket::proto::packet;
use rigpack_pack_toypacket::{tp_spec, TpGate};
use rigpack_proto::{DriverPack, EventDef, GatedFrame, Millis, Protocol};
use rigpack_spec::schema::validate_def;

/// The pack's events with a made-up body on `link_alert`: the bytes after the command word are a `tp.list` record.
fn declared() -> Vec<EventDef> {
    let mut v = tp_spec().dictionary("protocol.json").unwrap().clone();
    v["schema_version"] = json!("1.2.0");
    let alert = v["events"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["id"] == "link_alert")
        .unwrap();
    alert["body"] = json!({"record": "tp.list", "offset": 5, "bit_order": "msb0"});
    Protocol::from_value_in(&v, tp_spec())
        .unwrap()
        .events()
        .to_vec()
}

/// A made-up `link_alert` frame of `payload_len` payload bytes: the packet envelope, the command word and the record
/// bytes, of which the status byte of the list record (record offset 20) is `status`.
fn alert_frame(payload_len: usize, status: u8) -> Vec<u8> {
    let mut payload = vec![0u8; payload_len];
    payload[0] = 0x7f;
    payload[1] = 0x01;
    if let Some(b) = payload.get_mut(2 + 20) {
        *b = status;
    }
    packet(&payload)
}

#[derive(Clone)]
struct Bench {
    radio: Rc<RefCell<FakeRadio>>,
    now: Rc<Cell<Millis>>,
    sent: Rc<RefCell<Vec<Vec<u8>>>>,
    event: Vec<u8>,
    delivered: Rc<Cell<bool>>,
}

impl Bench {
    fn new(event: Vec<u8>, fault: Option<Fault>) -> Bench {
        let radio = FakeRadio::new(tp_image(), Who::Normal);
        let radio = match fault {
            Some(f) => radio.with_fault(f),
            None => radio,
        };
        Bench {
            radio: Rc::new(RefCell::new(radio)),
            now: Rc::default(),
            sent: Rc::default(),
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
            Reply::Packet(mut p) => {
                if !b.delivered.replace(true) {
                    // the event arrives in front of the first answer
                    p = [b.event.clone(), p].concat();
                }
                Some(p)
            }
            Reply::Silence | Reply::Gone => None,
        };
        b.sent.borrow_mut().push(bytes);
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

fn tp_image() -> Vec<u8> {
    let doc = json!({
        "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": "1.01"},
        "directory": [
            {"table": "channels", "flags": 0, "record_size": 16},
            {"table": "zones", "flags": 0, "record_size": 20},
            {"table": "settings", "flags": 0, "record_size": 12}],
        "channels": [
            {"freq_khz": 446006, "name": "Home", "mode": "NFM", "power": 2, "dwell_ms": 300},
            {"freq_khz": 145500, "name": "Rel", "mode": "FM", "power": 1, "dwell_ms": 0},
            {"freq_khz": 433500, "name": "Dor1", "mode": 7, "power": 3, "dwell_ms": 5000},
            {"freq_khz": 118250, "name": "Air", "mode": "AM", "power": 0, "dwell_ms": 120}],
        "zones": [
            {"name": "Local", "members": 3, "first_channel": 0, "locked": false, "depth": 2},
            {"name": "Far", "members": 1, "first_channel": 3, "locked": true, "depth": 8}],
        "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
    });
    rigpack_pack_toypacket::image::encode(&rigpack_pack_toypacket::tp_codec(), &doc).unwrap()
}

type Run = (
    Result<rigpack_io::ReadImage, rigpack_io::DriverError>,
    Vec<RadioEvent>,
    Vec<Vec<u8>>,
);

fn read_on(b: &Bench, name: &str) -> Run {
    let dir =
        std::env::temp_dir().join(format!("rigpack-it-decoded-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = Driver::<TpGate>::new(DriverOptions {
        backup_dir: Some(dir.clone()),
        live: true,
        ..DriverOptions::default()
    });
    let id = TpGate::identity(&tp_image()).unwrap();
    let r = d.read_packets(&id, &mut b.clone(), &mut b.clone());
    let events = d.take_events();
    std::fs::remove_dir_all(dir).unwrap();
    (r, events, b.sent.borrow().clone())
}

fn valid(def: &str, v: &Value) {
    validate_def("machine_results.schema.json", def, v, def).unwrap();
}

fn without_decoded(mut v: Value) -> Value {
    for e in v["events"].as_array_mut().unwrap() {
        e.as_object_mut().unwrap().remove("decoded");
    }
    v
}

#[test]
fn a_read_report_lists_the_decoded_flags_of_a_declared_body() {
    // status 0x02: msb0 bit 166 is the in_use flag (mask 0x02), bit 167 priority_is_first (mask 0x01)
    let b = Bench::new(alert_frame(23, 0x02), None);
    let (r, events, sent) = read_on(&b, "long");
    let r = r.unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].id, "link_alert");
    let defs = declared();
    let v = read_json_with(&r, &events, &defs);
    valid("read", &v);
    let decoded = v["events"][0]["decoded"].as_array().unwrap();
    let value_of = |key: &str| {
        decoded
            .iter()
            .find(|d| d["field"] == key)
            .unwrap_or_else(|| panic!("{key}"))["value"]
            .clone()
    };
    assert_eq!(value_of("tp.list.in_use"), json!(true));
    assert_eq!(value_of("tp.list.priority_is_first"), json!(false));
    let in_use = decoded
        .iter()
        .find(|d| d["field"] == "tp.list.in_use")
        .unwrap();
    assert_eq!(in_use["bits"], json!([166]));
    // the text line gets the suffix; the report without definitions is the one of today
    let lines = event_lines_with(&events, &defs);
    assert!(lines[0].starts_with(&event_lines(&events)[0]));
    assert!(lines[0].contains("; decoded: ") && lines[0].contains("tp.list.in_use=true"));
    assert_eq!(without_decoded(v), read_json(&r, &events));
    // the run does not depend on the definitions: a second run sends the same frames
    let again = Bench::new(alert_frame(23, 0x02), None);
    let (r2, _, sent2) = read_on(&again, "long-again");
    assert_eq!(r2.unwrap().sha256, r.sha256);
    assert_eq!(sent, sent2);
}

#[test]
fn a_frame_too_short_for_the_body_is_listed_without_decoded_and_the_run_keeps_its_result() {
    let long = Bench::new(alert_frame(23, 0x02), None);
    let (want, _, _) = read_on(&long, "ref");
    let b = Bench::new(alert_frame(10, 0x02), None);
    let (r, events, _) = read_on(&b, "short");
    let r = r.unwrap();
    assert_eq!(r.sha256, want.unwrap().sha256);
    assert_eq!(events.len(), 1);
    let v = read_json_with(&r, &events, &declared());
    valid("read", &v);
    assert!(v["events"][0].get("decoded").is_none());
    assert_eq!(v, read_json(&r, &events));
}

#[test]
fn a_failed_read_keeps_its_code_and_exit_and_lists_the_decoded_event() {
    let plain = Bench::new(Vec::new(), Some(Fault::Nak(3)));
    let (p, _, _) = read_on(&plain, "nak-plain");
    let p = p.unwrap_err();
    let b = Bench::new(alert_frame(23, 0x01), Some(Fault::Nak(3)));
    let (r, events, _) = read_on(&b, "nak");
    let e = r.unwrap_err();
    assert_eq!(e.code(), p.code());
    assert_eq!(exit_of_code(e.code()), exit_of_code(p.code()));
    let v = run_error_json_with(&e, &events, &declared());
    valid("driver_error", &v);
    assert_eq!(
        v["events"][0]["decoded"][0]["field"],
        "tp.list.priority_is_first"
    );
    assert_eq!(without_decoded(v), run_error_json(&e, &events));
}

#[test]
fn the_pack_hands_out_the_events_of_its_protocol_in_order_and_the_default_hands_out_none() {
    let ids = |l: &[EventDef]| l.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
    let own = TpGate::event_defs();
    assert!(!own.is_empty());
    assert_eq!(
        ids(&own),
        ids(rigpack_pack_toypacket::proto::protocol().events())
    );
    // the shipped protocol declares no body
    assert!(own.iter().all(|e| e.body.is_none()));
    // a pack type that does not override the method hands out none
    struct Plain;
    impl rigpack_proto::GatePack for Plain {
        const ID: &'static str = "plain";
        const PROTOCOL: &'static str = TpGate::PROTOCOL;
        const REFINEMENTS: &'static [rigpack_proto::Refinement] = &[];
        const RESOLVERS: &'static [rigpack_proto::Resolver] = &[];
    }
    impl DriverPack for Plain {
        fn identity(_: &[u8]) -> Option<rigpack_proto::Identity> {
            None
        }
        fn model_access(_: &str) -> rigpack_proto::ModelAccess {
            TpGate::model_access("TP1A")
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TpGate as DriverPack>::spec()
        }
        fn read_machine(
            _: &rigpack_proto::Identity,
        ) -> Result<Box<dyn rigpack_proto::Machine>, rigpack_proto::ProtoError> {
            unreachable!()
        }
        fn write_machine(
            _: &rigpack_proto::Identity,
            _: rigpack_proto::ApprovedImage,
        ) -> Result<Box<dyn rigpack_proto::Machine>, rigpack_proto::ProtoError> {
            unreachable!()
        }
        fn session(_: &rigpack_proto::Identity) -> rigpack_proto::Session<'_> {
            unreachable!()
        }
        fn regions(_: &rigpack_proto::Identity) -> &'static [rigpack_spec::Region] {
            &[]
        }
    }
    assert!(Plain::event_defs().is_empty());
}
