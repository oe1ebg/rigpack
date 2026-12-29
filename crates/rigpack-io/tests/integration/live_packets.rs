//! Live get and live set over packet transports (SPEC G3, R10, R16, ADR 0017) against every generated scenario of
//! `conformance/toypacket/live/`: a scenario's transcripts, in order, are the links a fake packet opener hands out, and
//! the public packet entries of the driver end with the scenario's expected result. Every recorded frame is admitted on
//! the path of its session; a live-set frame is a write-path frame only and a live-get frame a read-path frame.

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;

use rigpack_io::driver::LiveReport;
use rigpack_io::{Clock, Driver, DriverError, DriverOptions, Event, FakePacketOpener, Transcript};
use rigpack_pack_toypacket::proto::cmd;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    ApprovedImage, DriverPack, Gate, GatePack, GatePath, Identity, Machine, Millis, ModelAccess,
    ProtoError, Refinement, Resolver, Session,
};
use rigpack_spec::Region;

use super::root;

/// Every scenario folder with its expected end.
const EXPECTED: [(&str, &str); 7] = [
    ("gate_refused", "gate-refused"),
    ("get", "ok"),
    ("identity_mismatch", "model-mismatch"),
    ("machine_failed", "machine-failed"),
    ("readback_mismatch", "live-readback-mismatch"),
    ("set", "ok"),
    ("write_disconnected", "write-disconnected"),
];

/// A clock that sleeps never.
struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: Millis) {}
}

/// toypacket with a gate session that targets another model: the write path refuses its live-set frames, which only
/// target the live model. The recorded refusal cannot come from toypacket's own declarations.
struct TpOtherTarget;

impl GatePack for TpOtherTarget {
    const ID: &'static str = TpGate::ID;
    const PROTOCOL: &'static str = TpGate::PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = TpGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TpGate::RESOLVERS;
}

impl DriverPack for TpOtherTarget {
    fn readback(identity: &rigpack_proto::Identity) -> rigpack_proto::Readback {
        TpGate::readback(identity)
    }
    fn generated(identity: &rigpack_proto::Identity) -> rigpack_proto::GeneratedValues {
        TpGate::generated(identity)
    }
    fn request_write(identity: &rigpack_proto::Identity) -> Option<rigpack_proto::RequestWrite> {
        TpGate::request_write(identity)
    }
    fn operator_slots(identity: &rigpack_proto::Identity) -> Vec<rigpack_proto::OperatorSlot> {
        TpGate::operator_slots(identity)
    }
    fn restore(identity: &rigpack_proto::Identity) -> Option<rigpack_proto::Restore> {
        TpGate::restore(identity)
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TpGate::identity(image)
    }
    fn model_access(model: &str) -> ModelAccess {
        TpGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TpGate as DriverPack>::spec()
    }
    fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        TpGate::read_machine(identity)
    }
    fn write_machine(
        identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TpGate::write_machine(identity, image)
    }
    fn session(identity: &Identity) -> Session<'_> {
        Session {
            target: Some("TP1B"),
            ..TpGate::session(identity)
        }
    }
    fn regions(identity: &Identity) -> &'static [Region] {
        TpGate::regions(identity)
    }
    fn live_get_machine(
        identity: &Identity,
        keys: &[&str],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TpGate::live_get_machine(identity, keys)
    }
    fn live_set_machine(
        identity: &Identity,
        pairs: &[(&str, Value)],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        TpGate::live_set_machine(identity, pairs)
    }
    fn live_set_frames(
        identity: &Identity,
        pairs: &[(&str, Value)],
    ) -> Result<Vec<Vec<u8>>, ProtoError> {
        TpGate::live_set_frames(identity, pairs)
    }
}

/// The scenario folders: scenario -> its transcripts in file order (name, document).
fn scenarios() -> BTreeMap<String, Vec<(String, Value)>> {
    let mut out = BTreeMap::new();
    for folder in fs::read_dir(root().join("toypacket/live")).unwrap() {
        let folder = folder.unwrap();
        let mut files: Vec<(String, Value)> = fs::read_dir(folder.path())
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                let name = e.file_name().into_string().unwrap();
                let doc = serde_json::from_slice(&fs::read(e.path()).unwrap()).unwrap();
                (name, doc)
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        out.insert(folder.file_name().into_string().unwrap(), files);
    }
    out
}

fn radio_identity(doc: &Value) -> Identity {
    let file = doc["driver"]["image"].as_str().unwrap();
    TpGate::identity(&fs::read(root().join(file)).unwrap()).unwrap()
}

fn path_of(doc: &Value) -> GatePath {
    match doc["driver"]["path"].as_str().unwrap() {
        "write" => GatePath::Write,
        "read" => GatePath::Read,
        other => panic!("unknown path {other}"),
    }
}

/// The recorded pairs of a scenario.
fn pairs_of(doc: &Value) -> Vec<(&str, Value)> {
    doc["driver"]["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p[0].as_str().unwrap(), p[1].clone()))
        .collect()
}

fn live_set<P: DriverPack + 'static>(
    name: &str,
    identity: &Identity,
    pairs: &[(&str, Value)],
    opener: &mut FakePacketOpener,
) -> Result<(), DriverError> {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-live-packets-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let driver = Driver::<P>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    });
    let result = driver.live_set_packets(identity, pairs, opener, &mut NoClock);
    fs::remove_dir_all(&dir).unwrap();
    result.map(|report| match report {
        LiveReport::Set(s) => {
            let want: Vec<(String, Value)> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect();
            assert_eq!(s.read_back, want, "{name}");
        }
        other => panic!("{name}: {other:?}"),
    })
}

#[test]
fn the_scenario_folders_and_the_expected_results_match_one_for_one() {
    let all = scenarios();
    let folders: Vec<&str> = all.keys().map(String::as_str).collect();
    let expected: Vec<&str> = EXPECTED.iter().map(|(name, _)| *name).collect();
    assert_eq!(folders, expected);
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    for (name, expect) in EXPECTED {
        for (i, (file, doc)) in all[name].iter().enumerate() {
            let key = format!("toypacket/live/{name}/{file}");
            assert!(manifest["files"].get(&key).is_some(), "{key}");
            assert!(file.starts_with(&format!("{:02}-", i + 1)), "{key}");
            rigpack_spec::schema::validate("transcript.schema.json", doc, &key).unwrap();
            assert_eq!(doc["driver"]["scenario"], name, "{key}");
            assert_eq!(doc["driver"]["expect"], expect, "{key}");
        }
    }
}

#[test]
fn every_live_scenario_replays_through_the_packet_entries_to_its_expected_end() {
    let all = scenarios();
    for (name, expect) in EXPECTED {
        let files = &all[name];
        let first = &files[0].1;
        let identity = radio_identity(first);
        let pairs = pairs_of(first);
        let mut opener = FakePacketOpener::new(
            files
                .iter()
                .map(|(_, d)| Transcript::from_json(d).unwrap())
                .collect(),
        );
        let result = match name {
            "get" => {
                let keys: Vec<&str> = pairs.iter().map(|(k, _)| *k).collect();
                Driver::<TpGate>::new(DriverOptions::default())
                    .live_get_packets(&identity, &keys, &mut opener, &mut NoClock)
                    .map(|got| {
                        let values: Vec<Value> = got.values.into_iter().map(|(_, v)| v).collect();
                        let want: Vec<Value> = pairs.iter().map(|(_, v)| v.clone()).collect();
                        assert_eq!(values, want, "{name}");
                    })
            }
            "gate_refused" => live_set::<TpOtherTarget>(name, &identity, &pairs, &mut opener),
            _ => live_set::<TpGate>(name, &identity, &pairs, &mut opener),
        };
        let got = result.as_ref().err().map_or("ok", DriverError::code);
        assert_eq!(got, expect, "{name}: {result:?}");
        // a gate refusal comes before any line: its one transcript has no event
        if expect == "gate-refused" {
            assert_eq!(opener.attempts(), 0, "{name}");
            assert!(opener.links().is_empty(), "{name}");
            assert!(
                first["events"].as_array().unwrap().is_empty(),
                "{name}: an event"
            );
            continue;
        }
        assert_eq!(opener.attempts(), files.len(), "{name}");
        assert_eq!(opener.links().len(), files.len(), "{name}");
        for (link, (file, doc)) in opener.links().iter().zip(files) {
            let fake = link.borrow();
            assert_eq!(fake.unconsumed_sends(), 0, "{name}/{file}: a send is left");
            assert!(!fake.sent().is_empty(), "{name}/{file}");
            assert!(
                fake.sent().iter().all(|f| f.path == path_of(doc)),
                "{name}/{file}: a frame on another path"
            );
        }
    }
}

#[test]
fn every_recorded_frame_is_admitted_on_the_path_of_its_session() {
    let (mut gets, mut sets) = (0, 0);
    for (name, files) in scenarios() {
        for (file, doc) in files {
            let identity = radio_identity(&doc);
            let session = TpGate::session(&identity);
            let read = Gate::<TpGate>::new(GatePath::Read, &session).unwrap();
            let write = Gate::<TpGate>::new(GatePath::Write, &session).unwrap();
            let own = match path_of(&doc) {
                GatePath::Read => &read,
                GatePath::Write => &write,
            };
            let kind = doc["driver"]["session"].as_str().unwrap();
            for event in Transcript::from_json(&doc).unwrap().events {
                let Event::Send(frame) = event else { continue };
                let what = format!("{name}/{file}");
                assert!(own.check(&frame).is_ok(), "{what}");
                let code = frame.get(3..5);
                if code == Some(&cmd::LIVE_SET.to_be_bytes()[..]) {
                    sets += 1;
                    assert_eq!(kind, "live-set", "{what}");
                    assert!(read.check(&frame).is_err(), "{what}");
                    assert!(write.check(&frame).is_ok(), "{what}");
                } else if code == Some(&cmd::LIVE_GET.to_be_bytes()[..]) {
                    gets += 1;
                    assert!(matches!(kind, "live-get" | "live-read-back"), "{what}");
                    assert!(read.check(&frame).is_ok(), "{what}");
                }
            }
        }
    }
    assert!(gets > 0 && sets > 0);
}
