//! The GATT transport (ADR 0037) in the integration tier: the toypacket record read of `conformance/toypacket/ble/`
//! runs through `run_session` over the transport and the fake GATT peer. The deeper replays (events, the file export,
//! RFCOMM) are in the integration tier of toypacket.

use std::fs;
use std::path::Path;

use rigpack_io::{
    run_session, Clock, GattFake, GattTransport, IoError, PacketLink, SessionPath, Transcript,
};
use rigpack_pack_toypacket::proto::{protocol, record_read};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{Machine, Millis, Outcome};

struct NoWait;

impl Clock for NoWait {
    fn sleep(&mut self, _ms: Millis) {}
}

fn script() -> Transcript {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toypacket");
    let text = fs::read_to_string(root.join("ble/record_1_0/01-gatt.json")).unwrap();
    Transcript::from_json_str(&text).unwrap()
}

#[test]
fn the_record_read_runs_over_the_gatt_transport_and_every_value_is_a_slice_of_a_gated_frame() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toypacket");
    let image = fs::read(root.join("proto/radio_normal.tpimg")).unwrap();
    let identity = rigpack_pack_toypacket::driver::identity(&image).unwrap();
    let ble = protocol().ble().unwrap().clone();
    let mut t =
        GattTransport::open(GattFake::for_settings(&script(), &ble, 23).unwrap(), &ble).unwrap();
    let mut m = record_read(1, 0).unwrap();
    let end = run_session::<TpGate>(
        "ble",
        SessionPath::Read,
        &identity,
        &mut m,
        &mut PacketLink::new(&mut t, 4096),
        &mut NoWait,
    )
    .unwrap();
    assert!(matches!(end.outcome, Ok(Outcome::Image(_))));
    assert_eq!(end.frames, 1);
    assert_eq!(m.take_events().len(), 2);
    let fake = t.into_inner();
    assert_eq!(fake.written().len(), 1);
    assert_eq!(fake.unconsumed_sends(), 0);
}

#[test]
fn an_mtu_below_the_declared_minimum_is_refused_at_open_and_nothing_is_written() {
    let ble = protocol().ble().unwrap().clone();
    let fake = GattFake::for_settings(&script(), &ble, 20).unwrap();
    let e = GattTransport::open(fake, &ble).err().unwrap();
    assert!(
        matches!(&e, IoError::Unsupported(m) if m.contains("20") && m.contains("23")),
        "{e}"
    );
}

/// The driver collects the events of its sessions (ADR 0037): an identify over the fake GATT peer, with and without
/// the event frames.
#[test]
fn an_identify_over_the_fake_gatt_peer_collects_the_events_of_its_session() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/toypacket/ble/identify_events/01-identify-gatt.json");
    let text = fs::read_to_string(path).unwrap();
    let ble = protocol().ble().unwrap();
    for quiet in [false, true] {
        let mut doc: serde_json::Value = serde_json::from_str(&text).unwrap();
        let listed = doc["driver"]["events"].as_array().unwrap().clone();
        if quiet {
            doc["events"]
                .as_array_mut()
                .unwrap()
                .retain(|e| listed.iter().all(|l| e["recv"] != l["hex"]));
        }
        let script = rigpack_io::Transcript::from_json(&doc).unwrap();
        let mut opener = rigpack_io::GattFakeOpener::new(vec![script], ble, 23);
        let driver = rigpack_io::Driver::<TpGate>::new(rigpack_io::DriverOptions::default());
        let identity = driver
            .identify_packets(&mut opener, &mut NoWait)
            .unwrap_or_else(|e| panic!("{e}"));
        let got = rigpack_io::report::identify_json(&identity, &driver.take_events());
        let want = if quiet { Vec::new() } else { listed };
        assert_eq!(got["events"], serde_json::Value::Array(want));
    }
}
