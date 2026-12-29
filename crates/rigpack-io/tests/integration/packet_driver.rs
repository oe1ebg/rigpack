//! The packet driver against every recorded scenario of `conformance/toypacket/driver/` (SPEC R10, R16): each
//! scenario's transcripts, in order, are the links a fake packet opener hands out; the driver writes the scenario's
//! image with the toypacket driver pack and ends with the scenario's expected result. The backup and write transcripts
//! of `success` also replay through the public session loop (`run_session` over a `PacketLink`).

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;

use rigpack_io::{Clock, Driver, DriverOptions, FakePacketOpener, Report, Transcript};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{GatePath, Millis};

use super::root;

/// A virtual clock: it sums every sleep and counts the non-zero ones apart.
struct Counted {
    total: Millis,
    nonzero: Millis,
}

impl Clock for Counted {
    fn sleep(&mut self, ms: Millis) {
        self.total += ms;
        if ms > 0 {
            self.nonzero += ms;
        }
    }
}

/// The scenarios named by the manifest: scenario -> its transcripts in file order (name, document).
fn scenarios() -> BTreeMap<String, Vec<(String, Value)>> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let mut out: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
    for key in manifest["files"].as_object().unwrap().keys() {
        let Some(rest) = key.strip_prefix("toypacket/driver/") else {
            continue;
        };
        let (scenario, file) = rest.split_once('/').unwrap();
        let doc: Value = serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
        out.entry(scenario.to_string())
            .or_default()
            .push((file.to_string(), doc));
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.cmp(&b.0));
    }
    // the identity read has its own tests (identify.rs)
    out.remove("identify");
    out
}

fn path_of(doc: &Value) -> GatePath {
    match doc["driver"]["path"].as_str() {
        Some("write") => GatePath::Write,
        _ => GatePath::Read,
    }
}

#[test]
fn every_packet_driver_transcript_validates_and_names_its_scenario() {
    let all = scenarios();
    let names: Vec<&str> = all.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "disconnect_during_write",
            "firmware_mismatch",
            "generated_readback_before_overlay",
            "generated_readback_outside",
            "generated_readback_wrong",
            "generated_write",
            "grown_read",
            "grown_read_over_max",
            "maintenance_identity",
            "operator_value_missing",
            "operator_value_out_of_range",
            "operator_value_write",
            "read_back_mismatch",
            "readback_outside_range",
            "readback_tolerated",
            "reconnect_then_read_back",
            "success"
        ]
    );
    for (name, files) in &all {
        for (i, (file, doc)) in files.iter().enumerate() {
            assert!(file.starts_with(&format!("{:02}-", i + 1)), "{name}/{file}");
            Transcript::from_json(doc).unwrap_or_else(|e| panic!("{name}/{file}: {e}"));
            assert_eq!(doc["driver"]["scenario"], name.as_str());
            assert_eq!(doc["driver"]["expect"], files[0].1["driver"]["expect"]);
        }
    }
}

/// Replay one scenario; returns the result and the opener and clock for the scenario's own checks.
fn replay(
    name: &str,
) -> (
    Result<Report, rigpack_io::DriverError>,
    FakePacketOpener,
    Counted,
    Vec<Value>,
) {
    let all = scenarios();
    let files = &all[name];
    let first = &files[0].1["driver"];
    let expect = first["expect"].as_str().unwrap();
    // a refusal opens no session: its image is the `write_image` the write is asked for
    let image_file = first["image"]
        .as_str()
        .or(first["write_image"].as_str())
        .unwrap();
    let image = fs::read(root().join(image_file)).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "rigpack-packet-driver-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakePacketOpener::new(transcripts);
    // the operator values of the run (schema 0.3.27, P52): only the scenario's own option, never another source
    let operator_values: BTreeMap<String, String> = first["operator_values"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                .collect()
        })
        .unwrap_or_default();
    let driver = Driver::<TpGate>::new(DriverOptions {
        operator_values,
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        // the recorded transcripts hold the fixed sources' host values (schema 0.3.14, P33)
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    });
    let mut clock = Counted {
        total: 0,
        nonzero: 0,
    };
    let result = driver.write_packets(image, &mut opener, &mut clock);
    fs::remove_dir_all(&dir).unwrap();

    let got = match &result {
        Ok(Report::Written(_)) => "ok",
        Ok(other) => panic!("{name}: {other:?}"),
        Err(e) => e.code(),
    };
    assert_eq!(got, expect, "{name}: {result:?}");
    // an operator value refusal comes before anything is opened: its one transcript has no event and no link opens
    if expect.starts_with("operator-value-") {
        assert_eq!(opener.attempts(), 0, "{name}");
        assert!(opener.links().is_empty(), "{name}");
        assert!(
            files[0].1["events"].as_array().unwrap().is_empty(),
            "{name}"
        );
        return (result, opener, clock, Vec::new());
    }
    // every scripted link was opened, and every recorded frame was sent on the path of its session
    assert_eq!(opener.attempts(), files.len(), "{name}");
    let live: Vec<Value> = files
        .iter()
        .map(|(_, d)| d.clone())
        .filter(|d| d["driver"]["session"] != "reopen")
        .collect();
    assert_eq!(opener.links().len(), live.len(), "{name}");
    for (link, doc) in opener.links().iter().zip(&live) {
        let fake = link.borrow();
        assert_eq!(fake.unconsumed_sends(), 0, "{name}: a send is left");
        assert!(
            fake.sent().iter().all(|f| f.path == path_of(doc)),
            "{name}: a frame on another path"
        );
        assert!(!fake.sent().is_empty(), "{name}");
    }
    if expect == "readback-mismatch" {
        let at = first["corrupt_at"].as_u64().unwrap() as usize;
        let e = result.as_ref().unwrap_err().to_string();
        assert!(e.contains(&format!("{at:#06x}")), "{name}: {e}");
    }
    // P32: a written report lists every declared entry with the recorded count
    if let (Ok(Report::Written(w)), Some(want)) = (&result, first.get("tolerance")) {
        let json = rigpack_io::report::tolerance_json(&w.readback_tolerance);
        assert_eq!(&json, want, "{name}");
    }
    // P33: the report lists every generated value of the model with the recorded count, and never a value
    if let (Ok(Report::Written(w)), Some(want)) = (&result, first.get("generated")) {
        let json = rigpack_io::report::generated_json(&w.generated);
        assert_eq!(&json, want, "{name}");
        assert!(!json.to_string().contains("fixed-host"), "{name}");
    }
    (result, opener, clock, live)
}

#[test]
fn success() {
    let (result, ..) = replay("success");
    let Ok(Report::Written(w)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(w.reconnect_attempts, 1);
}

#[test]
fn maintenance_identity() {
    let (_, opener, ..) = replay("maintenance_identity");
    assert_eq!(opener.attempts(), 1);
    assert_eq!(opener.links().len(), 1);
    // enter, ident and the one leave frame the driver sends after the failure (ADR 0033, WP14)
    assert_eq!(opener.links()[0].borrow().sent().len(), 3);
}

#[test]
fn firmware_mismatch() {
    let (_, opener, ..) = replay("firmware_mismatch");
    assert_eq!(opener.attempts(), 1);
}

#[test]
fn disconnect_during_write() {
    // the backup and the write session open, nothing opens after the write ended
    let (_, opener, ..) = replay("disconnect_during_write");
    assert_eq!(opener.attempts(), 2);
}

#[test]
fn reconnect_then_read_back() {
    let (result, opener, clock, _) = replay("reconnect_then_read_back");
    let Ok(Report::Written(w)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(w.reconnect_attempts, 3);
    assert_eq!(opener.attempts(), 5);
    assert_eq!(clock.nonzero, 3 * 100);
    assert!(clock.total >= clock.nonzero);
}

#[test]
fn readback_tolerated() {
    let (result, opener, ..) = replay("readback_tolerated");
    let Ok(Report::Written(w)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(opener.attempts(), 3);
    let counts: Vec<usize> = w.readback_tolerance.iter().map(|t| t.count).collect();
    assert_eq!(counts, [2, 2, 0]);
}

#[test]
fn readback_outside_range() {
    let (_, opener, ..) = replay("readback_outside_range");
    assert_eq!(opener.attempts(), 3);
}

#[test]
fn generated_write() {
    let (result, opener, ..) = replay("generated_write");
    let Ok(Report::Written(w)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(opener.attempts(), 3);
    assert_eq!(w.generated.len(), 5);
    assert!(w.readback_tolerance.iter().all(|t| t.count == 0));
}

#[test]
fn generated_readbacks_that_differ() {
    for name in [
        "generated_readback_wrong",
        "generated_readback_before_overlay",
        "generated_readback_outside",
    ] {
        let (_, opener, ..) = replay(name);
        assert_eq!(opener.attempts(), 3, "{name}");
    }
}

#[test]
fn operator_value_write() {
    let (result, opener, ..) = replay("operator_value_write");
    let Ok(Report::Written(w)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(opener.attempts(), 3);
    // the report lists the slot with the value used, and the stamp frame of the recording carried it
    assert_eq!(w.operator_values.len(), 1);
    assert_eq!(
        (
            w.operator_values[0].key.as_str(),
            w.operator_values[0].value
        ),
        ("tp_unit_id", 1234)
    );
    let stamp = rigpack_pack_toypacket::proto::message(
        rigpack_pack_toypacket::proto::cmd::STAMP,
        rigpack_pack_toypacket::proto::mode::NORMAL,
        1234,
        0,
        &[],
    );
    let write = opener.links()[1].borrow();
    assert_eq!(write.sent().iter().filter(|f| f.bytes == stamp).count(), 1);
}

#[test]
fn operator_value_refusals_open_nothing() {
    for (name, code) in [
        ("operator_value_missing", "operator-value-missing"),
        ("operator_value_out_of_range", "operator-value-invalid"),
    ] {
        let (result, opener, ..) = replay(name);
        assert_eq!(result.unwrap_err().code(), code, "{name}");
        assert_eq!(opener.attempts(), 0, "{name}");
    }
}

#[test]
fn read_back_mismatch() {
    let (_, opener, ..) = replay("read_back_mismatch");
    assert_eq!(opener.attempts(), 3);
}

/// toypacket whose write machine appends a data block at the announced length to the batch of the announce.
struct Overrun;

impl rigpack_proto::GatePack for Overrun {
    const ID: &'static str = "toypacket.overrun";
    const PROTOCOL: &'static str = <TpGate as rigpack_proto::GatePack>::PROTOCOL;
    const REFINEMENTS: &'static [rigpack_proto::Refinement] =
        <TpGate as rigpack_proto::GatePack>::REFINEMENTS;
    const RESOLVERS: &'static [rigpack_proto::Resolver] =
        <TpGate as rigpack_proto::GatePack>::RESOLVERS;
}

struct Appending(Box<dyn rigpack_proto::Machine>);

impl Appending {
    fn edit(mut out: Vec<rigpack_proto::Action>) -> Vec<rigpack_proto::Action> {
        use rigpack_pack_toypacket::proto::{cmd, message, mode};
        let at = out.iter().find_map(|a| match a {
            rigpack_proto::Action::Send(f) => rigpack_pack_toypacket::driver::announced(f),
            _ => None,
        });
        if let Some((_, at)) = at {
            let frame = message(cmd::WRITE, mode::NORMAL, at as u16, 1, &[0]);
            out.push(rigpack_proto::Action::Send(frame));
        }
        out
    }
}

impl rigpack_proto::Machine for Appending {
    fn start(&mut self, now: Millis) -> Vec<rigpack_proto::Action> {
        Self::edit(self.0.start(now))
    }

    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<rigpack_proto::Action> {
        Self::edit(self.0.feed(bytes, now))
    }

    fn tick(&mut self, now: Millis) -> Vec<rigpack_proto::Action> {
        Self::edit(self.0.tick(now))
    }

    fn disconnected(&mut self) -> Vec<rigpack_proto::Action> {
        self.0.disconnected()
    }
}

impl rigpack_proto::DriverPack for Overrun {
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
    fn identity(image: &[u8]) -> Option<rigpack_proto::Identity> {
        TpGate::identity(image)
    }

    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TpGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TpGate as rigpack_proto::DriverPack>::spec()
    }

    fn read_machine(
        identity: &rigpack_proto::Identity,
    ) -> rigpack_proto::Result<Box<dyn rigpack_proto::Machine>> {
        TpGate::read_machine(identity)
    }

    fn write_machine(
        identity: &rigpack_proto::Identity,
        image: rigpack_proto::ApprovedImage,
    ) -> rigpack_proto::Result<Box<dyn rigpack_proto::Machine>> {
        TpGate::write_machine(identity, image).map(|m| Box::new(Appending(m)) as _)
    }

    fn session(identity: &rigpack_proto::Identity) -> rigpack_proto::Session<'_> {
        TpGate::session(identity)
    }

    fn regions(identity: &rigpack_proto::Identity) -> &'static [rigpack_spec::Region] {
        TpGate::regions(identity)
    }

    fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
        TpGate::announced(frame)
    }
}

#[test]
fn a_frame_beyond_the_announced_length_is_refused_before_anything_of_its_batch_is_sent() {
    let files = &scenarios()["success"];
    let first = &files[0].1["driver"];
    let image = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
    let dir =
        std::env::temp_dir().join(format!("rigpack-packet-overrun-it-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let transcripts = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakePacketOpener::new(transcripts);
    let result = Driver::<Overrun>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        ..DriverOptions::default()
    })
    .write_packets(
        image,
        &mut opener,
        &mut Counted {
            total: 0,
            nonzero: 0,
        },
    );
    fs::remove_dir_all(&dir).unwrap();
    let e = result.unwrap_err();
    assert!(
        matches!(&e, rigpack_io::DriverError::GateRefused { path: GatePath::Write, refusal: rigpack_proto::Refusal::BoundExceeded { bound, .. } } if bound == "transfer_length"),
        "{e:?}"
    );
    assert_eq!(opener.attempts(), 2);
    let write = opener.links()[1].borrow();
    // enter, ident and the three backup reads of the write session; not the announce, not the appended block
    assert_eq!(write.sent().len(), 5);
    assert!(write.sent().iter().all(|f| !f.entry.starts_with("wr_")));
}

/// A clock the session waits on between two frames; the fake keeps its own time.
struct Idle;

impl Clock for Idle {
    fn sleep(&mut self, _ms: Millis) {}
}

#[test]
fn the_backup_and_write_transcripts_of_success_replay_through_the_public_session_loop() {
    use rigpack_io::{run_session, save_backup, PacketLink, SessionPath};
    use rigpack_pack_toypacket::proto::{read_image, write_image};
    use rigpack_proto::{DriverPack, ImagePolicy, Outcome};

    let all = scenarios();
    let files = &all["success"];
    let image = fs::read(root().join(files[0].1["driver"]["image"].as_str().unwrap())).unwrap();
    let identity = TpGate::identity(&image).unwrap();
    let max_len = 256;

    // the backup session, on the read path
    let mut fake = Transcript::from_json(&files[0].1).unwrap().packet_fake();
    let mut machine = read_image().unwrap();
    let end = run_session::<TpGate>(
        "backup",
        SessionPath::Read,
        &identity,
        &mut machine,
        &mut PacketLink::new(&mut fake, max_len),
        &mut Idle,
    )
    .unwrap();
    let Ok(Outcome::Image(backup)) = end.outcome else {
        panic!("{:?}", end.outcome)
    };
    assert_eq!(end.frames, fake.sent().len());
    assert!(end.frames > 0);
    assert_eq!(fake.unconsumed_sends(), 0);
    assert!(fake.sent().iter().all(|f| f.path == GatePath::Read));

    // the write session, on the write path, after the backup was saved
    let dir =
        std::env::temp_dir().join(format!("rigpack-packet-session-it-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let saved = save_backup::<TpGate>(&dir, &identity, &backup).unwrap();
    assert!(saved
        .image()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("toypacket-"));
    let approved = ImagePolicy::<TpGate>::load()
        .unwrap()
        .approve(&backup, image)
        .unwrap();
    let mut fake = Transcript::from_json(&files[1].1).unwrap().packet_fake();
    let mut machine = write_image(approved).unwrap();
    let end = run_session::<TpGate>(
        "write",
        SessionPath::Write(&saved),
        &identity,
        &mut machine,
        &mut PacketLink::new(&mut fake, max_len),
        &mut Idle,
    )
    .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Completed));
    assert_eq!(end.frames, fake.sent().len());
    assert_eq!(fake.unconsumed_sends(), 0);
    assert!(fake.sent().iter().all(|f| f.path == GatePath::Write));
}
