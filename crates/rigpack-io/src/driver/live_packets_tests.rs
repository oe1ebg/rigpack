//! Live get and live set over packet transports (SPEC G3, R10, ADR 0017), against the toypacket fake radio on a packet
//! bench. The made-up model TP1A has the live items `gain` and `tone`; the radio holds gain 7 and tone 2. Each rule
//! of the order in [`super::live`] has a refusal test here, with the lines opened and the frames sent before it. The
//! rules that toypacket's own declarations cannot trigger (a pack id mismatch, a firmware minimum, a gate refusal of a
//! set frame, a backup the pack cannot tell and a backup of another size) override the pack's function table.

use std::fs;
use std::path::{Path, PathBuf};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_pack_toyclone::fake_radio::FakeRadio as TcRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::fake_radio::{FakeRadio as PacketRadio, Who};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, GatePack, GatePath, GatedAction, GatedVendorRequest,
    Identity, Machine, ModelAccess, ProtoError, Refinement, Refusal, Resolver, Session,
    VendorRequest,
};
use rigpack_spec::Region;
use serde_json::{json, Value};

use super::exchange::{GateFn, PathGate};
use super::live::{self, LiveReport, LiveSet};
use super::PackFns;
use crate::tests::bench::PacketBench;
use crate::{Driver, DriverError, DriverOptions, Interrupt};

/// The size of a packet receive: toypacket's declared `in_buffer_size`.
fn in_buffer() -> usize {
    super::rules::packet_size(TpGate::PROTOCOL).unwrap()
}

/// A made-up TP-1 image of the plan's size, of `model` and `firmware`.
fn image(model: &str, firmware: &str) -> Vec<u8> {
    let doc = json!({
        "header": {"magic": "TPKT", "model_code": model, "firmware": firmware},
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

fn held() -> Vec<u8> {
    image("TP1A", "1.01")
}

fn tp1a() -> Identity {
    TpGate::identity(&held()).unwrap()
}

fn bench_of(radio: PacketRadio) -> PacketBench {
    PacketBench::new(radio)
}

fn radio() -> PacketBench {
    bench_of(PacketRadio::new(held(), Who::Normal))
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-live-packets-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn files(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

fn live_options(d: &Path) -> DriverOptions {
    DriverOptions {
        live: true,
        backup_dir: Some(d.to_path_buf()),
        ..DriverOptions::default()
    }
}

/// The request of the tests: tone 5, gain 12.
fn pairs() -> Vec<(&'static str, Value)> {
    vec![("tone", json!(5)), ("gain", json!(12))]
}

fn get_with(
    pack: &PackFns,
    b: &PacketBench,
    identity: &Identity,
    keys: &[&str],
) -> Result<live::LiveValues, DriverError> {
    live::get_packets(pack, identity, keys, &mut b.clone(), &mut b.clock())
}

fn set_with(
    pack: &PackFns,
    b: &PacketBench,
    options: &DriverOptions,
    identity: &Identity,
    pairs: &[(&str, Value)],
) -> Result<LiveReport, DriverError> {
    live::set_packets(
        pack,
        options,
        identity,
        pairs,
        &mut b.clone(),
        &mut b.clock(),
    )
}

fn set_on(
    b: &PacketBench,
    options: DriverOptions,
    pairs: &[(&str, Value)],
) -> Result<LiveReport, DriverError> {
    let mut opener = b.clone();
    Driver::<TpGate>::new(options).live_set_packets(&tp1a(), pairs, &mut opener, &mut b.clock())
}

fn tp() -> PackFns {
    Driver::<TpGate>::fns()
}

fn done(report: LiveReport) -> LiveSet {
    match report {
        LiveReport::Set(s) => s,
        other => panic!("{other:?}"),
    }
}

fn values(b: &PacketBench) -> [u64; 2] {
    let r = b.radio.borrow();
    ["gain", "tone"].map(|k| r.live_value(k).unwrap())
}

/// The lines (1 for the first) that carried a frame of `entry`.
fn lines_of(b: &PacketBench, entry: &str) -> Vec<usize> {
    b.sent
        .borrow()
        .iter()
        .filter(|(_, f)| f.entry == entry)
        .map(|(line, _)| *line)
        .collect()
}

/// toypacket's protocol without its usb object: a pack that cannot run a packet session.
fn without_usb() -> &'static str {
    let mut v: Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
    assert!(v.as_object_mut().unwrap().remove("usb").is_some());
    Box::leak(v.to_string().into_boxed_str())
}

/// The error a session ended with, past the leave frame the driver sent.
fn inner(e: &DriverError) -> &DriverError {
    match e {
        DriverError::Left { error, .. } => inner(error),
        other => other,
    }
}

fn nothing_happened(b: &PacketBench) {
    assert_eq!(b.opens.get(), 0, "no line is opened");
    assert!(b.frames().is_empty(), "no frame is sent");
}

// ------------------------------------------------------------------ live get

#[test]
fn a_live_get_reads_the_values_in_request_order_on_one_read_path_line() {
    let b = radio();
    let got = get_with(&tp(), &b, &tp1a(), &["tone", "gain"]).unwrap();
    assert_eq!(got.identity, tp1a());
    assert_eq!(
        got.values,
        vec![
            ("tone".to_string(), json!(2)),
            ("gain".to_string(), json!(7))
        ]
    );
    assert_eq!(b.opens.get(), 1);
    assert!(b.frames().iter().all(|f| f.path == GatePath::Read));
    assert_eq!(lines_of(&b, "rd_live_get"), [1, 1]);
    assert!(b.recvs.borrow().iter().all(|&(_, n)| n == in_buffer()));
    // the public entry, with the default options (no live flag, no backup directory)
    let b = radio();
    let got = Driver::<TpGate>::new(DriverOptions::default())
        .live_get_packets(&tp1a(), &["gain"], &mut b.clone(), &mut b.clock())
        .unwrap();
    assert_eq!(got.values, vec![("gain".to_string(), json!(7))]);
    assert_eq!(b.write_frames(), 0);
}

#[test]
fn a_live_get_refusal_is_decided_before_anything_is_opened() {
    let b = radio();
    let mut pack = tp();
    pack.id = "Not.A.Key";
    assert_eq!(
        get_with(&pack, &b, &tp1a(), &["gain"]).unwrap_err().code(),
        "pack"
    );
    let mut pack = tp();
    pack.minimum = || Some("2.00".to_string());
    assert_eq!(
        get_with(&pack, &b, &tp1a(), &["gain"]).unwrap_err().code(),
        "firmware-below-minimum"
    );
    for keys in [&[][..], &["gain", "gain"][..]] {
        let e = get_with(&tp(), &b, &tp1a(), keys).unwrap_err();
        assert_eq!(e.code(), "live-keys", "{e}");
    }
    let e = get_with(&tp(), &b, &tp1a(), &["volume"]).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    let mut pack = tp();
    pack.protocol = without_usb();
    let e = get_with(&pack, &b, &tp1a(), &["gain"]).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(e.to_string().contains("usb"), "{e}");
    // a model without live machines gets a pack error, never a machine
    let other = Identity {
        model: "TP1B".to_string(),
        ..tp1a()
    };
    assert_eq!(
        get_with(&tp(), &b, &other, &["gain"]).unwrap_err().code(),
        "pack"
    );
    nothing_happened(&b);
}

#[test]
fn a_live_get_on_a_maintenance_radio_fails_on_the_read_path() {
    let b = bench_of(PacketRadio::new(held(), Who::Maintenance));
    let e = get_with(&tp(), &b, &tp1a(), &["gain"]).unwrap_err();
    assert!(
        matches!(inner(&e), DriverError::MachineFailed { session: "live-get", failure } if failure.step == "ident"),
        "{e:?}"
    );
    assert_eq!(b.opens.get(), 1);
    assert_eq!(b.write_frames(), 0);
}

// ------------------------------------------------------------------ live set: the rules before anything opens

#[test]
fn a_packet_live_set_is_a_dry_run_by_default_and_opens_nothing() {
    let b = radio();
    let plan = match set_on(&b, DriverOptions::default(), &pairs()).unwrap() {
        LiveReport::DryRun(p) => p,
        other => panic!("{other:?}"),
    };
    assert_eq!(plan.identity, tp1a());
    let sessions: Vec<(&str, GatePath)> = plan.sessions.iter().map(|s| (s.name, s.path)).collect();
    assert_eq!(
        sessions,
        [
            ("backup", GatePath::Read),
            ("live-get", GatePath::Read),
            ("live-set", GatePath::Write),
            ("live-read-back", GatePath::Read),
        ]
    );
    assert_eq!(plan.missing, ["live flag", "backup directory"]);
    // the stream dry run of the same request lists the same sessions
    let stream = match live::set(
        &tp(),
        &DriverOptions::default(),
        &tp1a(),
        &pairs(),
        &mut crate::FakeOpener::new(vec![]),
        &mut crate::SystemClock,
    )
    .unwrap()
    {
        LiveReport::DryRun(p) => p,
        other => panic!("{other:?}"),
    };
    assert_eq!(stream.sessions, plan.sessions);
    nothing_happened(&b);
    assert_eq!(values(&b), [7, 2]);
}

#[test]
fn a_pack_without_usb_settings_is_a_pack_error_in_a_dry_run_and_a_live_run() {
    let b = radio();
    let d = dir("no-usb");
    let mut pack = tp();
    pack.protocol = without_usb();
    for options in [DriverOptions::default(), live_options(&d)] {
        let e = set_with(&pack, &b, &options, &tp1a(), &pairs()).unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
    }
    nothing_happened(&b);
    assert!(files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_wrong_pack_id_is_a_pack_error_before_anything_is_opened() {
    let b = radio();
    let d = dir("id");
    let mut pack = tp();
    pack.id = "Not.A.Key";
    let e = set_with(&pack, &b, &live_options(&d), &tp1a(), &pairs()).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    nothing_happened(&b);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_firmware_below_the_minimum_is_refused_before_anything_is_opened() {
    let b = radio();
    let d = dir("minimum");
    let mut pack = tp();
    pack.minimum = || Some("2.00".to_string());
    // R10.17: a protocol text with the minimum the hook returns
    let pack = super::declared_tests::matching(pack, &[tp1a()]);
    let e = set_with(&pack, &b, &live_options(&d), &tp1a(), &pairs()).unwrap_err();
    assert_eq!(e.code(), "firmware-below-minimum", "{e}");
    nothing_happened(&b);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn an_empty_or_repeated_request_is_live_keys_before_anything_is_opened() {
    let b = radio();
    let d = dir("keys");
    let e = set_on(&b, live_options(&d), &[]).unwrap_err();
    assert_eq!(e.code(), "live-keys", "{e}");
    let e = set_on(
        &b,
        live_options(&d),
        &[("gain", json!(1)), ("gain", json!(2))],
    )
    .unwrap_err();
    assert_eq!(e.code(), "live-keys", "{e}");
    assert!(e.to_string().contains("gain"), "{e}");
    nothing_happened(&b);
    assert!(files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn an_unknown_key_a_value_the_hooks_cannot_encode_or_another_model_is_a_pack_error() {
    let b = radio();
    let d = dir("encode");
    for pairs in [
        vec![("volume", json!(1))],
        vec![("tone", json!(10))],
        vec![("gain", json!("loud"))],
    ] {
        let e = set_on(&b, live_options(&d), &pairs).unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
    }
    let other = Identity {
        model: "TP1B".to_string(),
        ..tp1a()
    };
    let e = set_with(&tp(), &b, &live_options(&d), &other, &pairs()).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    nothing_happened(&b);
    assert!(files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_live_set_needs_an_existing_backup_directory() {
    let b = radio();
    let d = dir("missing");
    for backup_dir in [None, Some(d.join("nowhere"))] {
        let options = DriverOptions {
            live: true,
            backup_dir,
            ..DriverOptions::default()
        };
        let e = set_on(&b, options, &pairs()).unwrap_err();
        assert_eq!(e.code(), "backup-dir-missing", "{e}");
    }
    nothing_happened(&b);
    fs::remove_dir_all(&d).unwrap();
}

/// The toypacket write-path gate, refusing every batch on the write path.
struct RefuseWrites(GateFn);

impl PathGate for RefuseWrites {
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal> {
        match actions.iter().any(|a| matches!(a, Action::Send(_))) {
            true => Err(Refusal::NotAdmitted {
                path: GatePath::Write,
            }),
            false => self.0.actions(actions),
        }
    }

    fn vendor(&self, request: &VendorRequest) -> Result<GatedVendorRequest, Refusal> {
        self.0.vendor(request)
    }
}

fn refusing_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    let gate = (tp().gate)(path, identity, narrowed)?;
    Ok(match path {
        GatePath::Write => Box::new(RefuseWrites(gate)),
        GatePath::Read => gate,
    })
}

#[test]
fn a_pre_flight_gate_refusal_is_gate_refused_before_any_line_opens() {
    let b = radio();
    let d = dir("preflight");
    let mut pack = tp();
    pack.gate = refusing_gate;
    let e = set_with(&pack, &b, &live_options(&d), &tp1a(), &pairs()).unwrap_err();
    assert!(
        matches!(
            &e,
            DriverError::GateRefused {
                path: GatePath::Write,
                ..
            }
        ),
        "{e:?}"
    );
    nothing_happened(&b);
    assert!(files(&d).is_empty());
    assert_eq!(values(&b), [7, 2]);
    fs::remove_dir_all(&d).unwrap();
}

/// toypacket with a gate session that targets another model (TP1B): toypacket's real write-path gate admits the enter
/// frame of a live set, which carries no target, and refuses its set frames, which target the live model.
struct TpOtherTarget;

impl GatePack for TpOtherTarget {
    const ID: &'static str = TpGate::ID;
    const PROTOCOL: &'static str = TpGate::PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = TpGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TpGate::RESOLVERS;
}

impl DriverPack for TpOtherTarget {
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
}

#[test]
fn a_refused_set_frame_after_enter_is_gate_refused_before_any_line_opens() {
    let mut pack = tp();
    pack.gate = Driver::<TpOtherTarget>::fns().gate;
    // the machine's first batch (the enter frame) passes this gate: only a set frame is refused
    let gate = (pack.gate)(GatePath::Write, &tp1a(), &[]).unwrap();
    for pair in pairs() {
        let pair = std::slice::from_ref(&pair);
        let mut machine = (pack.live_set)(&tp1a(), pair).unwrap();
        gate.actions(machine.start(0)).unwrap();
        let frames = (pack.live_set_frames)(&tp1a(), pair).unwrap();
        assert_eq!(frames.len(), 1);
        for frame in frames {
            gate.actions(vec![Action::Send(frame)]).unwrap_err();
        }
    }
    let b = radio();
    let d = dir("preflight-set-frame");
    let e = set_with(&pack, &b, &live_options(&d), &tp1a(), &pairs()).unwrap_err();
    assert!(
        matches!(
            &e,
            DriverError::GateRefused {
                path: GatePath::Write,
                ..
            }
        ),
        "{e:?}"
    );
    assert_eq!(e.code(), "gate-refused");
    nothing_happened(&b);
    assert!(files(&d).is_empty());
    assert_eq!(values(&b), [7, 2]);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_failing_set_frame_factory_is_pack_before_any_line_opens() {
    fn failing(_: &Identity, _: &[(&str, Value)]) -> Result<Vec<Vec<u8>>, ProtoError> {
        TpGate::live_set_frames(&TpGate::identity(&image("TP1B", "1.01")).unwrap(), &[])
    }
    let mut pack = tp();
    pack.live_set_frames = failing;
    let b = radio();
    let d = dir("preflight-frames-pack");
    let e = set_with(&pack, &b, &live_options(&d), &tp1a(), &pairs()).unwrap_err();
    assert!(matches!(&e, DriverError::Pack(_)), "{e:?}");
    nothing_happened(&b);
    assert!(files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_failing_write_path_gate_factory_is_pack_before_any_line_opens() {
    fn failing(
        path: GatePath,
        identity: &Identity,
        narrowed: &[(&'static str, u64)],
    ) -> Result<GateFn, ProtoError> {
        match path {
            GatePath::Write => {
                Err(TpGate::live_set_frames(&tp1a(), &[("volume", json!(1))]).unwrap_err())
            }
            GatePath::Read => (tp().gate)(path, identity, narrowed),
        }
    }
    let mut pack = tp();
    pack.gate = failing;
    let b = radio();
    let d = dir("preflight-gate-pack");
    let e = set_with(&pack, &b, &live_options(&d), &tp1a(), &pairs()).unwrap_err();
    assert!(matches!(&e, DriverError::Pack(_)), "{e:?}");
    nothing_happened(&b);
    assert!(files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
}

// ------------------------------------------------------------------ live set: the run

#[test]
fn a_packet_live_set_backs_up_records_sets_and_reads_back() {
    let b = radio();
    let d = dir("ok");
    let s = done(set_on(&b, live_options(&d), &pairs()).unwrap());
    assert_eq!(s.identity, tp1a());
    assert_eq!(
        s.old,
        vec![
            ("tone".to_string(), json!(2)),
            ("gain".to_string(), json!(7))
        ]
    );
    assert_eq!(
        s.read_back,
        vec![
            ("tone".to_string(), json!(5)),
            ("gain".to_string(), json!(12))
        ]
    );
    assert_eq!(values(&b), [12, 5]);
    // backup, live-get, live-set, read-back: each on its own line, opened once
    assert_eq!(b.opens.get(), 4);
    assert_eq!(lines_of(&b, "wr_live_set"), [3, 3]);
    assert_eq!(lines_of(&b, "rd_live_get"), [2, 2, 4, 4]);
    assert!(b
        .sent
        .borrow()
        .iter()
        .all(|(line, f)| (f.path == GatePath::Write) == (*line == 3)));
    assert!(b.recvs.borrow().iter().all(|&(_, n)| n == in_buffer()));
    // the backup and its sidecar, and the live record
    assert_eq!(s.sha256, sha256_hex(&held()));
    assert_eq!(fs::read(&s.backup).unwrap(), held());
    assert!(s.sidecar.is_file());
    let name = s.record.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with(&format!("{}-live-", TpGate::ID)), "{name}");
    let record: Value = serde_json::from_str(&fs::read_to_string(&s.record).unwrap()).unwrap();
    assert_eq!(record["backup_sha256"], json!(s.sha256));
    assert_eq!(record["old"], json!([["tone", 2], ["gain", 7]]));
    assert_eq!(record["new"], json!([["tone", 5], ["gain", 12]]));
    assert_eq!(files(&d).len(), 3);
    fs::remove_dir_all(&d).unwrap();
}

struct Never;

impl Interrupt for Never {
    fn interrupted(&mut self) -> bool {
        false
    }
}

struct Always;

impl Interrupt for Always {
    fn interrupted(&mut self) -> bool {
        true
    }
}

#[test]
fn the_interruptible_packet_set_matches_the_plain_one_and_a_raised_handle_ends_it_as_on_streams() {
    let (plain, interrupted) = (dir("plain"), dir("interruptible"));
    let b = radio();
    let want = done(set_on(&b, live_options(&plain), &pairs()).unwrap());
    let c = radio();
    let got = Driver::<TpGate>::new(live_options(&interrupted))
        .live_set_packets_interruptible(
            &tp1a(),
            &pairs(),
            &mut c.clone(),
            &mut c.clock(),
            &mut Never,
        )
        .unwrap();
    let LiveReport::Set(got) = got.report else {
        panic!("{got:?}")
    };
    assert_eq!((got.old, got.read_back), (want.old, want.read_back));
    assert_eq!(c.entries(), b.entries());
    // a model without live-set options takes no interrupt between its sessions: a raised handle ends the packet set
    // as it ends the stream set, with the values set and read back
    let (stream_dir, packet_dir) = (dir("raised-stream"), dir("raised-packet"));
    let p = radio();
    let packet = live::set_packets_interruptible(
        &tp(),
        &live_options(&packet_dir),
        &tp1a(),
        &pairs(),
        &mut p.clone(),
        &mut p.clock(),
        &mut Always,
    )
    .unwrap();
    let s = crate::tests::bench::Bench::new(TcRadio::new(crate::tests::bench::held()));
    let stream = Driver::<TcGate>::new(live_options(&stream_dir))
        .live_set_interruptible(
            &TcGate::identity(&crate::tests::bench::held()).unwrap(),
            &[("volume", json!(7))],
            &mut s.clone(),
            &mut s.clock(),
            &mut Always,
        )
        .unwrap();
    assert!(matches!(packet.report, LiveReport::Set(_)), "{packet:?}");
    assert!(matches!(stream.report, LiveReport::Set(_)), "{stream:?}");
    assert_eq!(packet.detail, stream.detail);
    assert_eq!(values(&p), [12, 5]);
    for d in [plain, interrupted, stream_dir, packet_dir] {
        fs::remove_dir_all(&d).unwrap();
    }
}

// ------------------------------------------------------------------ live set: the refusals after the backup

/// The identity function of a pack table.
type IdentityFn = fn(&[u8]) -> Option<Identity>;

fn unknown(_: &[u8]) -> Option<Identity> {
    None
}

fn other_size(image: &[u8]) -> Option<Identity> {
    TpGate::identity(image).map(|id| Identity {
        size: id.size + 1,
        ..id
    })
}

#[test]
fn a_backup_of_another_radio_ends_the_set_before_any_write_path_frame() {
    let d = dir("identity");
    let cases: [(&str, Vec<u8>, IdentityFn); 4] = [
        ("backup-unknown", held(), unknown),
        ("model-mismatch", image("TP1B", "1.01"), TpGate::identity),
        ("firmware-mismatch", image("TP1A", "1.00"), TpGate::identity),
        ("size-mismatch", held(), other_size),
    ];
    for (code, held, identity) in cases {
        let b = bench_of(PacketRadio::new(held, Who::Normal));
        let mut pack = tp();
        pack.identity = identity;
        let e = set_with(&pack, &b, &live_options(&d), &tp1a(), &pairs()).unwrap_err();
        assert_eq!(e.code(), code, "{e}");
        assert_eq!(b.opens.get(), 1, "{code}: only the backup line");
        assert_eq!(b.write_frames(), 0, "{code}");
        assert!(lines_of(&b, "rd_live_get").is_empty(), "{code}");
        assert_eq!(values(&b), [7, 2], "{code}");
    }
    assert!(files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_different_backup_file_of_the_same_name_ends_the_set_before_any_live_session() {
    let d = dir("exists");
    let stem = format!("{}-{}", TpGate::ID, sha256_hex(&held()));
    fs::write(d.join(format!("{stem}.img")), b"other").unwrap();
    let b = radio();
    let e = set_on(&b, live_options(&d), &pairs()).unwrap_err();
    assert_eq!(e.code(), "backup-exists-different", "{e}");
    assert_eq!(b.opens.get(), 1);
    assert_eq!(b.write_frames(), 0);
    assert!(lines_of(&b, "rd_live_get").is_empty());
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_disconnect_in_the_set_session_is_write_disconnected_without_a_reopen() {
    let d = dir("drop");
    let b = bench_of(PacketRadio::new(held(), Who::Normal).dropping_at_live_set());
    let e = set_on(&b, live_options(&d), &pairs()).unwrap_err();
    assert_eq!(e.code(), "write-disconnected", "{e}");
    assert_eq!(b.opens.get(), 3, "backup, live-get, live-set; no reopen");
    assert_eq!(
        lines_of(&b, "wr_live_set"),
        [3],
        "the first set frame, never sent again"
    );
    assert!(b.sent.borrow().iter().all(|(line, _)| *line <= 3));
    assert_eq!(values(&b), [7, 2]);
    assert!(files(&d).iter().any(|f| f.contains("-live-")));
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_refused_set_answer_is_machine_failed_naming_the_item() {
    let d = dir("set-nak");
    let b = bench_of(PacketRadio::new(held(), Who::Normal).refusing_live_item("gain"));
    let e = set_on(&b, live_options(&d), &pairs()).unwrap_err();
    assert!(
        matches!(inner(&e), DriverError::MachineFailed { session: "live-set", failure } if failure.key.as_deref() == Some("gain")),
        "{e:?}"
    );
    assert_eq!(b.opens.get(), 3, "no read-back line");
    assert_eq!(lines_of(&b, "wr_live_set"), [3, 3]);
    // the item before the refused one stays set; the live record holds its old value
    assert_eq!(values(&b), [7, 5]);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_set_the_radio_did_not_apply_is_a_read_back_mismatch_naming_the_item() {
    let d = dir("unapplied");
    let b = bench_of(PacketRadio::new(held(), Who::Normal).ignoring_live_item("gain"));
    let e = set_on(&b, live_options(&d), &pairs()).unwrap_err();
    assert!(
        matches!(inner(&e), DriverError::LiveReadbackMismatch { key, expected, read } if key == "gain" && *expected == json!(12) && *read == json!(7)),
        "{e:?}"
    );
    assert_eq!(b.opens.get(), 4);
    assert_eq!(lines_of(&b, "wr_live_set"), [3, 3]);
    assert_eq!(lines_of(&b, "rd_live_get"), [2, 2, 4, 4]);
    fs::remove_dir_all(&d).unwrap();
}
