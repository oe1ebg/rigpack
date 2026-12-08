//! The made-up Bluetooth model of toypacket (schema 0.3.28, ADR 0037) in the integration tier (SPEC R16): the transcripts of
//! `conformance/toypacket/ble/` (made by `tools/make_fixtures.py`) are replayed through the kit's one session loop,
//! `rigpack_io::run_session`, with toypacket's gate. `01-gatt.json` runs over the GATT transport and the fake GATT
//! peer: the record read and the file export reach their recorded outcome, the unsolicited events are taken from the
//! machine in order, and every written value is a slice of a frame the gate admitted. `01-stream.json` is the RFCOMM
//! path: the same messages as a byte stream through a stream link, whole or one byte at a time.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_io::driver::Driver;
use rigpack_io::{
    run_session, Clock, Control, DriverError, DriverOptions, GattFake, GattTransport, PacketLink,
    SessionLink, SessionPath, StreamLink, Transcript,
};
use rigpack_pack_toypacket::proto::{files_export, protocol, record_read};
use rigpack_pack_toypacket::{TpBleGate, TpGate};
use rigpack_proto::{Action, GatePack, GatedFrame, Machine, Millis, Outcome};

struct NoWait;

impl Clock for NoWait {
    fn sleep(&mut self, _ms: Millis) {}
}

fn dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/toypacket/ble")
        .join(name)
}

fn load(name: &str, file: &str) -> (Transcript, Value) {
    let text = fs::read_to_string(dir(name).join(file)).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    (
        Transcript::from_json_str(&text).unwrap(),
        doc["driver"].clone(),
    )
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn identity() -> rigpack_proto::Identity {
    let image = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/toypacket/proto/radio_normal.tpimg"),
    )
    .unwrap();
    rigpack_pack_toypacket::driver::identity(&image).expect("the TP1A identity")
}

/// The machine of a scenario.
fn machine(driver: &Value) -> Box<dyn Machine> {
    match driver["session"].as_str().unwrap() {
        "record" => Box::new(
            record_read(
                driver["id"].as_u64().unwrap() as u32,
                driver["sub"].as_u64().unwrap() as u32,
            )
            .unwrap(),
        ),
        "files" => Box::new(files_export(driver["index"].as_u64().unwrap() as usize).unwrap()),
        other => panic!("unknown session {other}"),
    }
}

struct Ran {
    outcome: Result<Outcome, rigpack_proto::Failure>,
    events: Vec<(String, Vec<u8>)>,
}

fn run<L: SessionLink>(driver: &Value, link: &mut L) -> Ran {
    let mut m = machine(driver);
    let end = run_session::<TpGate>(
        "ble",
        SessionPath::Read,
        &identity(),
        &mut *m,
        link,
        &mut NoWait,
    )
    .unwrap_or_else(|e| panic!("the session ended with {}: {e}", e.code()));
    Ran {
        outcome: end.outcome,
        events: m
            .take_events()
            .into_iter()
            .map(|e| (e.id, e.frame))
            .collect(),
    }
}

fn expected_events(driver: &Value) -> Vec<(String, Vec<u8>)> {
    driver["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["id"].as_str().unwrap().to_string(),
                unhex(e["frame"].as_str().unwrap()),
            )
        })
        .collect()
}

fn gatt(name: &str) -> (Ran, GattTransport<GattFake>, Value) {
    let (script, driver) = load(name, "01-gatt.json");
    let ble = protocol().ble().expect("toypacket declares ble").clone();
    let mtu = driver["mtu"].as_u64().unwrap() as u16;
    let mut transport =
        GattTransport::open(GattFake::for_settings(&script, &ble, mtu).unwrap(), &ble).unwrap();
    let ran = run(&driver, &mut PacketLink::new(&mut transport, 4096));
    (ran, transport, driver)
}

const SCENARIOS: [&str; 2] = ["record_1_0", "files_export_0"];

#[test]
fn toypacket_declares_a_made_up_ble_link_and_events() {
    let p = protocol();
    let b = p.ble().unwrap();
    assert_eq!(b.min_mtu, 23);
    let ids: Vec<&str> = p.events().iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["link_alert", "level_note"]);
}

#[test]
fn the_ble_record_read_ends_with_the_recorded_record_and_the_recorded_events() {
    let (ran, transport, driver) = gatt("record_1_0");
    let record = unhex(driver["record"].as_str().unwrap());
    match ran.outcome {
        Ok(Outcome::Image(b)) => assert_eq!(b, record),
        other => panic!("{other:?}"),
    }
    assert_eq!(ran.events, expected_events(&driver));
    assert_eq!(ran.events.len(), 2);
    assert_eq!(transport.backend().unconsumed_sends(), 0);
}

#[test]
fn the_ble_file_export_ends_with_the_file_and_the_events_in_order() {
    let (ran, transport, driver) = gatt("files_export_0");
    assert!(ran.outcome.is_ok(), "{:?}", ran.outcome);
    assert_eq!(ran.events, expected_events(&driver));
    assert_eq!(transport.backend().unconsumed_sends(), 0);
}

/// The frames of the stream transcript's `send` events: what the gate admitted, whole.
fn admitted(name: &str) -> Vec<Vec<u8>> {
    let (script, _) = load(name, "01-stream.json");
    script
        .events
        .iter()
        .filter_map(|e| match e {
            rigpack_io::Event::Send(b) => Some(b.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_written_values_joined_per_frame_are_the_admitted_frames_and_nothing_else_was_written() {
    for name in SCENARIOS {
        let (_, transport, _) = gatt(name);
        let written = transport.backend().written();
        let mut at = 0;
        let mut split = 0;
        for frame in admitted(name) {
            let mut joined = Vec::new();
            let mut pieces = 0;
            let entry = written[at].entry.clone();
            while joined.len() < frame.len() {
                let w = &written[at];
                assert!(w.bytes.len() <= 20 && !w.bytes.is_empty(), "{name}");
                assert_eq!(
                    (w.path, &w.entry),
                    (rigpack_proto::GatePath::Read, &entry),
                    "{name}"
                );
                joined.extend_from_slice(&w.bytes);
                at += 1;
                pieces += 1;
            }
            assert_eq!(joined, frame, "{name}");
            split += usize::from(pieces > 1);
        }
        assert_eq!(at, written.len(), "{name}: nothing else was written");
        if name == "files_export_0" {
            assert_eq!(
                split, 1,
                "the select request is written as more than one value"
            );
        }
    }
}

#[test]
fn the_replies_of_the_ble_transcripts_spread_over_several_notifications() {
    for name in SCENARIOS {
        let (script, _) = load(name, "01-gatt.json");
        let (stream, _) = load(name, "01-stream.json");
        let packets = |t: &Transcript| {
            t.events
                .iter()
                .filter(|e| matches!(e, rigpack_io::Event::Recv { .. }))
                .count()
        };
        assert!(packets(&script) > packets(&stream), "{name}");
        assert!(script.events.iter().all(|e| match e {
            rigpack_io::Event::Send(b) | rigpack_io::Event::Recv { bytes: b, .. } => b.len() <= 20,
            _ => true,
        }));
    }
}

/// A machine that sends a command that no allowlist has.
struct Outside(bool);

impl Machine for Outside {
    fn start(&mut self, _now: Millis) -> Vec<Action> {
        self.0 = true;
        vec![Action::Send(vec![0xde, 0xad, 0xbe, 0xef])]
    }
    fn feed(&mut self, _bytes: &[u8], _now: Millis) -> Vec<Action> {
        Vec::new()
    }
    fn tick(&mut self, _now: Millis) -> Vec<Action> {
        Vec::new()
    }
    fn disconnected(&mut self) -> Vec<Action> {
        Vec::new()
    }
}

#[test]
fn a_command_outside_the_allowlist_is_refused_before_any_value_reaches_the_peer() {
    let (script, _) = load("record_1_0", "01-gatt.json");
    let ble = protocol().ble().unwrap().clone();
    let mut transport =
        GattTransport::open(GattFake::for_settings(&script, &ble, 23).unwrap(), &ble).unwrap();
    let mut m = Outside(false);
    let r = run_session::<TpGate>(
        "ble",
        SessionPath::Read,
        &identity(),
        &mut m,
        &mut PacketLink::new(&mut transport, 4096),
        &mut NoWait,
    );
    assert!(
        matches!(r, Err(DriverError::GateRefused { .. })),
        "{:?}",
        r.err()
    );
    assert!(m.0);
    assert!(transport.backend().written().is_empty());
    assert_eq!(transport.backend().unconsumed_sends(), 1);
}

// ------------------------------------------------------------------------------------------------ RFCOMM

/// A stream link over the stream fake that hands the bytes on in chunks of `chunk` bytes (0: as recorded).
struct Chunks<L: SessionLink> {
    inner: L,
    chunk: usize,
    rest: std::collections::VecDeque<Vec<u8>>,
}

impl<L: SessionLink> SessionLink for Chunks<L> {
    fn send(&mut self, frame: GatedFrame) -> rigpack_io::Result<()> {
        self.inner.send(frame)
    }
    fn recv(&mut self, deadline: Millis) -> rigpack_io::Result<Vec<u8>> {
        if let Some(c) = self.rest.pop_front() {
            return Ok(c);
        }
        let bytes = self.inner.recv(deadline)?;
        if self.chunk == 0 || bytes.len() <= self.chunk {
            return Ok(bytes);
        }
        self.rest
            .extend(bytes.chunks(self.chunk).map(<[u8]>::to_vec));
        Ok(self.rest.pop_front().unwrap_or_default())
    }
    fn now(&self) -> Millis {
        self.inner.now()
    }
    fn apply(&mut self, control: Control) -> rigpack_io::Result<()> {
        self.inner.apply(control)
    }
}

fn rfcomm(name: &str, chunk: usize) -> Ran {
    let (script, driver) = load(name, "01-stream.json");
    let mut fake = script.stream_fake();
    let ran = {
        let mut link = Chunks {
            inner: StreamLink::new(&mut fake),
            chunk,
            rest: Default::default(),
        };
        run(&driver, &mut link)
    };
    assert_eq!(fake.unconsumed_sends(), 0, "{name}: every frame was sent");
    ran
}

#[test]
fn the_rfcomm_replay_gives_the_record_and_events_of_the_gatt_replay_whole_or_byte_by_byte() {
    for name in SCENARIOS {
        let (over_gatt, _, driver) = gatt(name);
        for chunk in [0, 1, 3] {
            let over_stream = rfcomm(name, chunk);
            assert_eq!(
                over_stream.outcome, over_gatt.outcome,
                "{name} chunk {chunk}"
            );
            assert_eq!(over_stream.events, over_gatt.events, "{name} chunk {chunk}");
            assert_eq!(over_stream.events, expected_events(&driver));
        }
    }
}

// ------------------------------------------------------------------------------------------ the Bluetooth-only variant

/// The documents of a `ble_driver` scenario of one session, and a GATT peer that plays them with the variant's layout.
fn variant_peer(name: &str, file: &str) -> (Value, rigpack_io::GattPeerOpener) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/toypacket/ble_driver")
        .join(name)
        .join(file);
    let doc: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let protocol: Value = serde_json::from_str(TpBleGate::PROTOCOL).unwrap();
    let protocol = rigpack_proto::Protocol::from_value(&protocol).unwrap();
    assert!(protocol.usb().is_none());
    let opener = rigpack_io::GattPeerOpener::new(
        vec![Transcript::from_json(&doc).unwrap()],
        rigpack_io::declared_layout(protocol.ble().unwrap()),
        doc["driver"]["mtu"].as_u64().unwrap() as u16,
    );
    (doc, opener)
}

#[test]
fn the_bluetooth_only_variant_identifies_over_gatt() {
    assert_eq!(rigpack_io::GATT_MAX_RECEIVE, 514);
    let (doc, mut opener) = variant_peer("identify", "01-identify.json");
    let got = Driver::<TpBleGate>::new(DriverOptions::default())
        .identify_gatt(&mut opener, &mut NoWait)
        .unwrap();
    let want = &doc["driver"]["identity"];
    assert_eq!(got.model, want["model"].as_str().unwrap());
    assert_eq!(got.firmware, want["firmware"].as_str().unwrap());
    assert_eq!(opener.attempts(), 1);
}

#[test]
fn the_bluetooth_only_variant_reads_over_gatt_and_saves_the_backup() {
    let (doc, mut opener) = variant_peer("read", "01-read.json");
    let want = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance")
            .join(doc["driver"]["image"].as_str().unwrap()),
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("rigpack-ble-only-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let options = DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    };
    let identity = rigpack_pack_toypacket::driver::identity(&want).expect("an identity");
    let got = Driver::<TpBleGate>::new(options)
        .read_gatt(&identity, &mut opener, &mut NoWait)
        .unwrap();
    assert_eq!(got.image, want);
    assert_eq!(fs::read(&got.backup).unwrap(), want);
    fs::remove_dir_all(&dir).unwrap();
}
