//! Unit tests of the toypacket radio side: the machines against the fake radio through the kit's one session loop
//! (`rigpack_io::run_session` over a session link to the sans-IO fake radio: every `Send` passes the kit's gate of
//! the run's path before the radio sees it), the fake radio, the gate rules, the image
//! policy, the resolver and the driver pack. Data-free: the images are built here from documents.

use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

use rigpack_io::{
    pack_gate, run_session, save_backup, Clock, Control, DriverError, IoError, SessionLink,
    SessionPath,
};
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, Failure, Gate, GatePack, GatePath, GatedFrame, Identity,
    ImagePolicy, Machine, Millis, Outcome, PolicyRefusal, ProtoError, Protocol, Reason, Refinement,
    Refusal, Resolver, Session,
};

use crate::driver::{self, identity, worst_case_stream};
use crate::fake_radio::{Echo, FakeRadio, Fault, FixedStyle, Reply, Who};
use crate::gate::{locked_zones, TpGate};
use crate::image;
use crate::proto::{
    self, announce_message, cmd, entry_message, message, mode, packet, protocol, read_entries,
    read_fixed, read_image, read_sized, write_image, PASSWORD,
};
use crate::seal::{compress, decompress};
use crate::tp_codec;
use rigpack_proto::Mode;

// ---------------------------------------------------------------------------------------------- images

fn doc(zones: Value, channel_name: &str) -> Value {
    json!({
        "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": "1.01"},
        "directory": [
            {"table": "channels", "flags": 0, "record_size": 16},
            {"table": "zones", "flags": 0, "record_size": 20},
            {"table": "settings", "flags": 0, "record_size": 12}],
        "channels": [
            {"freq_khz": 446006, "name": "Home", "mode": "NFM", "power": 2, "dwell_ms": 300},
            {"freq_khz": 145500, "name": "Rel", "mode": "FM", "power": 1, "dwell_ms": 0},
            {"freq_khz": 433500, "name": channel_name, "mode": 7, "power": 3, "dwell_ms": 5000},
            {"freq_khz": 118250, "name": "Air", "mode": "AM", "power": 0, "dwell_ms": 120}],
        "zones": zones,
        "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
    })
}

fn two_zones() -> Value {
    json!([
        {"name": "Local", "members": 3, "first_channel": 0, "locked": false, "depth": 2},
        {"name": "Far", "members": 1, "first_channel": 3, "locked": true, "depth": 8}])
}

/// The image of the fake radio: 172 bytes, the size of the plan. Zone 1 is locked.
fn base() -> Vec<u8> {
    image::encode(&tp_codec(), &doc(two_zones(), "Dor1")).unwrap()
}

/// The same image with another name in channel 2 (inside the writable table area).
fn edited() -> Vec<u8> {
    image::encode(&tp_codec(), &doc(two_zones(), "Dor2")).unwrap()
}

fn with_model(image: &[u8], model: &[u8; 4]) -> Vec<u8> {
    let mut b = image.to_vec();
    b[4..8].copy_from_slice(model);
    b
}

const CHANNELS_AT: usize = 56;
const ZONES_AT: usize = 120;
const LOCKED_ZONE_AT: usize = ZONES_AT + 20;

// ---------------------------------------------------------------------------------------------- a run

#[derive(Debug)]
enum Ev {
    Send(Vec<u8>),
    Act(Action),
}

type Log = Rc<RefCell<Vec<Ev>>>;

/// A run of a machine through `rigpack_io::run_session`: what reached the radio and what the machine emitted, in
/// order, and how the session ended.
struct Run {
    log: Vec<Ev>,
    /// The machine's `Done` or `Failed`; a disconnect's failure for a session the driver ended on a disconnect.
    end: Option<Action>,
    /// The gate's refusal, when the session ended with `gate-refused`.
    refusal: Option<Refusal>,
    /// The code of the error that ended the session, if any.
    code: Option<&'static str>,
}

impl Run {
    fn sent(&self) -> Vec<Vec<u8>> {
        self.log
            .iter()
            .filter_map(|e| match e {
                Ev::Send(f) => Some(f.clone()),
                Ev::Act(_) => None,
            })
            .collect()
    }

    fn end(&self) -> &Action {
        self.end
            .as_ref()
            .unwrap_or_else(|| panic!("the run did not end with an action: {:?}", self.code))
    }

    fn failure(&self) -> &Failure {
        match self.end() {
            Action::Failed(f) => f,
            other => panic!("not failed: {other:?}"),
        }
    }

    fn acts(&self) -> Vec<&Action> {
        self.log
            .iter()
            .filter_map(|e| match e {
                Ev::Act(a) => Some(a),
                Ev::Send(_) => None,
            })
            .collect()
    }
}

/// The identity of the fake radio's image (TP1A).
fn tp1a() -> Identity {
    identity(&base()).unwrap()
}

/// The kit's gate of `path` for a TP1A run: target TP1A, `image_length` 172, `transfer_length` the worst case.
fn gate(path: GatePath) -> Gate<TpGate> {
    pack_gate::<TpGate>(path, &tp1a()).unwrap()
}

/// The image policy of the pack, applied: the only way to an approved image.
fn approve(backup: &[u8], image: Vec<u8>) -> Result<ApprovedImage, ProtoError> {
    Ok(ImagePolicy::<TpGate>::load()?.approve(backup, image)?)
}

/// A machine whose emitted actions other than `Send` are logged (a `Send` is logged when it reaches the radio).
struct Logged<'a> {
    inner: &'a mut dyn Machine,
    log: Log,
}

impl Logged<'_> {
    fn pass(&self, actions: Vec<Action>) -> Vec<Action> {
        let mut log = self.log.borrow_mut();
        for a in &actions {
            if !matches!(a, Action::Send(_)) {
                log.push(Ev::Act(a.clone()));
            }
        }
        actions
    }
}

impl Machine for Logged<'_> {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        let a = self.inner.start(now);
        self.pass(a)
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        let a = self.inner.feed(bytes, now);
        self.pass(a)
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        let a = self.inner.tick(now);
        self.pass(a)
    }
    fn disconnected(&mut self) -> Vec<Action> {
        self.inner.disconnected()
    }
}

/// The sans-IO fake radio as a session link, on a virtual clock: a sent frame reaches the radio 5 ms later, its
/// answer comes back in chunks of `chunk` bytes (0: whole), one chunk per receive; silence lets the clock run to the
/// deadline (a timeout); a radio that went away reports a disconnect.
struct RadioLink<'a> {
    radio: &'a mut FakeRadio,
    chunk: usize,
    now: Millis,
    queue: VecDeque<Vec<u8>>,
    gone: bool,
    receives: usize,
    log: Log,
}

impl SessionLink for RadioLink<'_> {
    fn send(&mut self, frame: GatedFrame) -> rigpack_io::Result<()> {
        let bytes = frame.into_send();
        self.log.borrow_mut().push(Ev::Send(bytes.clone()));
        self.now += 5;
        match self.radio.handle(&bytes) {
            Reply::Packet(p) => {
                let size = if self.chunk == 0 {
                    p.len().max(1)
                } else {
                    self.chunk
                };
                self.queue.extend(p.chunks(size).map(<[u8]>::to_vec));
            }
            Reply::Silence => {}
            Reply::Gone => self.gone = true,
        }
        Ok(())
    }

    fn recv(&mut self, deadline: Millis) -> rigpack_io::Result<Vec<u8>> {
        self.receives += 1;
        assert!(self.receives < 2000, "the run does not end");
        match self.queue.pop_front() {
            Some(bytes) => Ok(bytes),
            None if self.gone => Err(IoError::Disconnected),
            None => {
                self.now = self.now.max(deadline);
                Err(IoError::Timeout)
            }
        }
    }

    fn now(&self) -> Millis {
        self.now
    }

    fn apply(&mut self, _control: Control) -> rigpack_io::Result<()> {
        Ok(())
    }
}

/// A clock nothing waits on (the link's clock moves on its own).
struct NoWait;

impl Clock for NoWait {
    fn sleep(&mut self, _ms: Millis) {}
}

/// A fresh, empty backup directory.
fn backup_dir() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "rigpack-toypacket-radio-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Run `m` against `radio` through `run_session::<P>` on `path` for a TP1A run, the answers in chunks of `chunk`
/// bytes. A write-path run first saves `backup` with the kit's backup save.
fn run_as<P: DriverPack + 'static>(
    m: &mut dyn Machine,
    radio: &mut FakeRadio,
    path: GatePath,
    backup: &[u8],
    chunk: usize,
) -> Run {
    run_as_id::<P>(m, radio, path, backup, chunk, &tp1a())
}

/// [`run_as`] for the identity `id` instead of the plain TP1A.
fn run_as_id<P: DriverPack + 'static>(
    m: &mut dyn Machine,
    radio: &mut FakeRadio,
    path: GatePath,
    backup: &[u8],
    chunk: usize,
    id: &Identity,
) -> Run {
    let log: Log = Rc::default();
    let dir = backup_dir();
    let saved = save_backup::<P>(&dir, id, backup).unwrap();
    let on = match path {
        GatePath::Read => SessionPath::Read,
        GatePath::Write => SessionPath::Write(&saved),
    };
    let mut link = RadioLink {
        radio,
        chunk,
        now: 0,
        queue: VecDeque::new(),
        gone: false,
        receives: 0,
        log: Rc::clone(&log),
    };
    let mut machine = Logged {
        inner: m,
        log: Rc::clone(&log),
    };
    let result = run_session::<P>("run", on, id, &mut machine, &mut link, &mut NoWait);
    drop(link);
    drop(machine);
    fs::remove_dir_all(&dir).unwrap();
    let log = Rc::try_unwrap(log).unwrap().into_inner();
    let frames = log.iter().filter(|e| matches!(e, Ev::Send(_))).count();
    let (end, refusal, code) = match result {
        Ok(e) => {
            assert_eq!(
                e.frames, frames,
                "every frame the session counts reached the radio"
            );
            let end = match e.outcome {
                Ok(o) => Action::Done(o),
                Err(f) => Action::Failed(f),
            };
            (Some(end), None, None)
        }
        Err(e) => {
            let code = e.code();
            match e {
                DriverError::MachineFailed { failure, .. }
                | DriverError::WriteDisconnected { failure } => {
                    (Some(Action::Failed(failure)), None, Some(code))
                }
                DriverError::GateRefused { refusal, .. } => (None, Some(refusal), Some(code)),
                _ => (None, None, Some(code)),
            }
        }
    };
    Run {
        log,
        end,
        refusal,
        code,
    }
}

/// A read-path run with the kit's gate, the answers in chunks of `chunk` bytes.
fn run_with(m: &mut dyn Machine, radio: &mut FakeRadio, chunk: usize) -> Run {
    run_as::<TpGate>(m, radio, GatePath::Read, &base(), chunk)
}

/// A read-path run with the kit's gate.
fn run(m: &mut dyn Machine, radio: &mut FakeRadio) -> Run {
    run_with(m, radio, 0)
}

/// A write-path run with the kit's gate, after the backup `backup` was saved.
fn run_write(m: &mut dyn Machine, radio: &mut FakeRadio, backup: &[u8]) -> Run {
    run_as::<TpGate>(m, radio, GatePath::Write, backup, 0)
}

fn radio(image: Vec<u8>) -> FakeRadio {
    FakeRadio::new(image, Who::Normal)
}

fn write_run(
    backup: Vec<u8>,
    new: Vec<u8>,
    radio_image: Vec<u8>,
    chunk: usize,
) -> (Run, FakeRadio) {
    let mut m = write_image(approve(&backup, new).unwrap()).unwrap();
    let mut r = radio(radio_image);
    let out = run_as::<TpGate>(&mut m, &mut r, GatePath::Write, &backup, chunk);
    (out, r)
}

fn failed(reason: Reason, step: &str, address: Option<u32>) -> Action {
    Action::Failed(Failure {
        reason,
        step: step.to_string(),
        address,
        key: None,
    })
}

/// A good answer to `command` with `body`.
fn ans(command: u16, body: &[u8]) -> Vec<u8> {
    proto::answer(command, proto::STATUS_OK, body)
}

/// The payload of a request frame.
fn payload(frame: &[u8]) -> &[u8] {
    &frame[3..frame.len() - 1]
}

// ---------------------------------------------------------------------------------------------- machines

#[test]
fn the_fake_image_has_the_size_of_the_plan() {
    assert_eq!(base().len(), protocol().block_plan().unwrap().image_size);
    assert_eq!(edited().len(), 172);
    assert_ne!(base(), edited());
}

#[test]
fn a_read_returns_the_image_and_emits_no_configure() {
    for chunk in [0, 1] {
        let image = base();
        let mut m = read_image().unwrap();
        let mut r = radio(image.clone());
        let out = run_with(&mut m, &mut r, chunk);
        assert_eq!(out.end(), &Action::Done(Outcome::Image(image.clone())));
        assert!(out
            .acts()
            .iter()
            .all(|a| !matches!(a, Action::Configure(_))));
        // enter, ident, three blocks, leave
        assert_eq!(out.sent().len(), 6);
        assert!(!r.entered());
        let progress: Vec<_> = out
            .acts()
            .into_iter()
            .filter_map(|a| match a {
                Action::Progress { step, done, total } => Some((step.as_str(), *done, *total)),
                _ => None,
            })
            .collect();
        assert_eq!(
            progress,
            vec![
                ("read_block", 1, 3),
                ("read_block", 2, 3),
                ("read_block", 3, 3)
            ]
        );
    }
    // the first action of the machine is a Send, with its Wait: no Configure without a serial transport
    let first = read_image().unwrap().start(0);
    assert!(matches!(first[0], Action::Send(_)) && matches!(first[1], Action::Wait(_)));
}

#[test]
fn the_machines_have_no_serial_transport_but_the_protocol_has_usb_settings() {
    let p: &Protocol = protocol();
    assert!(p.transport.is_none());
    let usb = p.usb().expect("usb settings");
    assert_eq!((usb.endpoint_out, usb.endpoint_in), (0x02, 0x82));
    assert_eq!(usb.observed_endpoint_in, Some(0x83));
    assert_ne!(usb.observed_endpoint_in, Some(usb.endpoint_in));
}

#[test]
fn the_usb_table_has_the_primary_row_and_a_composite_variant() {
    let usb = protocol().usb().expect("usb settings");
    let primary = usb.layout(usb.device.product_id).unwrap();
    assert_eq!(primary.interface, 0);
    let row = usb.layout(51967).expect("a made-up second product id");
    assert_ne!(row.interface, 0);
    assert_ne!(row.endpoint_out, usb.endpoint_out);
    assert_ne!(row.endpoint_in, usb.endpoint_in);
    assert!(usb.layout(1).is_none());
    assert_eq!(usb.product_ids().len(), 2);
}

#[test]
fn entries_are_read_by_table_and_entry_id() {
    let image = base();
    let mut m = read_entries(&[(1, 0), (2, 1), (3, 0)]).unwrap();
    let out = run(&mut m, &mut radio(image.clone()));
    let want = |at: usize, n: usize| Value::from(proto::hex(&image[at..at + n]));
    let Action::Done(Outcome::Values(v)) = out.end() else {
        panic!("{:?}", out.end())
    };
    assert_eq!(
        v,
        &vec![
            ("1/0".to_string(), want(CHANNELS_AT, 16)),
            ("2/1".to_string(), want(LOCKED_ZONE_AT, 20)),
            ("3/0".to_string(), want(160, 12)),
        ]
    );
    // an entry the radio does not hold is refused
    let mut m = read_entries(&[(1, 9)]).unwrap();
    let out = run(&mut m, &mut radio(image.clone()));
    let f = out.failure();
    assert_eq!(
        (f.reason, f.step.as_str(), f.key.as_deref()),
        (Reason::Nak, "read_entry", Some("1/9"))
    );
    // a table id outside the range of the rule is refused by the gate; the entry frame never reaches the radio
    let mut m = read_entries(&[(9, 0)]).unwrap();
    let out = run(&mut m, &mut radio(image));
    assert_eq!(
        out.refusal,
        Some(Refusal::NotAdmitted {
            path: GatePath::Read
        })
    );
    assert_eq!(out.sent().len(), 2);
    let mut m = read_entries(&[]).unwrap();
    let out = run(&mut m, &mut radio(base()));
    assert_eq!(out.end(), &Action::Done(Outcome::Values(vec![])));
}

#[test]
fn a_write_installs_the_approved_image_after_a_backup_and_an_announce() {
    for chunk in [0, 1] {
        let (backup, new) = (base(), edited());
        let (out, r) = write_run(backup.clone(), new.clone(), backup.clone(), chunk);
        assert_eq!(
            out.end(),
            &Action::Done(Outcome::Completed),
            "{:?}",
            out.refusal
        );
        assert_eq!(r.image(), &new[..]);
        // SaveBackup is the radio's previous image, and comes before the announce and every write frame
        let stream = compress(&new);
        let pos = |f: &dyn Fn(&Ev) -> bool| out.log.iter().position(f).unwrap();
        let saved = pos(&|e| matches!(e, Ev::Act(Action::SaveBackup(b)) if b == &backup));
        let announce = pos(
            &|e| matches!(e, Ev::Send(f) if f == &announce_message(stream.len() as u32, new.len() as u32)),
        );
        let first_write =
            pos(&|e| matches!(e, Ev::Send(f) if payload(f)[..2] == cmd::WRITE.to_be_bytes()));
        assert!(saved < announce && announce < first_write);
        // the blocks tile [0, transfer length) and the stream they carry decompresses to the image
        let mut next = 0;
        let mut got = Vec::new();
        for f in out.sent() {
            let p = payload(&f);
            if p[..2] != cmd::WRITE.to_be_bytes() {
                continue;
            }
            let (a, l) = (
                usize::from(u16::from_be_bytes([p[4], p[5]])),
                usize::from(u16::from_be_bytes([p[6], p[7]])),
            );
            assert_eq!(a, next, "no gap and no overlap");
            assert!(a + l <= stream.len(), "inside the announced length");
            assert!(l <= 64 && l == p.len() - 8);
            got.extend_from_slice(&p[8..]);
            next = a + l;
        }
        assert_eq!(next, stream.len());
        assert_eq!(decompress(&got, new.len()).unwrap(), new);
        // enter, ident, three backup blocks, announce, the stream, leave
        assert_eq!(out.sent().len(), 2 + 3 + 1 + stream.len().div_ceil(64) + 1);
    }
}

#[test]
fn a_commit_flips_and_rewrites_the_declared_bytes_only_when_asked_to() {
    let (backup, new) = (base(), edited());
    let mut m = write_image(approve(&backup, new.clone()).unwrap()).unwrap();
    let mut r = radio(backup.clone())
        .flip_at_commit(100, 0x05)
        .rewrite_at_commit(120, 2);
    let out = run_as::<TpGate>(&mut m, &mut r, GatePath::Write, &backup, 0);
    assert_eq!(out.end(), &Action::Done(Outcome::Completed));
    let mut want = new.clone();
    want[100] ^= 0x05;
    want[120] = want[120].wrapping_add(1);
    want[121] = want[121].wrapping_add(1);
    assert_eq!(r.image(), &want[..]);
    // without the injections the radio installs the image as it is
    let (_, plain) = write_run(backup.clone(), new.clone(), backup, 0);
    assert_eq!(plain.image(), &new[..]);
}

#[test]
fn a_changed_backup_ends_the_write_before_any_write_frame() {
    let backup = base();
    let mut other = backup.clone();
    other[CHANNELS_AT + 70 - 16] ^= 0x55; // inside the table area, in the second read block
    let (out, r) = write_run(backup.clone(), edited(), other, 0);
    let f = out.failure();
    assert_eq!(
        (f.reason, f.step.as_str(), f.address),
        (Reason::UnexpectedAnswer, "read_block", Some(64))
    );
    assert!(out
        .sent()
        .iter()
        .all(|f| payload(f)[..2] != cmd::ANNOUNCE.to_be_bytes()
            && payload(f)[..2] != cmd::WRITE.to_be_bytes()));
    assert!(!out
        .acts()
        .iter()
        .any(|a| matches!(a, Action::SaveBackup(_))));
    assert_eq!(
        r.image(),
        &{
            let mut b = backup;
            b[CHANNELS_AT + 70 - 16] ^= 0x55;
            b
        }[..]
    );
}

#[test]
fn an_image_of_another_size_ends_the_write_before_anything_is_sent() {
    let small = image::encode(&tp_codec(), &{
        let mut d = doc(two_zones(), "Dor1");
        d["zones"] = json!([]);
        d["channels"] = json!([]);
        d
    })
    .unwrap();
    assert_ne!(small.len(), 172);
    let mut m = write_image(approve(&small, small.clone()).unwrap()).unwrap();
    let out = run_write(&mut m, &mut radio(base()), &small);
    assert!(out.sent().is_empty());
    assert_eq!(out.failure().reason, Reason::ImageSize);
    assert_eq!(out.failure().step, "image_size");
}

#[test]
fn a_maintenance_identity_ends_every_machine_at_the_ident_step() {
    let maintenance = with_model(&base(), b"TPMT");
    let (enter, ident) = (
        message(
            cmd::ENTER,
            mode::PROGRAMMING,
            0,
            PASSWORD.len() as u16,
            PASSWORD,
        ),
        message(cmd::IDENT, mode::NORMAL, 0, 0, &[]),
    );
    let machines: Vec<(Box<dyn Machine>, GatePath)> = vec![
        (Box::new(read_image().unwrap()), GatePath::Read),
        (Box::new(read_entries(&[(1, 0)]).unwrap()), GatePath::Read),
        (
            Box::new(
                write_image(approve(&maintenance, with_model(&edited(), b"TPMT")).unwrap())
                    .unwrap(),
            ),
            GatePath::Write,
        ),
    ];
    for (mut m, path) in machines {
        let mut r = FakeRadio::new(maintenance.clone(), Who::Maintenance);
        let out = run_as::<TpGate>(&mut *m, &mut r, path, &maintenance, 0);
        assert_eq!(out.end(), &failed(Reason::UnexpectedAnswer, "ident", None));
        assert_eq!(out.sent(), vec![enter.clone(), ident.clone()]);
    }
}

#[test]
fn the_identify_machine_enters_reads_the_ident_and_leaves_with_the_identity_of_the_image() {
    let mut m = proto::identify().unwrap();
    let mut r = FakeRadio::new(base(), Who::Normal);
    let out = run(&mut m, &mut r);
    assert_eq!(
        out.end(),
        &Action::Done(Outcome::Identity(identity(&base()).unwrap()))
    );
    assert_eq!(out.sent().len(), 3, "enter, ident, leave");
    assert!(!r.entered(), "the radio left programming mode");
    let mut m = TpGate::identify_machine().unwrap();
    let out = run(&mut *m, &mut FakeRadio::new(base(), Who::Normal));
    assert!(matches!(out.end(), Action::Done(Outcome::Identity(_))));
}

#[test]
fn the_identify_machine_of_a_maintenance_radio_stops_after_the_ident() {
    let maintenance = with_model(&base(), b"TPMT");
    let mut m = proto::identify().unwrap();
    let mut r = FakeRadio::new(maintenance.clone(), Who::Maintenance);
    let out = run_as::<TpGate>(&mut m, &mut r, GatePath::Read, &maintenance, 0);
    assert_eq!(out.end(), &failed(Reason::UnexpectedAnswer, "ident", None));
    assert_eq!(out.sent().len(), 2, "enter and ident only");
    // a normal class with a model code the spec does not list is refused the same way
    let unknown = with_model(&base(), b"ZZZZ");
    let mut m = proto::identify().unwrap();
    let mut r = FakeRadio::new(unknown.clone(), Who::Normal);
    let out = run_as::<TpGate>(&mut m, &mut r, GatePath::Read, &unknown, 0);
    assert_eq!(out.end(), &failed(Reason::UnexpectedAnswer, "ident", None));
}

#[test]
fn a_wrong_password_ends_in_a_refusal_at_the_enter_step() {
    let mut m = read_image().unwrap();
    let mut r = FakeRadio::with_password(base(), Who::Normal, b"other");
    let out = run(&mut m, &mut r);
    assert_eq!(out.end(), &failed(Reason::Nak, "enter", None));
    assert_eq!(out.sent().len(), 1);
}

#[test]
fn every_injected_error_ends_in_its_reason_and_step_and_nothing_is_sent_after_it() {
    // packet 0 enter, 1 ident, 2 block at 0, 3 block at 64
    let cases = [
        (Fault::NoAnswer(3), Reason::Timeout),
        (Fault::ShortAnswer(3), Reason::ShortAnswer),
        (Fault::BadChecksum(3), Reason::Checksum),
        (Fault::Nak(3), Reason::Nak),
        (Fault::Disconnect(3), Reason::Disconnected),
    ];
    for (fault, reason) in cases {
        for chunk in [0, 1] {
            let mut m = read_image().unwrap();
            let mut r = radio(base()).with_fault(fault);
            let out = run_with(&mut m, &mut r, chunk);
            assert_eq!(
                out.end(),
                &failed(reason, "read_block", Some(64)),
                "{fault:?}"
            );
            assert_eq!(out.sent().len(), 4, "{fault:?}: no Send after the failure");
        }
    }
    // an error at the ident step names that step
    let mut m = read_image().unwrap();
    let out = run(&mut m, &mut radio(base()).with_fault(Fault::Nak(1)));
    assert_eq!(out.end(), &failed(Reason::Nak, "ident", None));
    // a complete answer of the wrong form
    let mut m = read_image().unwrap();
    let mut r = radio(base());
    let mut actions = m.start(0);
    assert!(matches!(actions[0], Action::Send(_)));
    actions = m.feed(&packet(&[1, 2, 3, 4]), 1);
    assert!(
        matches!(actions.last(), Some(Action::Failed(f)) if f.reason == Reason::UnexpectedAnswer)
    );
    assert!(m.feed(&[0], 2).is_empty() && m.tick(99_999).is_empty());
    assert_eq!(r.handle(&[0]), Reply::Silence);
}

#[test]
fn the_answer_check_names_each_kind_of_refusal() {
    use rigpack_proto::AnswerError::{Checksum, Nak, Unexpected};
    let ok = ans(cmd::IDENT, &[1, 2]);
    assert_eq!(proto::check_answer(cmd::IDENT, &ok), Ok(&[1u8, 2][..]));
    assert_eq!(proto::check_answer(cmd::READ, &ok), Err(Unexpected));
    assert_eq!(proto::check_answer(cmd::IDENT, &ok[..5]), Err(Unexpected));
    let mut bad = ok.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(proto::check_answer(cmd::IDENT, &bad), Err(Checksum));
    let mut sync = ok.clone();
    sync[0] = 0;
    let n = sync.len() - 1;
    sync[n] = sync[..n].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    assert_eq!(proto::check_answer(cmd::IDENT, &sync), Err(Unexpected));
    assert_eq!(
        proto::check_answer(cmd::IDENT, &ans(cmd::IDENT, &[])),
        Ok(&[][..])
    );
    let nak = proto::answer(cmd::IDENT, proto::STATUS_NAK, &[]);
    assert_eq!(proto::check_answer(cmd::IDENT, &nak), Err(Nak));
    let odd = proto::answer(cmd::IDENT, 0x33, &[]);
    assert_eq!(proto::check_answer(cmd::IDENT, &odd), Err(Unexpected));
    // the ident body must have the class and 12 bytes
    let mut m = read_image().unwrap();
    m.start(0);
    m.feed(&ans(cmd::ENTER, &[]), 1);
    let a = m.feed(&ans(cmd::IDENT, &[1, 2, 3]), 2);
    assert!(
        matches!(a.last(), Some(Action::Failed(f)) if f.reason == Reason::UnexpectedAnswer && f.step == "ident")
    );
}

#[test]
fn wrong_bodies_of_the_other_answers_are_refused() {
    let drive = |m: &mut dyn Machine, replies: &[Vec<u8>]| -> Action {
        let mut a = m.start(0);
        for (i, r) in replies.iter().enumerate() {
            a = m.feed(r, i as u64 + 1);
        }
        a.pop().unwrap()
    };
    let head = [ans(cmd::ENTER, &[]), ident_good()];
    let bad = |a: &Action, step: &str| {
        assert!(
            matches!(a, Action::Failed(f) if f.reason == Reason::UnexpectedAnswer && f.step == step),
            "{a:?}"
        );
    };
    // a block answer of the wrong address, of the wrong length
    let mut r = head.to_vec();
    r.push(ans(cmd::READ, &[0, 1, 0, 64]));
    bad(&drive(&mut read_image().unwrap(), &r), "read_block");
    let mut r = head.to_vec();
    r.push(ans(cmd::READ, &[0, 0, 0, 64, 1, 2]));
    bad(&drive(&mut read_image().unwrap(), &r), "read_block");
    // an entry answer that names another record, or has a wrong size byte
    let mut r = head.to_vec();
    r.push(ans(cmd::READ_ENTRY, &[2, 0, 0, 1, 7]));
    bad(
        &drive(&mut read_entries(&[(1, 0)]).unwrap(), &r),
        "read_entry",
    );
    let mut r = head.to_vec();
    r.push(ans(cmd::READ_ENTRY, &[1, 0, 0, 3, 7]));
    bad(
        &drive(&mut read_entries(&[(1, 0)]).unwrap(), &r),
        "read_entry",
    );
    let mut r = head.to_vec();
    r.push(ans(cmd::READ_ENTRY, &[1]));
    bad(
        &drive(&mut read_entries(&[(1, 0)]).unwrap(), &r),
        "read_entry",
    );
    // a leave answer with a body
    let mut r = head.to_vec();
    r.push(ans(cmd::READ_ENTRY, &[1, 0, 0, 1, 7]));
    r.push(ans(cmd::LEAVE, &[1]));
    bad(&drive(&mut read_entries(&[(1, 0)]).unwrap(), &r), "leave");
    // an announce answer with a body, a write answer with another address
    let mut m = write_image(approve(&base(), edited()).unwrap()).unwrap();
    let image = base();
    let mut r = head.to_vec();
    for a in [0usize, 64, 128] {
        let n = 64.min(172 - a);
        let mut body = vec![(a >> 8) as u8, a as u8, 0, n as u8];
        body.extend_from_slice(&image[a..a + n]);
        r.push(ans(cmd::READ, &body));
    }
    let mut with_body = r.clone();
    with_body.push(ans(cmd::ANNOUNCE, &[9]));
    bad(&drive(&mut m, &with_body), "announce");
    let mut m = write_image(approve(&base(), edited()).unwrap()).unwrap();
    r.push(ans(cmd::ANNOUNCE, &[]));
    r.push(ans(cmd::WRITE, &[0, 1, 0, 1]));
    bad(&drive(&mut m, &r), "write_block");
}

fn ident_good() -> Vec<u8> {
    let mut body = vec![proto::CLASS_NORMAL];
    body.extend_from_slice(&base()[4..16]);
    ans(cmd::IDENT, &body)
}

// ---------------------------------------------------------------------------------------------- fake radio

#[test]
fn the_fake_radio_needs_the_password_and_the_programming_mode() {
    let enter = |md: u8, pw: &[u8]| message(cmd::ENTER, md, 0, pw.len() as u16, pw);
    let mut r = radio(base());
    // nothing works before the enter
    for f in [
        message(cmd::IDENT, mode::NORMAL, 0, 0, &[]),
        message(cmd::READ, mode::NORMAL, 0, 8, &[]),
        entry_message(1, 0),
        announce_message(10, 10),
        message(cmd::WRITE, mode::NORMAL, 0, 1, &[1]),
        message(cmd::LEAVE, mode::NORMAL, 0, 0, &[]),
        message(cmd::CLOCK, mode::NORMAL, 5, 0, &[]),
    ] {
        let Reply::Packet(a) = r.handle(&f) else {
            panic!()
        };
        assert_eq!(payload(&a)[3], proto::STATUS_NAK);
    }
    assert!(!r.entered());
    // a wrong password and the maintenance mode are refused
    for f in [
        enter(mode::PROGRAMMING, b"nope"),
        enter(mode::MAINTENANCE, PASSWORD),
        enter(mode::PROGRAMMING, b""),
    ] {
        let Reply::Packet(a) = r.handle(&f) else {
            panic!()
        };
        assert_eq!(payload(&a)[3], proto::STATUS_NAK);
        assert!(!r.entered());
    }
    let Reply::Packet(a) = r.handle(&enter(mode::PROGRAMMING, PASSWORD)) else {
        panic!()
    };
    assert_eq!(payload(&a)[3], proto::STATUS_OK);
    assert!(r.entered());
    assert_eq!(r.packets(), 7 + 3 + 1);
}

#[test]
fn the_maintenance_identity_answers_the_ident_with_the_maintenance_class() {
    for (who, class) in [
        (Who::Normal, proto::CLASS_NORMAL),
        (Who::Maintenance, proto::CLASS_MAINTENANCE),
    ] {
        let mut r = FakeRadio::new(with_model(&base(), b"TPMT"), who);
        r.handle(&message(cmd::ENTER, mode::PROGRAMMING, 0, 6, PASSWORD));
        let Reply::Packet(a) = r.handle(&message(cmd::IDENT, mode::NORMAL, 0, 0, &[])) else {
            panic!()
        };
        let body = &payload(&a)[4..];
        assert_eq!(body[0], class);
        assert_eq!(&body[1..5], b"TPMT");
        assert_eq!(&body[5..], &base()[8..16]);
    }
}

fn entered() -> FakeRadio {
    let mut r = radio(base());
    r.handle(&message(cmd::ENTER, mode::PROGRAMMING, 0, 6, PASSWORD));
    r
}

fn status(r: &mut FakeRadio, frame: &[u8]) -> Option<u8> {
    match r.handle(frame) {
        Reply::Packet(a) => Some(payload(&a)[3]),
        _ => None,
    }
}

#[test]
fn a_stream_that_is_short_or_longer_than_announced_is_not_installed() {
    let new = edited();
    let stream = compress(&new);
    let (t, i) = (stream.len() as u32, new.len() as u32);
    let blocks: Vec<(usize, Vec<u8>)> = (0..stream.len())
        .step_by(64)
        .map(|a| (a, stream[a..(a + 64).min(stream.len())].to_vec()))
        .collect();
    let send = |r: &mut FakeRadio, blocks: &[(usize, Vec<u8>)]| {
        for (a, d) in blocks {
            assert_eq!(
                status(
                    r,
                    &message(cmd::WRITE, mode::NORMAL, *a as u16, d.len() as u16, d)
                ),
                Some(0)
            );
        }
    };
    let leave = message(cmd::LEAVE, mode::NORMAL, 0, 0, &[]);
    // exact: installed
    let mut r = entered();
    assert_eq!(status(&mut r, &announce_message(t, i)), Some(0));
    send(&mut r, &blocks);
    assert_eq!(status(&mut r, &leave), Some(0));
    assert_eq!(r.image(), &new[..]);
    assert!(!r.entered());
    // short: one block missing
    let mut r = entered();
    status(&mut r, &announce_message(t, i));
    send(&mut r, &blocks[..blocks.len() - 1]);
    assert_eq!(status(&mut r, &leave), Some(proto::STATUS_NAK));
    assert_eq!(r.image(), &base()[..]);
    // longer: a block beyond the announced length is refused, so is the announce of another image length
    let mut r = entered();
    status(&mut r, &announce_message(t - 1, i));
    let last = &blocks[blocks.len() - 1];
    assert_eq!(
        status(
            &mut r,
            &message(
                cmd::WRITE,
                mode::NORMAL,
                last.0 as u16,
                last.1.len() as u16,
                &last.1
            )
        ),
        Some(proto::STATUS_NAK)
    );
    let mut r = entered();
    status(&mut r, &announce_message(t, i + 1));
    send(&mut r, &blocks);
    assert_eq!(status(&mut r, &leave), Some(proto::STATUS_NAK));
    assert_eq!(r.image(), &base()[..]);
    // a write without an announce, an empty announce, a block of length zero
    let mut r = entered();
    assert_eq!(
        status(&mut r, &message(cmd::WRITE, mode::NORMAL, 0, 1, &[1])),
        Some(proto::STATUS_NAK)
    );
    assert_eq!(
        status(&mut r, &announce_message(0, 5)),
        Some(proto::STATUS_NAK)
    );
    assert_eq!(
        status(&mut r, &announce_message(5, 0)),
        Some(proto::STATUS_NAK)
    );
    status(&mut r, &announce_message(5, 5));
    assert_eq!(
        status(&mut r, &message(cmd::WRITE, mode::NORMAL, 0, 0, &[])),
        Some(proto::STATUS_NAK)
    );
    // a stream that is not a stream: the leave is refused
    status(&mut r, &message(cmd::WRITE, mode::NORMAL, 0, 5, &[0xFF; 5]));
    assert_eq!(status(&mut r, &leave), Some(proto::STATUS_NAK));
}

#[test]
fn the_remaining_commands_and_malformed_packets() {
    let mut r = entered();
    // reads outside the image, and of length zero
    assert_eq!(
        status(&mut r, &message(cmd::READ, mode::NORMAL, 170, 8, &[])),
        Some(proto::STATUS_NAK)
    );
    assert_eq!(
        status(&mut r, &message(cmd::READ, mode::NORMAL, 0, 0, &[])),
        Some(proto::STATUS_NAK)
    );
    assert_eq!(
        status(&mut r, &message(cmd::READ, mode::NORMAL, 0, 8, &[])),
        Some(0)
    );
    // entries: a table, an entry beyond the count
    assert_eq!(status(&mut r, &entry_message(3, 0)), Some(0));
    assert_eq!(
        status(&mut r, &entry_message(3, 1)),
        Some(proto::STATUS_NAK)
    );
    // the clock, within a day and beyond
    assert_eq!(
        status(&mut r, &message(cmd::CLOCK, mode::NORMAL, 1439, 0, &[])),
        Some(0)
    );
    assert_eq!(r.clock(), Some(1439));
    assert_eq!(
        status(&mut r, &message(cmd::CLOCK, mode::NORMAL, 1440, 0, &[])),
        Some(proto::STATUS_NAK)
    );
    // another selector, an unknown command, a leave with the unsafe mode, a write of an inconsistent length
    let mut odd = message(cmd::READ, mode::NORMAL, 0, 8, &[]);
    odd[5] = 0x7B;
    let n = odd.len() - 1;
    odd[n] = odd[..n].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    assert_eq!(status(&mut r, &odd), Some(proto::STATUS_NAK));
    assert_eq!(
        status(&mut r, &message(0x5999, mode::NORMAL, 0, 0, &[])),
        Some(proto::STATUS_NAK)
    );
    assert_eq!(
        status(&mut r, &message(cmd::LEAVE, mode::UNSAFE_LEAVE, 0, 0, &[])),
        Some(proto::STATUS_NAK)
    );
    assert!(r.entered());
    status(&mut r, &announce_message(20, 20));
    assert_eq!(
        status(&mut r, &message(cmd::WRITE, mode::NORMAL, 0, 4, &[1, 2, 3])),
        Some(proto::STATUS_NAK)
    );
    // a leave without a transfer
    assert_eq!(
        status(&mut r, &message(cmd::LEAVE, mode::NORMAL, 0, 0, &[])),
        Some(proto::STATUS_NAK)
    );
    // malformed packets get no answer: short, wrong sync, wrong length, wrong checksum
    let good = message(cmd::IDENT, mode::NORMAL, 0, 0, &[]);
    let mut sync = good.clone();
    sync[0] = 0;
    let mut length = good.clone();
    length[2] += 1;
    let mut sum = good.clone();
    *sum.last_mut().unwrap() ^= 1;
    for f in [&good[..5], &sync[..], &length[..], &sum[..]] {
        assert_eq!(r.handle(f), Reply::Silence);
    }
    // a directory the fake cannot read: an entry request is refused
    let mut broken = FakeRadio::new(vec![0; 10], Who::Normal);
    broken.handle(&message(cmd::ENTER, mode::PROGRAMMING, 0, 6, PASSWORD));
    assert_eq!(
        status(&mut broken, &entry_message(1, 0)),
        Some(proto::STATUS_NAK)
    );
    // a table that does not fit its image
    let mut tall = base();
    tall[32 + 2] = 0xFF;
    tall[32 + 3] = 0xFF;
    let mut broken = FakeRadio::new(tall, Who::Normal);
    broken.handle(&message(cmd::ENTER, mode::PROGRAMMING, 0, 6, PASSWORD));
    assert_eq!(
        status(&mut broken, &entry_message(1, 0)),
        Some(proto::STATUS_NAK)
    );
}

// ---------------------------------------------------------------------------------------------- gate

fn denied(r: Result<rigpack_proto::GatedFrame, Refusal>) -> String {
    match r {
        Err(Refusal::Denied { deny }) => deny,
        other => panic!("not denied: {:?}", other.map(|g| g.entry().to_string())),
    }
}

#[test]
fn the_rules_load_on_both_paths_and_admit_every_frame_of_the_machines_by_the_expected_entry() {
    for path in [GatePath::Read, GatePath::Write] {
        Gate::<TpGate>::new(path, &Session::default()).unwrap();
    }
    rigpack_proto::ImagePolicy::<TpGate>::load().unwrap();
    // reads
    let out = run(&mut read_image().unwrap(), &mut radio(base()));
    let entries: Vec<String> = out
        .sent()
        .iter()
        .map(|f| gate(GatePath::Read).check(f).unwrap().entry().to_string())
        .collect();
    assert_eq!(
        entries,
        ["rd_enter", "rd_ident", "rd_block", "rd_block", "rd_block", "rd_leave"]
    );
    let out = run(&mut read_entries(&[(1, 0)]).unwrap(), &mut radio(base()));
    let entries: Vec<String> = out
        .sent()
        .iter()
        .map(|f| gate(GatePath::Read).check(f).unwrap().entry().to_string())
        .collect();
    assert_eq!(entries, ["rd_enter", "rd_ident", "rd_entry", "rd_leave"]);
    // writes: the write path admits the read path's entries too
    let (out, _) = write_run(base(), edited(), base(), 0);
    let g = gate(GatePath::Write);
    let entries: Vec<String> = out
        .sent()
        .iter()
        .map(|f| g.check(f).unwrap().entry().to_string())
        .collect();
    assert_eq!(
        &entries[..6],
        [
            "rd_enter",
            "rd_ident",
            "rd_block",
            "rd_block",
            "rd_block",
            "wr_announce"
        ]
    );
    assert!(entries[6..entries.len() - 1]
        .iter()
        .all(|e| e == "wr_block"));
    assert_eq!(entries.last().unwrap(), "rd_leave");
}

#[test]
fn the_maintenance_enter_and_the_unsafe_leave_are_denied_on_both_paths() {
    for path in [GatePath::Read, GatePath::Write] {
        let g = gate(path);
        for md in [mode::MAINTENANCE, mode::NORMAL, 0x01, 0xFF] {
            let f = message(cmd::ENTER, md, 0, 6, PASSWORD);
            assert_eq!(denied(g.check(&f)), "dn_enter_other", "{path:?} {md:#x}");
        }
        assert_eq!(
            denied(g.check(&message(cmd::LEAVE, mode::UNSAFE_LEAVE, 0, 0, &[]))),
            "dn_leave_unsafe"
        );
        // the programming-mode enter is the one the deny entry lets through
        assert_eq!(
            g.check(&message(cmd::ENTER, mode::PROGRAMMING, 0, 6, PASSWORD))
                .unwrap()
                .entry(),
            "rd_enter"
        );
    }
}

fn listed(cmd_: u16, md: u8) -> bool {
    matches!(
        (cmd_, md),
        (cmd::ENTER, mode::PROGRAMMING)
            | (
                cmd::IDENT | cmd::LEAVE | cmd::FILE_COUNT | cmd::FILE_ENTRY | cmd::FILE_CLOSE,
                mode::NORMAL
            )
    )
}

#[test]
fn every_command_the_protocol_does_not_list_is_refused_on_the_read_path() {
    let read = gate(GatePath::Read);
    let write = gate(GatePath::Write);
    let mut checked = 0;
    // every command code with the two common mode values, and every mode value with the listed commands
    let pairs = (0..=u16::MAX)
        .flat_map(|c| [(c, mode::NORMAL), (c, mode::PROGRAMMING)])
        .chain(
            [
                cmd::ENTER,
                cmd::LEAVE,
                cmd::IDENT,
                cmd::READ,
                cmd::READ_ENTRY,
                cmd::ANNOUNCE,
                cmd::WRITE,
                cmd::CLOCK,
            ]
            .into_iter()
            .flat_map(|c| (0..=255u8).map(move |m| (c, m))),
        );
    for (c, md) in pairs {
        let f = message(c, md, 0, 0, &[]);
        let got = read.check(&f);
        assert_eq!(got.is_ok(), listed(c, md), "read {c:#06x} {md:#04x}");
        if c == cmd::ENTER && md != mode::PROGRAMMING {
            assert_eq!(denied(got), "dn_enter_other");
        }
        // the write path admits what the read path admits; of the rest only the write set's own forms
        if listed(c, md) {
            assert!(write.check(&f).is_ok());
        } else if c != cmd::CLOCK {
            assert!(write.check(&f).is_err(), "write {c:#06x} {md:#04x}");
        }
        checked += 1;
    }
    assert!(checked > 130_000);
    // every write-set form is refused on the read path
    let stream_block = message(cmd::WRITE, mode::NORMAL, 0, 4, &[1, 2, 3, 4]);
    let announce = announce_message(10, 20);
    let clock = message(cmd::CLOCK, mode::NORMAL, 100, 0, &[]);
    for f in [&stream_block, &announce, &clock] {
        assert_eq!(
            read.check(f).err(),
            Some(Refusal::NotAdmitted {
                path: GatePath::Read
            })
        );
        assert!(write_gate_admits(f));
    }
}

/// The gate of `path` for a session other than the driver's: the opt-ins, the target, `image_length` 172 and, when
/// given, `transfer_length`. Built with the gate's own constructor.
fn session_gate(
    path: GatePath,
    opt_ins: &[&str],
    target: Option<&str>,
    transfer_length: Option<u64>,
) -> Result<Gate<TpGate>, ProtoError> {
    let mut bounds = vec![(crate::proto::IMAGE_LENGTH, 172u64)];
    bounds.extend(transfer_length.map(|t| (crate::proto::TRANSFER_LENGTH, t)));
    Gate::<TpGate>::new(
        path,
        &Session {
            opt_ins,
            target,
            bounds: &bounds,
        },
    )
}

/// toypacket whose driver session allows a transfer of 10 bytes only.
struct Narrow10;

impl GatePack for Narrow10 {
    const ID: &'static str = TpGate::ID;
    const PROTOCOL: &'static str = TpGate::PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = TpGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TpGate::RESOLVERS;
}

impl DriverPack for Narrow10 {
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TpGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TpGate as DriverPack>::spec()
    }
    fn readback(identity: &Identity) -> rigpack_proto::Readback {
        TpGate::readback(identity)
    }
    fn generated(identity: &Identity) -> rigpack_proto::GeneratedValues {
        TpGate::generated(identity)
    }
    fn request_write(identity: &Identity) -> Option<rigpack_proto::RequestWrite> {
        TpGate::request_write(identity)
    }
    fn operator_slots(identity: &Identity) -> Vec<rigpack_proto::OperatorSlot> {
        TpGate::operator_slots(identity)
    }
    fn restore(identity: &Identity) -> Option<rigpack_proto::Restore> {
        TpGate::restore(identity)
    }
    fn identity(image: &[u8]) -> Option<Identity> {
        TpGate::identity(image)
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
            bounds: &[
                (crate::proto::IMAGE_LENGTH, 172),
                (crate::proto::TRANSFER_LENGTH, 10),
            ],
            ..TpGate::session(identity)
        }
    }
    fn regions(identity: &Identity) -> &'static [rigpack_spec::Region] {
        TpGate::regions(identity)
    }
    fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
        TpGate::announced(frame)
    }
}

fn write_gate_admits(f: &[u8]) -> bool {
    let g = session_gate(GatePath::Write, &["tp_clock"], Some("TP1A"), Some(100)).unwrap();
    g.check(f).is_ok()
}

#[test]
fn an_address_outside_the_announced_length_or_the_image_is_refused_with_the_bound() {
    // the announced length is the bound of the write session
    let g = session_gate(GatePath::Write, &[], Some("TP1A"), Some(100)).unwrap();
    let fits = message(cmd::WRITE, mode::NORMAL, 36, 64, &[0; 64]);
    assert_eq!(g.check(&fits).unwrap().entry(), "wr_block");
    let beyond = message(cmd::WRITE, mode::NORMAL, 37, 64, &[0; 64]);
    assert_eq!(
        g.check(&beyond).err(),
        Some(Refusal::BoundExceeded {
            entry: "wr_block".into(),
            bound: "transfer_length".into()
        })
    );
    // without the bound the write path refuses a stream block
    let g = session_gate(GatePath::Write, &[], Some("TP1A"), None).unwrap();
    assert!(matches!(g.check(&fits), Err(Refusal::BoundExceeded { .. })));
    // a read beyond the session's image_length
    let g = Gate::<TpGate>::new(
        GatePath::Read,
        &Session {
            opt_ins: &[],
            target: None,
            bounds: &[("image_length", 100)],
        },
    )
    .unwrap();
    assert_eq!(
        g.check(&message(cmd::READ, mode::NORMAL, 36, 64, &[]))
            .unwrap()
            .entry(),
        "rd_block"
    );
    assert_eq!(
        g.check(&message(cmd::READ, mode::NORMAL, 37, 64, &[]))
            .err(),
        Some(Refusal::BoundExceeded {
            entry: "rd_block".into(),
            bound: "image_length".into()
        })
    );
    // the static range of the dictionary: beyond the image, and beyond the worst-case stream
    let g = gate(GatePath::Write);
    assert!(matches!(
        g.check(&message(cmd::READ, mode::NORMAL, 172, 1, &[])),
        Err(Refusal::NotAdmitted { .. })
    ));
    assert!(matches!(
        g.check(&message(cmd::WRITE, mode::NORMAL, 256, 1, &[0])),
        Err(Refusal::NotAdmitted { .. })
    ));
    // a write run whose announced length is exceeded by its machine ends with the refusal and sends nothing more
    let mut m = write_image(approve(&base(), edited()).unwrap()).unwrap();
    let out = run_as::<Narrow10>(&mut m, &mut radio(base()), GatePath::Write, &base(), 0);
    assert_eq!(out.code, Some("announced-bound"), "{:?}", out.refusal);
    assert!(out.sent().len() <= 6);
    assert!(out
        .sent()
        .iter()
        .all(|f| payload(f)[..2] != cmd::WRITE.to_be_bytes()));
}

#[test]
fn the_opt_in_is_write_only_and_must_be_declared() {
    let clock = message(cmd::CLOCK, mode::NORMAL, 600, 0, &[]);
    let closed = session_gate(GatePath::Write, &[], Some("TP1A"), Some(100)).unwrap();
    assert_eq!(
        closed.check(&clock).err(),
        Some(Refusal::OptInDisabled {
            entry: "wr_clock".into(),
            opt_in: "tp_clock".into()
        })
    );
    let open = session_gate(GatePath::Write, &["tp_clock"], Some("TP1A"), Some(100)).unwrap();
    assert_eq!(open.check(&clock).unwrap().entry(), "wr_clock");
    let read = session_gate(GatePath::Read, &["tp_clock"], Some("TP1A"), None).unwrap();
    assert!(read.check(&clock).is_err());
    assert!(session_gate(GatePath::Write, &["nope"], None, None).is_err());
    // the fake radio sets the clock when the gate lets the frame through
    let mut r = entered();
    let g = open.check(&clock).unwrap();
    assert_eq!(status(&mut r, g.bytes()), Some(0));
    assert_eq!(r.clock(), Some(600));
}

// ---------------------------------------------------------------------------------------------- image policy

#[test]
fn an_image_change_is_approved_only_inside_the_writable_table_area() {
    let backup = base();
    assert!(approve(&backup, edited()).is_ok());
    let change = |at: usize| {
        let mut b = backup.clone();
        b[at] ^= 0x10;
        approve(&backup, b)
    };
    let refused = |r: Result<ApprovedImage, ProtoError>| match r {
        Err(ProtoError::Policy(PolicyRefusal::Changed { offset, region })) => (offset, region),
        other => panic!("{:?}", other.map(|_| ())),
    };
    assert_eq!(refused(change(5)), (5, "identity_header".to_string()));
    assert_eq!(refused(change(9)), (9, "identity_header".to_string()));
    assert_eq!(refused(change(40)), (40, "directory".to_string()));
    // a record the backup marks as locked
    assert_eq!(
        refused(change(LOCKED_ZONE_AT + 3)),
        (LOCKED_ZONE_AT + 3, "locked_zones".to_string())
    );
    // the unlocked zone and the channels may change
    assert!(change(ZONES_AT + 3).is_ok() && change(CHANNELS_AT + 3).is_ok() && change(171).is_ok());
    // outside every writable range: an image that is longer than the table area
    let mut long = backup.clone();
    long.extend_from_slice(&[0; 8]);
    let mut longer = long.clone();
    longer[175] = 9;
    assert_eq!(
        refused(approve(&long, longer)),
        (175, "outside writable ranges".to_string())
    );
    // a size mismatch is refused too
    assert!(matches!(
        approve(&backup, vec![0; 3]),
        Err(ProtoError::Policy(PolicyRefusal::Size { .. }))
    ));
}

#[test]
fn the_resolver_preserves_the_locked_zone_records_of_the_backup() {
    let b = base();
    assert_eq!(locked_zones(&b), vec![LOCKED_ZONE_AT..LOCKED_ZONE_AT + 20]);
    // no locked zone
    let doc_open = {
        let mut z = two_zones();
        z[1]["locked"] = json!(false);
        image::encode(&tp_codec(), &doc(z, "Dor1")).unwrap()
    };
    assert!(locked_zones(&doc_open).is_empty());
    // no zones table in the directory
    let no_zones = image::encode(&tp_codec(), &{
        let mut d = doc(json!([]), "Dor1");
        d["directory"] = json!([
            {"table": "channels", "flags": 0, "record_size": 16},
            {"table": "settings", "flags": 0, "record_size": 12}]);
        d.as_object_mut().unwrap().remove("zones");
        d
    })
    .unwrap();
    assert!(locked_zones(&no_zones).is_empty());
    // zone records too narrow to hold the locked byte
    let narrow = image::encode(&tp_codec(), &{
        let mut d = doc(two_zones(), "Dor1");
        d["directory"][1]["record_size"] = json!(18);
        d
    })
    .unwrap();
    assert!(locked_zones(&narrow).is_empty());
    // an unreadable directory and a table that leaves the backup: the whole image is preserved
    assert_eq!(locked_zones(&[1, 2, 3]), vec![0..3]);
    assert_eq!(locked_zones(&b[..150]), vec![0..150]);
}

// ---------------------------------------------------------------------------------------------- driver pack

#[test]
fn the_identity_of_an_image_and_the_refusal_of_the_maintenance_identity() {
    let id = identity(&base()).unwrap();
    assert_eq!(
        (id.model.as_str(), id.firmware.as_str(), id.size),
        ("TP1A", "1.01", 172)
    );
    assert_eq!(<TpGate as DriverPack>::identity(&base()), Some(id.clone()));
    // the maintenance identity, an unknown model, no magic, another size: no identity
    assert!(identity(&with_model(&base(), b"TPMT")).is_none());
    assert!(identity(&with_model(&base(), b"TP9Z")).is_none());
    let mut no_magic = base();
    no_magic[0] = b'X';
    assert!(identity(&no_magic).is_none());
    assert!(identity(&base()[..100]).is_none());
    let mut odd = base();
    odd[8] = 0xFF;
    assert!(identity(&odd).is_none());
    // the session targets the model and carries both bounds
    let s = <TpGate as DriverPack>::session(&id);
    assert_eq!(s.target, Some("TP1A"));
    let bounds: BTreeSet<(&str, u64)> = s.bounds.iter().copied().collect();
    assert_eq!(
        bounds,
        BTreeSet::from([("image_length", 172), ("transfer_length", 174)])
    );
    Gate::<TpGate>::new(GatePath::Write, &s).unwrap();
    assert!(<TpGate as DriverPack>::regions(&id).len() <= 32);
}

#[test]
fn the_driver_pack_builds_the_machines() {
    let id = identity(&base()).unwrap();
    let mut read = <TpGate as DriverPack>::read_machine(&id).unwrap();
    let out = run(&mut *read, &mut radio(base()));
    assert_eq!(out.end(), &Action::Done(Outcome::Image(base())));
    let approved = approve(&base(), edited()).unwrap();
    let mut write = <TpGate as DriverPack>::write_machine(&id, approved).unwrap();
    let out = run_write(&mut *write, &mut radio(base()), &base());
    assert_eq!(out.end(), &Action::Done(Outcome::Completed));
}

#[test]
fn the_worst_case_stream_bounds_every_compressed_image_of_its_size() {
    assert_eq!(worst_case_stream(172), 174);
    assert_eq!(worst_case_stream(128), 129);
    assert_eq!(worst_case_stream(129), 131);
    let alternating: Vec<u8> = (0..172u32).map(|i| (i % 2) as u8).collect();
    assert_eq!(compress(&alternating).len(), 174);
    for data in [
        vec![0; 172],
        base(),
        edited(),
        (0..172u8).collect::<Vec<_>>(),
        alternating,
    ] {
        assert!(compress(&data).len() <= worst_case_stream(data.len()));
    }
}

// ---------------------------------------------------------------------------------------------- the driver

#[test]
fn the_announce_frame_announces_the_transfer_length_and_no_other_frame_does() {
    for n in [1u32, 40, 174, 0x0102_0304] {
        assert_eq!(
            driver::announced(&announce_message(n, 172)),
            Some(("transfer_length", u64::from(n)))
        );
        assert_eq!(
            <TpGate as DriverPack>::announced(&announce_message(n, 172)),
            Some(("transfer_length", u64::from(n)))
        );
    }
    let others = [
        message(cmd::ENTER, mode::PROGRAMMING, 0, 6, PASSWORD),
        message(cmd::IDENT, mode::NORMAL, 0, 0, &[]),
        message(cmd::READ, mode::NORMAL, 0, 64, &[]),
        message(cmd::WRITE, mode::NORMAL, 0, 4, &[1, 2, 3, 4]),
        message(cmd::LEAVE, mode::NORMAL, 0, 0, &[]),
        entry_message(1, 0),
    ];
    for f in &others {
        assert_eq!(driver::announced(f), None, "{f:02x?}");
    }
    // a frame of another form: too short, another sync byte, another selector, another length
    let a = announce_message(40, 172);
    let mut sync = a.clone();
    sync[0] ^= 0xFF;
    let mut selector = a.clone();
    selector[5] ^= 0xFF;
    let mut longer = payload(&a).to_vec();
    longer.push(0);
    for f in [
        vec![],
        vec![0xA5],
        a[..4].to_vec(),
        sync,
        selector,
        packet(&longer),
    ] {
        assert_eq!(driver::announced(&f), None, "{f:02x?}");
    }
}

/// The driver of rigpack-io over a packet link to the fake radio: one radio, three lines.
mod through_the_driver {
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::PathBuf;
    use std::rc::Rc;

    use rigpack_io::{
        Clock, Control, Driver, DriverError, DriverOptions, IoError, PacketOpener, PacketTransport,
        Report,
    };
    use rigpack_proto::{
        Action, ApprovedImage, DriverPack, GatePack, GatePath, GatedFrame, Identity, Machine,
        Millis, ProtoError, Refinement, Refusal, Resolver, Session,
    };

    use super::{base, edited, with_model};
    use crate::driver::worst_case_stream;
    use crate::fake_radio::{FakeRadio, Reply, Who};
    use crate::gate::TpGate;
    use crate::proto::{cmd, message, mode};
    use crate::seal::compress;

    #[derive(Clone)]
    struct Line {
        radio: Rc<RefCell<FakeRadio>>,
        now: Rc<Cell<Millis>>,
        opens: Rc<Cell<usize>>,
        /// Frames that reached the radio: path and admitting entry.
        sent: Rc<RefCell<Vec<(GatePath, String)>>>,
        pending: Option<Vec<u8>>,
    }

    impl Line {
        fn new(radio: FakeRadio) -> Line {
            Line {
                radio: Rc::new(RefCell::new(radio)),
                now: Rc::default(),
                opens: Rc::default(),
                sent: Rc::default(),
                pending: None,
            }
        }

        fn entries(&self, entry: &str) -> usize {
            self.sent
                .borrow()
                .iter()
                .filter(|(_, e)| e == entry)
                .count()
        }
    }

    impl PacketOpener for Line {
        fn open(&mut self) -> rigpack_io::Result<Box<dyn PacketTransport>> {
            self.opens.set(self.opens.get() + 1);
            Ok(Box::new(Line {
                pending: None,
                ..self.clone()
            }))
        }
    }

    impl PacketTransport for Line {
        fn send(&mut self, frame: GatedFrame) -> rigpack_io::Result<()> {
            self.sent
                .borrow_mut()
                .push((frame.path(), frame.entry().to_string()));
            self.pending = match self.radio.borrow_mut().handle(&frame.into_send()) {
                Reply::Packet(p) => Some(p),
                Reply::Silence => None,
                Reply::Gone => return Err(IoError::Disconnected),
            };
            Ok(())
        }

        fn recv(&mut self, timeout: Millis, max_len: usize) -> rigpack_io::Result<Vec<u8>> {
            self.now.set(self.now.get() + 1);
            match self.pending.take() {
                Some(mut p) => {
                    p.truncate(max_len);
                    Ok(p)
                }
                None => {
                    self.now.set(self.now.get() + timeout);
                    Err(IoError::Timeout)
                }
            }
        }

        fn now(&self) -> Millis {
            self.now.get()
        }

        fn apply(&mut self, _control: Control) -> rigpack_io::Result<()> {
            Ok(())
        }

        fn reset(&mut self) -> rigpack_io::Result<()> {
            Ok(())
        }
    }

    struct Counted(Rc<Cell<Millis>>);

    impl Clock for Counted {
        fn sleep(&mut self, ms: Millis) {
            self.0.set(self.0.get() + ms);
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "rigpack-toypacket-driver-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write<P: DriverPack + 'static>(
        line: &Line,
        name: &str,
        image: Vec<u8>,
        live: bool,
    ) -> Result<Report, DriverError> {
        let d = dir(name);
        let options = DriverOptions {
            live,
            backup_dir: Some(d.clone()),
            reconnect_attempts: 2,
            reconnect_delay_ms: 50,
            ..DriverOptions::default()
        };
        let r = Driver::<P>::new(options).write_packets(
            image,
            &mut line.clone(),
            &mut Counted(Rc::clone(&line.now)),
        );
        fs::remove_dir_all(&d).unwrap();
        r
    }

    #[test]
    fn a_live_write_through_the_driver_installs_the_approved_image() {
        let line = Line::new(FakeRadio::new(base(), Who::Normal));
        let w = match write::<TpGate>(&line, "live", edited(), true) {
            Ok(Report::Written(w)) => w,
            other => panic!("{other:?}"),
        };
        assert_eq!(line.radio.borrow().image(), edited().as_slice());
        assert_eq!(line.opens.get(), 3);
        assert_eq!(w.reconnect_attempts, 1);
        let name = w.backup.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with("toypacket-") && name.contains(&w.sha256),
            "{name}"
        );
        // the backup and its sidecar existed until the directory was removed: the digest names the radio's image
        assert_eq!(w.sha256, rigpack_codec::format::walker::sha256_hex(&base()));
        let blocks = compress(&edited()).len().div_ceil(64);
        assert_eq!(line.entries("wr_announce"), 1);
        assert_eq!(line.entries("wr_block"), blocks);
    }

    #[test]
    fn the_backup_and_its_sidecar_are_on_disk_after_the_write() {
        let line = Line::new(FakeRadio::new(base(), Who::Normal));
        let d = dir("files");
        let options = DriverOptions {
            live: true,
            backup_dir: Some(d.clone()),
            reconnect_attempts: 1,
            reconnect_delay_ms: 0,
            ..DriverOptions::default()
        };
        let r = Driver::<TpGate>::new(options).write_packets(
            edited(),
            &mut line.clone(),
            &mut Counted(Rc::clone(&line.now)),
        );
        let Ok(Report::Written(w)) = r else {
            panic!("{r:?}")
        };
        assert_eq!(fs::read(&w.backup).unwrap(), base());
        let side: serde_json::Value =
            serde_json::from_slice(&fs::read(&w.sidecar).unwrap()).unwrap();
        assert_eq!(side["sha256"], w.sha256.as_str());
        assert_eq!(side["model"], "TP1A");
        fs::remove_dir_all(&d).unwrap();
    }

    /// toypacket whose write machine appends a data block at the announced length to the batch of the announce.
    struct Overrun;

    impl GatePack for Overrun {
        const ID: &'static str = <TpGate as GatePack>::ID;
        const PROTOCOL: &'static str = <TpGate as GatePack>::PROTOCOL;
        const REFINEMENTS: &'static [Refinement] = <TpGate as GatePack>::REFINEMENTS;
        const RESOLVERS: &'static [Resolver] = <TpGate as GatePack>::RESOLVERS;
    }

    struct Appending(Box<dyn Machine>);

    impl Appending {
        fn edit(mut out: Vec<Action>) -> Vec<Action> {
            let announced = out.iter().find_map(|a| match a {
                Action::Send(f) => crate::driver::announced(f),
                _ => None,
            });
            if let Some((_, at)) = announced {
                let at = at as u16;
                out.push(Action::Send(message(cmd::WRITE, mode::NORMAL, at, 1, &[0])));
            }
            out
        }
    }

    impl Machine for Appending {
        fn start(&mut self, now: Millis) -> Vec<Action> {
            Self::edit(self.0.start(now))
        }

        fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
            Self::edit(self.0.feed(bytes, now))
        }

        fn tick(&mut self, now: Millis) -> Vec<Action> {
            Self::edit(self.0.tick(now))
        }

        fn disconnected(&mut self) -> Vec<Action> {
            self.0.disconnected()
        }
    }

    impl DriverPack for Overrun {
        fn model_access(model: &str) -> rigpack_proto::ModelAccess {
            TpGate::model_access(model)
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TpGate as DriverPack>::spec()
        }
        fn readback(identity: &Identity) -> rigpack_proto::Readback {
            TpGate::readback(identity)
        }
        fn generated(identity: &Identity) -> rigpack_proto::GeneratedValues {
            TpGate::generated(identity)
        }
        fn request_write(identity: &Identity) -> Option<rigpack_proto::RequestWrite> {
            TpGate::request_write(identity)
        }
        fn operator_slots(identity: &Identity) -> Vec<rigpack_proto::OperatorSlot> {
            TpGate::operator_slots(identity)
        }
        fn restore(identity: &Identity) -> Option<rigpack_proto::Restore> {
            TpGate::restore(identity)
        }
        fn identity(image: &[u8]) -> Option<Identity> {
            TpGate::identity(image)
        }

        fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TpGate::read_machine(identity)
        }

        fn write_machine(
            identity: &Identity,
            image: ApprovedImage,
        ) -> Result<Box<dyn Machine>, ProtoError> {
            TpGate::write_machine(identity, image).map(|m| Box::new(Appending(m)) as _)
        }

        fn session(identity: &Identity) -> Session<'_> {
            TpGate::session(identity)
        }

        fn regions(identity: &Identity) -> &'static [rigpack_spec::Region] {
            TpGate::regions(identity)
        }

        fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
            TpGate::announced(frame)
        }
    }

    #[test]
    fn a_data_block_at_the_announced_length_is_refused_before_it_is_sent() {
        let stream = compress(&edited()).len();
        assert!(
            stream < worst_case_stream(172),
            "the static bound admits it"
        );
        let line = Line::new(FakeRadio::new(base(), Who::Normal));
        let e = write::<Overrun>(&line, "overrun", edited(), true).unwrap_err();
        assert!(
            matches!(&e, DriverError::GateRefused { path: GatePath::Write, refusal: Refusal::BoundExceeded { bound, .. } } if bound == "transfer_length"),
            "{e:?}"
        );
        // backup: enter, ident, three reads, leave; write: enter, ident, three reads. Neither the announce nor the
        // appended block reached the radio.
        assert_eq!(line.radio.borrow().packets(), 6 + 5);
        assert_eq!(line.entries("wr_announce") + line.entries("wr_block"), 0);
        assert_eq!(line.radio.borrow().image(), base().as_slice());
    }

    #[test]
    fn a_radio_with_the_maintenance_identity_is_refused_in_the_backup_session() {
        let line = Line::new(FakeRadio::new(base(), Who::Maintenance));
        let e = write::<TpGate>(&line, "maint", edited(), true).unwrap_err();
        assert!(
            matches!(&e, DriverError::Left { error, leave: rigpack_io::LeaveOutcome::Answered }
                if matches!(&**error, DriverError::MachineFailed { session: "backup", failure } if failure.step == "ident" && failure.reason.code() == "unexpected-answer")),
            "{e:?}"
        );
        assert_eq!(line.radio.borrow().packets(), 3);
        assert_eq!(line.opens.get(), 1);
        // an image with the maintenance identity is refused before anything is opened
        let line = Line::new(FakeRadio::new(base(), Who::Normal));
        let e = write::<TpGate>(&line, "maint-image", with_model(&edited(), b"TPMT"), true)
            .unwrap_err();
        assert_eq!(e.code(), "image-unknown");
        assert_eq!(line.opens.get(), 0);
    }

    #[test]
    fn a_padded_write_through_the_driver_dry_run_and_live_ends_ok_with_every_block_admitted_padded()
    {
        use super::padded_write::{pd_base, pd_edited};
        let line = Line::new(FakeRadio::new(pd_base(), Who::Normal).with_padded_writes());
        let Ok(Report::DryRun(p)) = write::<TpGate>(&line, "pd-dry", pd_edited(), false) else {
            panic!("not a dry run")
        };
        let blocks = p.sessions[1].write_blocks;
        assert!(blocks > 0);
        assert_eq!(line.opens.get(), 0);
        let w = match write::<TpGate>(&line, "pd-live", pd_edited(), true) {
            Ok(Report::Written(w)) => w,
            other => panic!("{other:?}"),
        };
        // the backup is read first, the read-back compares equal and the radio holds the approved image
        assert_eq!(line.radio.borrow().image(), pd_edited().as_slice());
        assert!(w.backup.file_name().is_some());
        assert_eq!(line.entries("wr_block_padded"), blocks);
        assert_eq!(line.entries("wr_block"), 0);
        assert_eq!(line.entries("rd_block"), 9);
    }

    #[test]
    fn a_dry_run_of_a_toypacket_image_opens_nothing() {
        let line = Line::new(FakeRadio::new(base(), Who::Normal));
        let Ok(Report::DryRun(p)) = write::<TpGate>(&line, "dry", edited(), false) else {
            panic!("not a dry run")
        };
        let s: Vec<(&str, usize, usize)> = p
            .sessions
            .iter()
            .map(|s| (s.name, s.read_blocks, s.write_blocks))
            .collect();
        assert_eq!(s, [("backup", 3, 0), ("write", 3, 3), ("read-back", 3, 0)]);
        assert_eq!(p.missing, ["live flag"]);
        assert_eq!(line.opens.get(), 0);
        assert_eq!(line.radio.borrow().packets(), 0);
    }
}

// ---------------------------------------------------------------------------------------------- the sized read

/// The image of the fake radio with `total` in the size field of its header (offset 18, 4 bytes, little endian).
fn sized(total: u32) -> Vec<u8> {
    let mut b = base();
    b[18..22].copy_from_slice(&total.to_le_bytes());
    b
}

#[test]
fn the_normal_image_declares_its_own_size_in_the_header() {
    assert_eq!(&base()[18..22], &172u32.to_le_bytes());
}

#[test]
fn a_sized_read_ends_with_the_image_of_the_grown_size_whole_and_byte_by_byte() {
    for chunk in [0, 1] {
        let mut m = read_sized().unwrap();
        let out = run_with(&mut m, &mut radio(base()), chunk);
        assert_eq!(out.end(), &Action::Done(Outcome::Image(base())), "{chunk}");
        // enter, ident, three blocks, leave
        assert_eq!(out.sent().len(), 6, "{chunk}");
        let progress: Vec<_> = out
            .acts()
            .into_iter()
            .filter_map(|a| match a {
                Action::Progress { step, done, total } => Some((step.as_str(), *done, *total)),
                _ => None,
            })
            .collect();
        assert_eq!(
            progress,
            vec![
                ("read_block_sized", 1, 3),
                ("read_block_sized", 2, 3),
                ("read_block_sized", 3, 3)
            ]
        );
    }
}

#[test]
fn a_sized_read_of_every_total_in_the_limits_reads_exactly_that_many_bytes() {
    for total in 64..=172u32 {
        let image = sized(total);
        let mut m = read_sized().unwrap();
        let out = run(&mut m, &mut radio(image.clone()));
        let want = Action::Done(Outcome::Image(image[..total as usize].to_vec()));
        assert_eq!(out.end(), &want, "{total}");
        let reads = if total <= 64 {
            1
        } else {
            1 + (total as usize - 64).div_ceil(64)
        };
        assert_eq!(out.sent().len(), 3 + reads, "{total}");
    }
}

#[test]
fn every_frame_of_a_grown_plan_is_admitted_on_the_read_path_by_the_block_read_entry() {
    let growth = protocol().block_plan().unwrap().growth.unwrap();
    let g = session_gate(GatePath::Read, &[], Some("TP1A"), None).unwrap();
    for total in growth.min_size..=growth.max_size {
        let image = sized(total as u32);
        let plan = growth.plan(&image[..growth.block_size]).unwrap();
        assert_eq!(plan.total, total);
        for b in &plan.blocks {
            let f = message(
                cmd::READ,
                mode::NORMAL,
                b.address as u16,
                b.length as u16,
                &[],
            );
            let got = g
                .check(&f)
                .unwrap_or_else(|r| panic!("{total} at {}: {r}", b.address));
            assert_eq!((got.entry(), got.path()), ("rd_block", GatePath::Read));
        }
    }
}

#[test]
fn a_header_outside_the_limits_sends_no_frame_after_the_first_block_read() {
    for total in [4096u32, 173, 63, 0] {
        let mut m = read_sized().unwrap();
        let out = run(&mut m, &mut radio(sized(total)));
        assert_eq!(
            out.end(),
            &failed(Reason::ImageSize, "read_block_sized", Some(0)),
            "{total}"
        );
        // enter, ident, one block read: nothing else reached the radio, not even a leave
        assert_eq!(out.sent().len(), 3, "{total}");
    }
}

// ---------------------------------------------------------------------------------------------- the grown identity

/// The image shortened to `total` bytes, its header declaring `total`.
fn shortened(total: usize) -> Vec<u8> {
    let mut b = sized(total as u32);
    b.truncate(total);
    b
}

#[test]
fn the_grown_identity_of_the_normal_image_equals_its_plan_identity() {
    assert_eq!(driver::grown_identity(&base()), identity(&base()));
    assert_eq!(
        <TpGate as DriverPack>::grown_identity(&base()),
        identity(&base())
    );
}

#[test]
fn the_grown_identity_of_a_shortened_image_has_its_length_and_the_plan_identity_is_none() {
    let image = shortened(100);
    let grown = driver::grown_identity(&image).unwrap();
    assert_eq!(grown.size, 100);
    assert_eq!(grown.model, "TP1A");
    assert!(identity(&image).is_none());
}

#[test]
fn a_grown_identity_needs_the_magic_a_listed_model_the_limits_and_a_matching_header() {
    // the header declares another total than the length
    let mut wrong = shortened(100);
    wrong[18..22].copy_from_slice(&101u32.to_le_bytes());
    assert!(driver::grown_identity(&wrong).is_none());
    // outside the limits
    assert!(driver::grown_identity(&shortened(63)).is_none());
    let mut long = sized(173);
    long.resize(173, 0);
    assert!(driver::grown_identity(&long).is_none());
    // no magic, an unknown model
    let mut no_magic = shortened(100);
    no_magic[0] ^= 0xFF;
    assert!(driver::grown_identity(&no_magic).is_none());
    let mut model = shortened(100);
    model[4..8].copy_from_slice(b"ZZZZ");
    assert!(driver::grown_identity(&model).is_none());
    // a 100-byte prefix of the normal image: the header declares 172
    assert!(driver::grown_identity(&base()[..100]).is_none());
    assert!(identity(&base()[..100]).is_none());
}

#[test]
fn the_fake_radio_serves_a_sized_read_of_a_declared_total_and_stops_after_the_first_block_outside_the_limits(
) {
    let mut m = <TpGate as DriverPack>::growing_machine(&identity(&base()).unwrap()).unwrap();
    let out = run(&mut *m, &mut radio(base()).with_declared_size(100));
    assert_eq!(out.end(), &Action::Done(Outcome::Image(shortened(100))));
    // enter, ident, the blocks of the grown plan (64 + 36), leave
    assert_eq!(out.sent().len(), 5);
    let mut m = read_sized().unwrap();
    let out = run(&mut m, &mut radio(base()).with_declared_size(4096));
    assert_eq!(
        out.end(),
        &failed(Reason::ImageSize, "read_block_sized", Some(0))
    );
    assert_eq!(out.sent().len(), 3);
}

// ---------------------------------------------------------------------------------------------- the fixed padded read

#[test]
fn a_fixed_padded_read_takes_both_variants_and_sends_the_requests_of_the_plain_read() {
    use FixedStyle::{Padded, Unpadded};
    for chunk in [0, 1, 7] {
        let mut m = read_fixed().unwrap();
        let mut r = radio(base()).with_fixed_answers(&[Padded, Unpadded, Padded]);
        let out = run_with(&mut m, &mut r, chunk);
        assert_eq!(out.end(), &Action::Done(Outcome::Image(base())), "{chunk}");
        let mut plain = read_image().unwrap();
        let reference = run_with(&mut plain, &mut radio(base()), chunk);
        assert_eq!(out.sent(), reference.sent(), "{chunk}");
    }
}

#[test]
fn the_fake_radio_frames_block_answers_to_the_fixed_size_in_each_variant() {
    use crate::proto::{fixed_framing, READ_FIXED_STEP};
    use rigpack_proto::Coverage;
    let f = fixed_framing();
    let enter = message(
        cmd::ENTER,
        mode::PROGRAMMING,
        0,
        PASSWORD.len() as u16,
        PASSWORD,
    );
    for (style, variant) in [
        (FixedStyle::Padded, Coverage::Padded),
        (FixedStyle::Unpadded, Coverage::Unpadded),
    ] {
        let mut r = radio(base()).with_fixed_answers(&[style]);
        r.handle(&enter);
        let Reply::Packet(a) = r.handle(&message(cmd::READ, mode::NORMAL, 128, 44, &[])) else {
            panic!("no answer")
        };
        assert_eq!(a.len(), f.size());
        assert_eq!(f.parse(&a).unwrap().variant, variant);
        let Reply::Packet(b) = r.handle(&message(cmd::READ, mode::NORMAL, 0, 64, &[])) else {
            panic!("no answer")
        };
        // a block past the list is padded, and an answer that is no read answer stays a plain packet
        assert_eq!(f.parse(&b).unwrap().variant, Coverage::Padded);
    }
    let mut r = radio(base()).with_fixed_answers(&[FixedStyle::Neither]);
    r.handle(&enter);
    let Reply::Packet(a) = r.handle(&message(cmd::READ, mode::NORMAL, 0, 64, &[])) else {
        panic!("no answer")
    };
    assert!(f.parse(&a).is_err());
    let Reply::Packet(n) = r.handle(&message(cmd::READ, mode::NORMAL, 4096, 64, &[])) else {
        panic!("no answer")
    };
    assert_eq!(n, proto::answer(cmd::READ, proto::STATUS_NAK, &[]));
    assert_eq!(READ_FIXED_STEP, "read_block_fixed");
}

#[test]
fn a_block_that_verifies_under_neither_coverage_fails_the_run_with_checksum_at_its_address() {
    use FixedStyle::{Neither, Padded};
    for (styles, address) in [
        ([Neither, Padded, Padded], 0),
        ([Padded, Neither, Padded], 64),
        ([Padded, Padded, Neither], 128),
    ] {
        for chunk in [0, 1] {
            let mut m = read_fixed().unwrap();
            let out = run_with(
                &mut m,
                &mut radio(base()).with_fixed_answers(&styles),
                chunk,
            );
            assert_eq!(
                out.end(),
                &failed(Reason::Checksum, "read_block_fixed", Some(address)),
                "{chunk}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------- request-driven write

/// The request-driven write (schema 0.3.15, P26): the machine against the fake radio that asks for slices, without the
/// session loop (the loop and the driver's check have their own tests in rigpack-io).
mod request_driven {
    use super::*;

    use rigpack_proto::{Served, ZeroCount};

    fn rq_doc(name: &str) -> Value {
        let mut d = doc(two_zones(), name);
        d["header"]["firmware"] = json!("RQ-1.0");
        d
    }

    fn rq_base() -> Vec<u8> {
        image::encode(&tp_codec(), &rq_doc("Dor1")).unwrap()
    }

    fn rq_edited() -> Vec<u8> {
        image::encode(&tp_codec(), &rq_doc("Xyz9")).unwrap()
    }

    fn rq_identity() -> Identity {
        identity(&rq_base()).unwrap()
    }

    fn machine(approved: ApprovedImage) -> Box<dyn Machine> {
        <TpGate as DriverPack>::write_machine(&rq_identity(), approved).unwrap()
    }

    /// What a drive saw, in order.
    #[derive(Debug, Clone, PartialEq)]
    enum Seen {
        Send(Vec<u8>),
        Serve(Served),
        Saved(Vec<u8>),
        Done,
        Failed(Reason),
    }

    /// Run `m` against `radio`: every `Send` and every `Serve` goes to the radio, and whenever the machine only waits,
    /// the radio's next request is fed to it.
    fn drive(m: &mut dyn Machine, radio: &mut FakeRadio, stop_on_empty: bool) -> Vec<Seen> {
        let mut seen = Vec::new();
        let mut pending = m.start(0);
        for _ in 0..400 {
            let mut feeds = Vec::new();
            for a in pending.drain(..) {
                match a {
                    Action::Send(f) => {
                        seen.push(Seen::Send(f.clone()));
                        if let Reply::Packet(r) = radio.handle(&f) {
                            feeds.push(r);
                        }
                    }
                    Action::Serve(s) => {
                        seen.push(Seen::Serve(s.clone()));
                        if s.frame.is_empty() && stop_on_empty {
                            return seen;
                        }
                        if let Reply::Packet(r) = radio.handle(&s.frame) {
                            feeds.push(r);
                        }
                    }
                    Action::SaveBackup(b) => seen.push(Seen::Saved(b)),
                    Action::Done(_) => {
                        seen.push(Seen::Done);
                        return seen;
                    }
                    Action::Failed(f) => {
                        seen.push(Seen::Failed(f.reason));
                        return seen;
                    }
                    _ => {}
                }
            }
            if feeds.is_empty() {
                match radio.next_request() {
                    Some(r) => feeds.push(r),
                    None => return seen,
                }
            }
            for f in feeds {
                pending.extend(m.feed(&f, 1));
            }
        }
        seen
    }

    fn serves(seen: &[Seen]) -> Vec<&Served> {
        seen.iter()
            .filter_map(|s| match s {
                Seen::Serve(x) => Some(x),
                _ => None,
            })
            .collect()
    }

    /// The first and the last byte that differ between the backup and the approved image.
    fn changed(a: &[u8], b: &[u8]) -> (usize, usize) {
        let d: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        (d[0], *d.last().unwrap())
    }

    fn data_frame(image: &[u8], a: u16, n: u16) -> Vec<u8> {
        message(
            cmd::WRITE,
            mode::NORMAL,
            a,
            n,
            &image[a as usize..(a + n) as usize],
        )
    }

    fn approved() -> ApprovedImage {
        approve(&rq_base(), rq_edited()).unwrap()
    }

    #[test]
    fn only_the_declared_identity_gets_the_request_driven_machine() {
        let decl = <TpGate as DriverPack>::request_write(&rq_identity()).expect("in scope");
        assert_eq!(decl.sequence, "tp_write_requested");
        assert_eq!(decl.zero_count, ZeroCount::End);
        assert!(<TpGate as DriverPack>::request_write(&tp1a()).is_none());
        let other = Identity {
            model: "TP1B".into(),
            ..rq_identity()
        };
        assert!(<TpGate as DriverPack>::request_write(&other).is_none());
        // every other identity still writes host driven: an announce follows the backup
        let mut radio = FakeRadio::new(base(), Who::Normal);
        let a = approve(&base(), edited()).unwrap();
        let mut m = <TpGate as DriverPack>::write_machine(&tp1a(), a).unwrap();
        let seen = drive(m.as_mut(), &mut radio, false);
        assert!(serves(&seen).is_empty());
        assert!(seen.contains(&Seen::Done));
        assert_eq!(radio.image(), edited());
    }

    #[test]
    fn slices_come_in_the_radios_order_and_size_with_a_repeat_and_a_skip() {
        let (backup, want) = (rq_base(), rq_edited());
        let (lo, hi) = changed(&backup, &want);
        let mid = (lo + hi) / 2;
        let asks: Vec<(u16, u16)> = vec![
            (mid as u16 + 1, (hi - mid) as u16),
            (lo as u16, (mid + 1 - lo) as u16),
            (lo as u16, (mid + 1 - lo) as u16), // a repeated request
            (lo as u16, 1),                     // another size at the same address
        ];
        let mut radio = FakeRadio::new(backup.clone(), Who::Normal).requesting(&asks);
        let mut m = machine(approved());
        let seen = drive(m.as_mut(), &mut radio, false);
        assert_eq!(seen.last(), Some(&Seen::Done), "{seen:?}");
        let got: Vec<Vec<u8>> = serves(&seen).iter().map(|s| s.frame.clone()).collect();
        let expect: Vec<Vec<u8>> = asks.iter().map(|&(a, n)| data_frame(&want, a, n)).collect();
        assert_eq!(
            got, expect,
            "exactly the requested slices, in the radio's order"
        );
        assert_eq!(got[1], got[2], "a repeated request is served again");
        for (s, &(a, n)) in serves(&seen).iter().zip(&asks) {
            assert_eq!(s.request, message(cmd::REQUEST, mode::NORMAL, a, n, &[]));
        }
        // the slices the radio skipped equal the backup, so the radio now holds the approved image
        assert_eq!(radio.image(), want);
        assert!(!seen.iter().any(|s| matches!(s, Seen::Send(f) if f[3..5] == cmd::WRITE.to_be_bytes() || f[3..5] == cmd::ANNOUNCE.to_be_bytes())));
    }

    #[test]
    fn the_backup_is_saved_before_the_first_data_frame_and_never_sent_as_one() {
        let backup = rq_base();
        let mut radio = FakeRadio::new(backup.clone(), Who::Normal).requesting(&[(56, 8)]);
        let mut m = machine(approved());
        let seen = drive(m.as_mut(), &mut radio, false);
        let saved = seen
            .iter()
            .position(|s| *s == Seen::Saved(backup.clone()))
            .expect("the backup is saved");
        let first = seen
            .iter()
            .position(|s| matches!(s, Seen::Serve(_)))
            .expect("a data frame");
        assert!(saved < first);
        // the first frames are the enter, the ident and the backup reads
        assert!(matches!(&seen[0], Seen::Send(f) if f[3..5] == cmd::ENTER.to_be_bytes()));
    }

    #[test]
    fn a_request_outside_the_image_is_a_serve_with_no_frame() {
        let mut radio = FakeRadio::new(rq_base(), Who::Normal).requesting(&[(168, 10)]);
        let mut m = machine(approved());
        let seen = drive(m.as_mut(), &mut radio, true);
        let s = serves(&seen);
        assert_eq!(s.len(), 1);
        assert!(s[0].frame.is_empty());
        assert_eq!(
            s[0].request,
            message(cmd::REQUEST, mode::NORMAL, 168, 10, &[])
        );
    }

    #[test]
    fn a_frame_that_is_no_request_ends_the_run_and_a_changed_backup_ends_it_before_the_request() {
        let mut m = machine(approved());
        let mut radio = FakeRadio::new(rq_base(), Who::Normal);
        let _ = drive(m.as_mut(), &mut radio, false); // no asks: ends with the zero request only after the backup
        let mut m = machine(approved());
        let mut radio = FakeRadio::new(rq_base(), Who::Normal).requesting(&[]);
        let _ = radio.next_request(); // the zero-count request is consumed: the machine waits for a request
        let mut pending = m.start(0);
        let mut guard = 0;
        while !pending.iter().any(|a| matches!(a, Action::Failed(_))) && guard < 100 {
            guard += 1;
            let mut feeds = Vec::new();
            for a in pending.drain(..) {
                if let Action::Send(f) = a {
                    if let Reply::Packet(r) = radio.handle(&f) {
                        feeds.push(r);
                    }
                }
            }
            if feeds.is_empty() {
                feeds.push(ans(cmd::READ, &[1, 2, 3]));
            }
            for f in feeds {
                pending.extend(m.feed(&f, 1));
            }
        }
        assert!(pending
            .iter()
            .any(|a| matches!(a, Action::Failed(f) if f.reason == Reason::UnexpectedAnswer)));
        // a changed backup: the radio holds another image than the approved backup
        let mut other = rq_base();
        other[60] ^= 0xFF;
        let mut radio = FakeRadio::new(other, Who::Normal).requesting(&[(56, 8)]);
        let mut m = machine(approved());
        let seen = drive(m.as_mut(), &mut radio, false);
        assert!(serves(&seen).is_empty(), "{seen:?}");
        assert!(matches!(
            seen.last(),
            Some(Seen::Failed(Reason::UnexpectedAnswer))
        ));
    }
}

// ---------------------------------------------------------------------------------------------- padded write

/// The padded write (schema 0.3.22, P38): the machine of the identity TP1A with the made-up firmware PD-1.0 sends its
/// stream blocks in the padded request framing, the kit's gate admits each on the entry `wr_block_padded`, and the fake
/// radio of that firmware takes only that form.
mod padded_write {
    use super::*;

    use crate::proto::{
        padded_request, request_framing, write_padded, writes_padded, PADDED_FIRMWARE,
    };

    fn pd_doc(name: &str) -> Value {
        let mut d = doc(two_zones(), name);
        d["header"]["firmware"] = json!(PADDED_FIRMWARE);
        d
    }

    pub(super) fn pd_base() -> Vec<u8> {
        image::encode(&tp_codec(), &pd_doc("Dor1")).unwrap()
    }

    pub(super) fn pd_edited() -> Vec<u8> {
        image::encode(&tp_codec(), &pd_doc("Xyz9")).unwrap()
    }

    fn pd_identity() -> Identity {
        identity(&pd_base()).unwrap()
    }

    fn padded_radio() -> FakeRadio {
        FakeRadio::new(pd_base(), Who::Normal).with_padded_writes()
    }

    fn block_frames(run: &Run) -> Vec<Vec<u8>> {
        run.sent()
            .into_iter()
            .filter(|f| f.get(3..5) == Some(&cmd::WRITE.to_be_bytes()[..]) || f.len() == 80)
            .collect()
    }

    #[test]
    fn only_the_made_up_firmware_of_a_listed_model_writes_padded() {
        assert!(writes_padded(&pd_identity()));
        assert!(!writes_padded(&tp1a()));
        let other = Identity {
            model: "TP1B".into(),
            ..pd_identity()
        };
        assert!(!writes_padded(&other));
    }

    #[test]
    fn the_driver_pack_selects_the_padded_machine_for_that_identity_only() {
        for (id, padded) in [(pd_identity(), true), (tp1a(), false)] {
            let backup = if padded { pd_base() } else { base() };
            let new = if padded { pd_edited() } else { edited() };
            let mut m =
                <TpGate as DriverPack>::write_machine(&id, approve(&backup, new).unwrap()).unwrap();
            let mut r = FakeRadio::new(backup.clone(), Who::Normal);
            if padded {
                r = r.with_padded_writes();
            }
            let out = run_as_id::<TpGate>(m.as_mut(), &mut r, GatePath::Write, &backup, 0, &id);
            assert_eq!(out.end(), &Action::Done(Outcome::Completed), "{padded}");
            let blocks = block_frames(&out);
            assert!(!blocks.is_empty());
            assert!(blocks.iter().all(|f| (f.len() == 80) == padded));
        }
    }

    #[test]
    fn a_padded_write_ends_ok_and_every_block_is_a_strict_padded_frame_the_gate_admitted() {
        for chunk in [0, 1] {
            let (backup, new) = (pd_base(), pd_edited());
            let mut m = write_padded(approve(&backup, new.clone()).unwrap()).unwrap();
            let mut r = padded_radio();
            let out = run_as_id::<TpGate>(
                &mut m,
                &mut r,
                GatePath::Write,
                &backup,
                chunk,
                &pd_identity(),
            );
            assert_eq!(out.end(), &Action::Done(Outcome::Completed));
            assert_eq!(r.image(), new);
            let framing = request_framing();
            let blocks = block_frames(&out);
            assert!(!blocks.is_empty());
            for f in blocks {
                assert_eq!(f.len(), framing.size());
                let valid = framing.strict_valid(&f).expect("a strict padded frame");
                assert_eq!(padded_request(valid), f);
                assert_eq!(payload(valid)[..2], cmd::WRITE.to_be_bytes());
            }
            // every other frame of the write stays an unpadded packet
            let sent = out.sent();
            let others = sent.iter().filter(|f| f.len() != 80);
            assert!(others.count() >= 4);
        }
    }

    #[test]
    fn the_radio_of_that_firmware_refuses_an_unpadded_block_and_the_write_ends_with_a_nak() {
        let (backup, new) = (pd_base(), pd_edited());
        let mut m = write_image(approve(&backup, new).unwrap()).unwrap();
        let mut r = padded_radio();
        let out = run_as_id::<TpGate>(&mut m, &mut r, GatePath::Write, &backup, 0, &pd_identity());
        assert_eq!(out.failure().reason, Reason::Nak);
        assert_eq!(r.image(), pd_base());
    }

    #[test]
    fn the_fake_radio_takes_only_blocks_that_pass_the_strict_check() {
        let announce = announce_message(10, 172);
        let enter = message(
            cmd::ENTER,
            mode::PROGRAMMING,
            0,
            PASSWORD.len() as u16,
            PASSWORD,
        );
        let block = message(cmd::WRITE, mode::NORMAL, 0, 2, &[1, 2]);
        let good = padded_request(&block);
        let ok = |r: &mut FakeRadio, f: &[u8]| match r.handle(f) {
            Reply::Packet(p) => p[6] == proto::STATUS_OK,
            other => panic!("{other:?}"),
        };
        let mut bad_pad = good.clone();
        bad_pad[70] = 0;
        let sum = bad_pad[..79].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        bad_pad[79] = sum;
        let mut bad_sum = good.clone();
        bad_sum[79] ^= 1;
        for (frame, accepted) in [
            (good.clone(), true),
            (block.clone(), false),
            (bad_pad, false),
            (bad_sum, false),
            (good[..79].to_vec(), false),
        ] {
            let mut r = padded_radio();
            assert!(ok(&mut r, &enter));
            assert!(ok(&mut r, &announce));
            assert_eq!(ok(&mut r, &frame), accepted);
        }
    }

    #[test]
    fn a_dry_run_gates_every_padded_block_on_the_write_path() {
        let g = pack_gate::<TpGate>(GatePath::Write, &pd_identity()).unwrap();
        let framing = request_framing();
        let block = message(cmd::WRITE, mode::NORMAL, 0, 4, &[1, 2, 3, 4]);
        let padded = padded_request(&block);
        let admitted = g.check(&padded).unwrap();
        assert_eq!(admitted.entry(), "wr_block_padded");
        assert_eq!(admitted.bytes(), &padded[..]);
        assert_eq!(framing.strict_valid(&padded), Some(&block[..]));
        // the unpadded packet is still the business of wr_block, and a padded frame is not admitted as one
        assert_eq!(g.check(&block).unwrap().entry(), "wr_block");
        let read = pack_gate::<TpGate>(GatePath::Read, &pd_identity()).unwrap();
        assert!(read.check(&padded).is_err());
    }
}

// ---- the diagnostic region read and the record read (schema 0.3.20, P40 and P46) ----

#[test]
fn a_diagnostic_region_is_read_in_chunks_on_the_read_path() {
    use crate::fake_radio::diagnostic_blob;
    for (region, size) in [(1u32, 100usize), (2, 40)] {
        let blob = diagnostic_blob(region).unwrap();
        assert_eq!(blob.len(), size);
        let mut m = proto::diagnostic_read(region).unwrap();
        let out = run(&mut m, &mut radio(base()));
        assert_eq!(out.end(), &Action::Done(Outcome::Image(blob)));
        // enter, size, ceil(size / 32) chunk reads, leave
        assert_eq!(out.sent().len(), 3 + size.div_ceil(32));
        assert!(out
            .acts()
            .iter()
            .all(|a| !matches!(a, Action::SaveBackup(_))));
        // every frame was admitted by an entry of the read allowlist
        let g = gate(GatePath::Read);
        let ids: Vec<String> = out
            .sent()
            .iter()
            .map(|f| g.check(f).unwrap().entry().to_string())
            .collect();
        assert_eq!(&ids[..2], ["rd_diag_enter", "rd_diag_size"]);
        assert!(ids[2..ids.len() - 1].iter().all(|i| i == "rd_diag_chunk"));
        assert_eq!(ids.last().unwrap(), "rd_leave");
    }
    // an undeclared region is no machine
    assert!(proto::diagnostic_read(3).is_err());
}

#[test]
fn a_diagnostic_size_above_the_maximum_or_zero_stops_before_any_chunk() {
    for (region, size) in [(1u8, 129u16), (2, 65), (1, 0)] {
        let mut m = proto::diagnostic_read(u32::from(region)).unwrap();
        let out = run(
            &mut m,
            &mut radio(base()).with_diagnostic_size(region, size),
        );
        let f = out.failure();
        assert_eq!(
            (f.reason, f.step.as_str()),
            (Reason::UnexpectedAnswer, "diagnostic_read")
        );
        assert!(f.key.as_deref().unwrap().contains(&format!("size {size}")));
        assert_eq!(out.sent().len(), 2);
    }
}

#[test]
fn a_broken_diagnostic_answer_fails_the_run() {
    let mut m = proto::diagnostic_read(1).unwrap();
    let out = run(&mut m, &mut radio(base()).with_fault(Fault::Nak(2)));
    assert_eq!(
        (out.failure().reason, out.failure().step.as_str()),
        (Reason::Nak, "diag_read")
    );
    // a radio that is not in the diagnostic mode refuses the size query
    let mut m = proto::diagnostic_read(1).unwrap();
    let out = run(&mut m, &mut radio(base()).with_fault(Fault::NoAnswer(0)));
    assert_eq!(out.failure().step, "diag_enter");
}

#[test]
fn a_record_is_read_by_id_and_sub_selector_on_the_read_path() {
    let image = base();
    let mut m = proto::record_read(1, 0).unwrap();
    let out = run(&mut m, &mut radio(image.clone()).with_open_records());
    assert_eq!(
        out.end(),
        &Action::Done(Outcome::Image(
            image[CHANNELS_AT..CHANNELS_AT + 16].to_vec()
        ))
    );
    assert_eq!(out.sent().len(), 1);
    let g = gate(GatePath::Read);
    assert_eq!(g.check(&out.sent()[0]).unwrap().entry(), "rd_entry");
    // a refusal of the radio names the step and the record
    let mut m = proto::record_read(1, 1).unwrap();
    let out = run(
        &mut m,
        &mut radio(image).with_open_records().with_fault(Fault::Nak(0)),
    );
    assert_eq!(out.failure().step, "read_entry");
    assert_eq!(out.failure().key.as_deref(), Some("1/1"));
    assert!(proto::record_read(1, 9).is_err());
    assert!(proto::record_read(9, 0).is_err());
}

#[test]
fn the_new_read_frames_are_read_entries_and_no_write_set_entry() {
    let spec = crate::tp_spec().dictionary("protocol.json").unwrap();
    let write: Vec<&str> = spec["write_set"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    let read: Vec<&str> = spec["read_allowlist"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    for id in ["rd_diag_enter", "rd_diag_size", "rd_diag_chunk"] {
        assert!(read.contains(&id) && !write.contains(&id), "{id}");
    }
    // no new entry has an opt-in
    for e in spec["read_allowlist"].as_array().unwrap() {
        assert!(e.get("opt_in").is_none(), "{e}");
    }
    // the diagnostic frames are admitted on the read path; a mode outside the entry is refused
    let g = gate(GatePath::Read);
    assert!(g.check(&message(cmd::DIAG_SIZE, 1, 0, 0, &[])).is_ok());
    assert!(g.check(&message(cmd::DIAG_SIZE, 16, 0, 0, &[])).is_err());
    assert!(g.check(&message(cmd::DIAG_READ, 1, 0, 65, &[])).is_err());
    assert!(g.check(&message(cmd::DIAG_ENTER, 0x4D, 0, 0, &[])).is_err());
}

// ---- the file-management session (schema 0.3.23, P42) ----

#[test]
fn the_file_list_and_exports_run_on_the_read_path_and_send_only_declared_frames() {
    use crate::fake_radio::{file_content, FILES};
    let mut m = proto::files_list().unwrap();
    let out = run(&mut m, &mut radio(base()));
    let Action::Done(Outcome::Values(items)) = out.end() else {
        panic!("{:?}", out.end())
    };
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].1, json!({"name": "alpha.dat", "size": 100}));
    assert_eq!(items[2].1, json!({"name": "gamma.dat", "size": 0}));
    // open, count, three entries, close
    assert_eq!(out.sent().len(), 6);
    let g = gate(GatePath::Read);
    let ids: Vec<String> = out
        .sent()
        .iter()
        .map(|f| g.check(f).unwrap().entry().to_string())
        .collect();
    assert_eq!(
        ids,
        [
            "rd_file_open",
            "rd_file_count",
            "rd_file_entry",
            "rd_file_entry",
            "rd_file_entry",
            "rd_file_close"
        ]
    );
    for (index, (_, size)) in FILES.iter().enumerate() {
        let mut m = proto::files_export(index).unwrap();
        let out = run(&mut m, &mut radio(base()));
        assert_eq!(
            out.end(),
            &Action::Done(Outcome::Image(file_content(index).unwrap()))
        );
        assert_eq!(out.sent().len(), 5 + size.div_ceil(32));
        let ids: Vec<String> = out
            .sent()
            .iter()
            .map(|f| g.check(f).unwrap().entry().to_string())
            .collect();
        assert_eq!(
            &ids[..4],
            [
                "rd_file_open",
                "rd_file_count",
                "rd_file_entry",
                "rd_file_select"
            ]
        );
        assert!(ids[4..ids.len() - 1].iter().all(|i| i == "rd_file_read"));
        assert_eq!(ids.last().unwrap(), "rd_file_close");
        // none of the frames enters programming mode or reads the image
        for f in out.sent() {
            let command = u16::from_be_bytes([f[3], f[4]]);
            assert!(![cmd::ENTER, cmd::READ, cmd::WRITE, cmd::READ_ENTRY].contains(&command));
        }
        assert!(out
            .acts()
            .iter()
            .all(|a| !matches!(a, Action::SaveBackup(_))));
    }
}

#[test]
fn an_open_in_a_write_mode_and_a_delete_are_refused_by_both_gates() {
    let open_write = message(cmd::FILE_OPEN, mode::FILE_WRITE, 0, 0, &[]);
    let delete = message(cmd::FILE_DELETE, mode::NORMAL, 0, 0, &[]);
    for f in [&open_write, &delete] {
        assert!(gate(GatePath::Read).check(f).is_err());
        assert!(gate(GatePath::Write).check(f).is_err());
    }
    assert!(gate(GatePath::Read)
        .check(&message(cmd::FILE_OPEN, mode::FILE_READ, 0, 0, &[]))
        .is_ok());
    // an entry index and a chunk length outside the rules
    assert!(gate(GatePath::Read)
        .check(&message(cmd::FILE_ENTRY, 0, 8, 0, &[]))
        .is_err());
    assert!(gate(GatePath::Read)
        .check(&message(cmd::FILE_READ, 0, 0, 33, &[]))
        .is_err());
}

#[test]
fn a_file_select_over_the_maximum_or_a_short_chunk_fails_the_export() {
    let mut m = proto::files_export(0).unwrap();
    let out = run(&mut m, &mut radio(base()).with_file_select_size(300));
    assert_eq!(out.failure().step, "file_select");
    assert!(out.sent().iter().all(|f| f[4] != 0x05 || f[3] != 0x55));
    let mut m = proto::files_export(0).unwrap();
    let out = run(&mut m, &mut radio(base()).with_short_chunks());
    assert_eq!(
        (out.failure().reason, out.failure().step.as_str()),
        (Reason::UnexpectedAnswer, "file_read")
    );
    let mut m = proto::files_export(3).unwrap();
    let out = run(&mut m, &mut radio(base()));
    assert_eq!(out.failure().step, "file_count");
    assert_eq!(out.sent().len(), 2);
    // an answer of the wrong form, and a radio that is not asked
    let mut m = proto::files_list().unwrap();
    let out = run(&mut m, &mut radio(base()).with_fault(Fault::Nak(1)));
    assert_eq!(
        (out.failure().reason, out.failure().step.as_str()),
        (Reason::Nak, "file_count")
    );
    let mut fake = radio(base());
    assert!(matches!(
        fake.handle(&message(cmd::FILE_COUNT, 0, 0, 0, &[])),
        Reply::Packet(p) if p[6] == proto::STATUS_NAK
    ));
}

#[test]
fn the_file_frames_are_read_entries_and_no_write_set_entry() {
    let spec = crate::tp_spec().dictionary("protocol.json").unwrap();
    let ids = |k: &str| -> Vec<String> {
        spec[k]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap().to_string())
            .collect()
    };
    let (read, write) = (ids("read_allowlist"), ids("write_set"));
    for id in [
        "rd_file_open",
        "rd_file_count",
        "rd_file_entry",
        "rd_file_select",
        "rd_file_read",
        "rd_file_close",
    ] {
        assert!(
            read.contains(&id.to_string()) && !write.contains(&id.to_string()),
            "{id}"
        );
    }
}

#[test]
fn the_file_hooks_refuse_a_malformed_answer() {
    use rigpack_proto::{AnswerError, FileHooks};
    let h = proto::TpFiles;
    let ok = |c: u16, body: &[u8]| proto::answer(c, proto::STATUS_OK, body);
    assert!(h.open_answer(&ok(cmd::FILE_OPEN, &[1])).is_err());
    assert!(h.count_answer(&ok(cmd::FILE_COUNT, &[])).is_err());
    assert!(h.entry_answer(&ok(cmd::FILE_ENTRY, &[0])).is_err());
    assert!(h
        .entry_answer(&ok(cmd::FILE_ENTRY, &[0, 0, 1, 0xFF]))
        .is_err());
    assert!(h.select_answer(&ok(cmd::FILE_SELECT, &[1])).is_err());
    assert!(h.chunk_answer(&ok(cmd::FILE_READ, &[1])).is_err());
    assert!(h.close_answer(&ok(cmd::FILE_CLOSE, &[1])).is_err());
    assert_eq!(
        h.close_answer(&ok(cmd::FILE_OPEN, &[])),
        Err(AnswerError::Unexpected)
    );
}

#[test]
fn a_password_request_at_the_enter_step_ends_the_run_after_one_frame() {
    // the made-up password-request answer; the pack has no password mode, so the machine refuses at the enter step
    let mut m = read_image().unwrap();
    assert_eq!(m.mode(), Mode::NotEntered);
    let first = m.start(0);
    assert!(matches!(first.last(), Some(Action::Wait(_))));
    let asked = proto::answer(cmd::ENTER, proto::STATUS_PASSWORD, &[]);
    let out = m.feed(&asked, 1);
    assert_eq!(
        out,
        vec![Action::Failed(Failure {
            reason: Reason::Nak,
            step: "enter".to_string(),
            address: None,
            key: Some(proto::PASSWORD_REQUESTED.to_string()),
        })]
    );
    // the mode counts as entered, so the session core leaves it; the machine sent no second enter or password frame
    assert_eq!(m.mode(), Mode::Entered);
    assert!(m.feed(&asked, 2).is_empty());
}

#[test]
fn a_radio_that_asks_for_a_password_gets_the_enter_frame_only() {
    let mut m = read_image().unwrap();
    let mut r = radio(base()).asking_for_password();
    let out = run(&mut m, &mut r);
    assert_eq!(out.sent().len(), 1);
    let f = out.failure();
    assert_eq!(f.step, "enter");
    assert_eq!(f.key.as_deref(), Some(proto::PASSWORD_REQUESTED));
    assert_eq!(m.mode(), Mode::Entered);
    // the leave frame the driver sends: a made-up leave, answered by the radio that holds its mode
    let leave = m.leave_frame().unwrap();
    assert_eq!(leave.step, "leave");
    assert_eq!(leave.timeout_ms, 1500);
    let Reply::Packet(answer) = r.handle(&leave.frame) else {
        panic!("the radio answers the leave");
    };
    assert!(m.accepts_leave_answer(&answer));
    assert!(!m.accepts_leave_answer(&answer[..3]));
    assert!(!m.accepts_leave_answer(&proto::answer(cmd::LEAVE, proto::STATUS_NAK, &[])));
}

#[test]
fn the_mode_follows_the_machine() {
    // a refused enter: not entered, no leave to send
    let mut m = read_image().unwrap();
    let mut r = FakeRadio::with_password(base(), Who::Normal, b"wrong");
    let out = run(&mut m, &mut r);
    assert_eq!(out.sent().len(), 1);
    assert_eq!(m.mode(), Mode::NotEntered);
    // a failure after the enter: entered
    let mut m = read_image().unwrap();
    let mut r = radio(base()).with_fault(Fault::NoAnswer(2));
    run(&mut m, &mut r);
    assert_eq!(m.mode(), Mode::Entered);
    // a run that leaves: left; the machine's own leave unanswered: leaving
    let mut m = read_image().unwrap();
    run(&mut m, &mut radio(base()));
    assert_eq!(m.mode(), Mode::Left);
    let mut m = read_image().unwrap();
    let mut r = radio(base()).with_fault(Fault::NoAnswer(base().len() / 64 + 3));
    run(&mut m, &mut r);
    assert_eq!(m.mode(), Mode::Leaving);
}

// ---------------------------------------------------------------------------------------------- stamped write

/// The stamped write (schema 0.3.27, P52): the machine of the identity TP1A with the made-up firmware ID-1.0 sends the
/// stamp frame with the checked operator value after the image, the kit's gate admits it on the entry `wr_stamp`, and
/// the fake radio records the value. Every other identity writes as before.
mod stamped_write {
    use super::*;

    use rigpack_proto::{OperatorValues, ProtoError};

    use crate::proto::write_stamped;

    const FIRMWARE: &str = "ID-1.0";

    fn id_doc(name: &str) -> Value {
        let mut d = doc(two_zones(), name);
        d["header"]["firmware"] = json!(FIRMWARE);
        d
    }

    fn id_base() -> Vec<u8> {
        image::encode(&tp_codec(), &id_doc("Dor1")).unwrap()
    }

    fn id_edited() -> Vec<u8> {
        image::encode(&tp_codec(), &id_doc("Xyz9")).unwrap()
    }

    fn id_identity() -> Identity {
        identity(&id_base()).unwrap()
    }

    fn values(v: &str) -> OperatorValues {
        let slots = <TpGate as DriverPack>::operator_slots(&id_identity());
        let supplied = [("tp_unit_id".to_string(), v.to_string())].into();
        rigpack_proto::operator_value::check(&slots, &supplied).unwrap()
    }

    fn stamped(unit: &str, chunk: usize) -> (Run, FakeRadio) {
        let (backup, new) = (id_base(), id_edited());
        let mut m = <TpGate as DriverPack>::write_machine_with(
            &id_identity(),
            approve(&backup, new).unwrap(),
            &values(unit),
        )
        .unwrap();
        let mut r = FakeRadio::new(backup.clone(), Who::Normal);
        let out = run_as_id::<TpGate>(
            m.as_mut(),
            &mut r,
            GatePath::Write,
            &backup,
            chunk,
            &id_identity(),
        );
        (out, r)
    }

    #[test]
    fn only_the_made_up_firmware_of_the_listed_model_declares_the_slot() {
        let slots = <TpGate as DriverPack>::operator_slots(&id_identity());
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].key, "tp_unit_id");
        assert_eq!(
            (slots[0].min, slots[0].max, slots[0].required),
            (1, 9999, true)
        );
        assert!(<TpGate as DriverPack>::operator_slots(&tp1a()).is_empty());
        let other = Identity {
            model: "TP1B".into(),
            ..id_identity()
        };
        assert!(<TpGate as DriverPack>::operator_slots(&other).is_empty());
    }

    #[test]
    fn the_stamp_frame_carries_the_checked_value_and_the_radio_receives_it() {
        for chunk in [0, 1] {
            let (out, r) = stamped("1234", chunk);
            assert_eq!(out.end(), &Action::Done(Outcome::Completed));
            assert_eq!(r.stamp(), Some(1234));
            assert_eq!(r.image(), id_edited());
            let sent = out.sent();
            let stamp: Vec<_> = sent
                .iter()
                .filter(|f| f.get(3..5) == Some(&cmd::STAMP.to_be_bytes()[..]) && f.len() == 12)
                .collect();
            assert_eq!(stamp.len(), 1);
            assert_eq!(*stamp[0], message(cmd::STAMP, mode::NORMAL, 1234, 0, &[]));
            // the stamp frame goes after the last stream block and before the leave
            let at = sent.iter().position(|f| f == stamp[0]).unwrap();
            assert_eq!(sent[at + 1], message(cmd::LEAVE, mode::NORMAL, 0, 0, &[]));
        }
    }

    #[test]
    fn a_value_outside_the_rule_never_reaches_the_radio_because_the_gate_refuses_it() {
        let (backup, new) = (id_base(), id_edited());
        let slots = <TpGate as DriverPack>::operator_slots(&id_identity());
        let mut m =
            write_stamped(approve(&backup, new).unwrap(), slots[0].clone(), 10_000).unwrap();
        let mut r = FakeRadio::new(backup.clone(), Who::Normal);
        let out = run_as_id::<TpGate>(&mut m, &mut r, GatePath::Write, &backup, 0, &id_identity());
        assert_eq!(out.code, Some("gate-refused"));
        assert!(out.refusal.is_some());
        assert!(!out
            .sent()
            .iter()
            .any(|f| f.get(3..5) == Some(&cmd::STAMP.to_be_bytes()[..])));
        assert_eq!(r.stamp(), None);
    }

    #[test]
    fn the_other_identities_write_as_before_and_send_no_stamp() {
        let id = tp1a();
        let (backup, new) = (base(), edited());
        let mut m = <TpGate as DriverPack>::write_machine_with(
            &id,
            approve(&backup, new).unwrap(),
            &OperatorValues::none(),
        )
        .unwrap();
        let mut r = FakeRadio::new(backup.clone(), Who::Normal);
        let out = run_as_id::<TpGate>(m.as_mut(), &mut r, GatePath::Write, &backup, 0, &id);
        assert_eq!(out.end(), &Action::Done(Outcome::Completed));
        assert_eq!(r.stamp(), None);
        assert!(!out
            .sent()
            .iter()
            .any(|f| f.get(3..5) == Some(&cmd::STAMP.to_be_bytes()[..])));
    }

    #[test]
    fn the_fake_radio_refuses_a_zero_unit_and_a_stamp_with_data() {
        let mut r = FakeRadio::new(id_base(), Who::Normal);
        let enter = message(
            cmd::ENTER,
            mode::PROGRAMMING,
            0,
            PASSWORD.len() as u16,
            PASSWORD,
        );
        assert!(matches!(r.handle(&enter), Reply::Packet(_)));
        for f in [
            message(cmd::STAMP, mode::NORMAL, 0, 0, &[]),
            message(cmd::STAMP, mode::NORMAL, 5, 1, &[1]),
        ] {
            match r.handle(&f) {
                Reply::Packet(p) => assert_eq!(p[6], proto::STATUS_NAK),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(r.stamp(), None);
        let _ = ProtoError::Spec {
            step: String::new(),
            message: String::new(),
        };
    }
}

// ------------------------------------------------------------------------------------------------ live items

fn live_pairs() -> Vec<(&'static str, Value)> {
    vec![("tone", json!(5)), ("gain", json!(12))]
}

fn values(pairs: &[(&str, Value)]) -> Action {
    Action::Done(Outcome::Values(
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    ))
}

#[test]
fn a_live_set_and_a_live_get_run_in_programming_mode() {
    let mut r = radio(base());
    let mut set = proto::live_set(&live_pairs()).unwrap();
    let out = run_write(&mut set, &mut r, &base());
    assert_eq!(out.end, Some(Action::Done(Outcome::Completed)));
    assert!(!r.entered());
    // enter, ident, one frame per item, leave
    assert_eq!(r.packets(), 5);
    let mut get = proto::live_get(&["tone", "gain"]).unwrap();
    assert_eq!(run(&mut get, &mut r).end, Some(values(&live_pairs())));
    assert!(!r.entered());
}

#[test]
fn the_live_factories_refuse_unknown_keys_bad_values_and_other_models() {
    for bad in [json!(16), json!(-1), json!("5"), json!(1.5)] {
        assert!(proto::live_set(&[("gain", bad)]).is_err());
    }
    assert!(proto::live_set(&[("tone", json!(10))]).is_err());
    assert!(proto::live_set(&[("volume", json!(1))]).is_err());
    assert!(proto::live_get(&["volume"]).is_err());
    let mut other = tp1a();
    other.model = "TP1B".to_string();
    assert!(TpGate::live_get_machine(&other, &["gain"]).is_err());
    assert!(TpGate::live_set_machine(&other, &[("gain", json!(1))]).is_err());
    assert!(TpGate::live_get_machine(&tp1a(), &["gain"]).is_ok());
    assert!(TpGate::live_set_machine(&tp1a(), &[("gain", json!(1))]).is_ok());
    assert!(TpGate::live_set_options(&tp1a()).is_empty());
}

#[test]
fn live_get_frames_are_read_path_frames_and_live_set_frames_only_write_path_frames() {
    for (key, value) in [("gain", 0), ("gain", 15), ("tone", 9)] {
        let item = proto::protocol().item(key).unwrap();
        let get = message(
            cmd::LIVE_GET,
            mode::NORMAL,
            0,
            item.get.len() as u16,
            item.get.as_bytes(),
        );
        let text = item.set.replace("{value}", &value.to_string());
        let set = message(
            cmd::LIVE_SET,
            mode::NORMAL,
            0,
            text.len() as u16,
            text.as_bytes(),
        );
        assert!(gate(GatePath::Read).check(&get).is_ok());
        assert!(gate(GatePath::Write).check(&get).is_ok());
        assert!(gate(GatePath::Read).check(&set).is_err());
        assert!(gate(GatePath::Write).check(&set).is_ok());
    }
}

#[test]
fn a_live_set_on_the_read_path_is_refused_by_the_gate() {
    let mut r = radio(base());
    let mut set = proto::live_set(&live_pairs()).unwrap();
    let out = run(&mut set, &mut r);
    assert_eq!(out.code, Some("gate-refused"));
    assert_eq!(r.live_value("tone"), Some(2));
}

#[test]
fn a_maintenance_identity_is_refused_by_the_live_machines() {
    let mut r = FakeRadio::new(base(), Who::Maintenance);
    let mut get = proto::live_get(&["gain"]).unwrap();
    let out = run(&mut get, &mut r);
    assert_eq!(
        out.end,
        Some(failed(Reason::UnexpectedAnswer, "ident", None))
    );
}

#[test]
fn a_refused_live_set_fails_the_machine_at_its_item() {
    let mut r = radio(base()).refusing_live_item("gain");
    let mut set = proto::live_set(&live_pairs()).unwrap();
    let out = run_write(&mut set, &mut r, &base());
    assert_eq!(
        out.end,
        Some(Action::Failed(Failure {
            reason: Reason::Nak,
            step: "live_set".to_string(),
            address: None,
            key: Some("gain".to_string()),
        }))
    );
    assert_eq!(r.live_value("tone"), Some(5));
    assert_eq!(r.live_value("gain"), Some(7));
}

#[test]
fn a_dropped_link_at_a_live_set_ends_the_write() {
    let mut r = radio(base()).dropping_at_live_set();
    let mut set = proto::live_set(&live_pairs()).unwrap();
    let out = run_write(&mut set, &mut r, &base());
    assert_eq!(out.code, Some("write-disconnected"));
    assert_eq!(r.live_value("tone"), Some(2));
}

#[test]
fn an_ignored_live_set_is_acknowledged_and_keeps_the_old_value() {
    let mut r = radio(base()).ignoring_live_item("gain");
    let mut set = proto::live_set(&live_pairs()).unwrap();
    let out = run_write(&mut set, &mut r, &base());
    assert_eq!(out.end, Some(Action::Done(Outcome::Completed)));
    let mut get = proto::live_get(&["tone", "gain"]).unwrap();
    let want = [("tone", json!(5)), ("gain", json!(7))];
    assert_eq!(run(&mut get, &mut r).end, Some(values(&want)));
}

#[test]
fn the_listed_set_frames_are_the_set_frames_the_live_set_machine_sends() {
    let pairs = live_pairs();
    let listed = TpGate::live_set_frames(&tp1a(), &pairs).unwrap();
    assert_eq!(listed.len(), pairs.len());
    let mut r = radio(base());
    let mut set = proto::live_set(&pairs).unwrap();
    let out = run_write(&mut set, &mut r, &base());
    let sent: Vec<Vec<u8>> = out
        .sent()
        .into_iter()
        .filter(|f| f.get(3..5) == Some(&cmd::LIVE_SET.to_be_bytes()[..]))
        .map(|f| f.to_vec())
        .collect();
    assert_eq!(listed, sent);
    let mut other = tp1a();
    other.model = "TP1B".to_string();
    assert!(TpGate::live_set_frames(&other, &pairs).is_err());
    assert!(TpGate::live_set_frames(&tp1a(), &[("gain", json!(16))]).is_err());
    assert!(TpGate::live_set_frames(&tp1a(), &[("volume", json!(1))]).is_err());
}

#[test]
fn a_locked_fake_radio_echoes_the_phrase_in_the_unlock_answer_only_when_asked_to() {
    use crate::proto::{answer, check_answer, checksum, UNLOCK_SYNC};
    let unlock = |phrase: &[u8; 4]| {
        let mut f = vec![UNLOCK_SYNC];
        f.extend_from_slice(phrase);
        f.push(checksum(&f));
        f
    };
    let body = |r: &mut FakeRadio, phrase: &[u8; 4]| match r.handle(&unlock(phrase)) {
        Reply::Packet(p) => p,
        other => panic!("{other:?}"),
    };
    let make = || FakeRadio::new(base(), Who::Normal).locked(b"kx9 ");
    // without the option the answer is the plain one
    let plain = body(&mut make(), b"kx9 ");
    assert_eq!(plain, answer(cmd::UNLOCK, proto::STATUS_OK, &[]));
    // padded and plain echoes are good answers that hold the phrase
    for (echo, want) in [(Echo::Padded, &b"kx9 "[..]), (Echo::Plain, &b"kx9"[..])] {
        let p = body(&mut make().echoing(echo), b"kx9 ");
        assert_eq!(check_answer(cmd::UNLOCK, &p).unwrap(), want);
        assert_eq!(p, answer(cmd::UNLOCK, proto::STATUS_OK, want));
    }
    // a wrong phrase is refused and echoes nothing
    let refused = body(&mut make().echoing(Echo::Padded), b"zzzz");
    assert_eq!(refused, answer(cmd::UNLOCK, proto::STATUS_NAK, &[]));
}
