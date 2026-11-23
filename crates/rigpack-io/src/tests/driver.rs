//! The driver (G3, R10) against the toyclone fake radio, wrapped in a test-only stream transport with a virtual
//! clock. Data-free: the images are built here (header and zeros).

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rigpack_pack_toyclone::driver::{TcNarrowRead, TcTamperedBackup};
use rigpack_pack_toyclone::fake_radio::{DropAt, FakeRadio};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{
    DriverPack, GatePath, GatedFrame, Identity, Millis, PolicyRefusal, Reason, Refusal,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::driver::{check_identity, plan, session};
use crate::{
    Clock, Control, Driver, DriverError, DriverOptions, DryRunPlan, IoError, Opener, Report,
    SentFrame, SerialOpener, StreamTransport, SystemClock, Written,
};

const SIZE_A: usize = 1734;
const SIZE_B: usize = 3334;
/// The answer latency of the test link.
const LATENCY: Millis = 3;

/// An image of the made-up TC-1: magic, model code, firmware, zeros.
fn image(model: &str, firmware: &str, size: usize) -> Vec<u8> {
    let mut v = vec![0u8; size];
    v[..4].copy_from_slice(b"TCIM");
    v[4..8].copy_from_slice(model.as_bytes());
    let mut fw = firmware.as_bytes().to_vec();
    fw.resize(8, b' ');
    v[8..16].copy_from_slice(&fw);
    v
}

/// What the radio holds before the write.
fn held() -> Vec<u8> {
    image("TC1A", "1.01", SIZE_A)
}

/// The image to write: one channel byte changed.
fn edited() -> Vec<u8> {
    let mut v = held();
    v[200] = 0x5a;
    v
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
enum Ev {
    Open(Millis),
    Control(Millis, Control),
    Send(Millis, SentFrame),
}

#[derive(Default)]
struct Knobs {
    /// Open attempts (1 for the first) that fail with an io error.
    fail_opens: Vec<usize>,
    /// Open attempts whose link never answers.
    silent_opens: Vec<usize>,
    /// Sends (0 for the first) that fail with `Disconnected`.
    disconnect_sends: Vec<usize>,
    fail_apply: bool,
    recv_error: bool,
}

type Hook = Box<dyn FnMut(&SentFrame)>;
type Knob = Box<dyn Fn(&mut Knobs)>;

/// The fake radio, a virtual clock and what the links saw, shared by the opener, its links and the clock.
#[derive(Clone)]
struct Bench {
    radio: Rc<RefCell<FakeRadio>>,
    now: Rc<Cell<Millis>>,
    events: Rc<RefCell<Vec<Ev>>>,
    recvs: Rc<Cell<usize>>,
    knobs: Rc<RefCell<Knobs>>,
    hook: Rc<RefCell<Option<Hook>>>,
}

impl Bench {
    fn new(radio: FakeRadio) -> Bench {
        Bench {
            radio: Rc::new(RefCell::new(radio)),
            now: Rc::new(Cell::new(0)),
            events: Rc::default(),
            recvs: Rc::default(),
            knobs: Rc::default(),
            hook: Rc::default(),
        }
    }

    fn knobs(self, f: impl FnOnce(&mut Knobs)) -> Bench {
        f(&mut self.knobs.borrow_mut());
        self
    }

    fn clock(&self) -> TestClock {
        TestClock(Rc::clone(&self.now))
    }

    fn sent(&self) -> Vec<SentFrame> {
        self.events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                Ev::Send(_, f) => Some(f.clone()),
                _ => None,
            })
            .collect()
    }

    fn opens(&self) -> Vec<Millis> {
        self.events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                Ev::Open(t) => Some(*t),
                _ => None,
            })
            .collect()
    }

    fn write_frames(&self) -> usize {
        self.sent()
            .iter()
            .filter(|f| f.path == GatePath::Write)
            .count()
    }

    fn block_writes(&self) -> usize {
        self.sent().iter().filter(|f| f.entry == "wr_block").count()
    }
}

struct TestClock(Rc<Cell<Millis>>);

impl Clock for TestClock {
    fn sleep(&mut self, ms: Millis) {
        self.0.set(self.0.get() + ms);
    }
}

struct Link {
    bench: Bench,
    silent: bool,
    pending: Option<(Millis, Vec<u8>)>,
}

impl Opener for Bench {
    fn open(&mut self) -> crate::Result<Box<dyn StreamTransport>> {
        self.events.borrow_mut().push(Ev::Open(self.now.get()));
        let n = self.opens().len();
        let knobs = self.knobs.borrow();
        if knobs.fail_opens.contains(&n) {
            return Err(IoError::Io {
                operation: "open test".into(),
                source: std::io::Error::other("refused"),
            });
        }
        if !self.radio.borrow_mut().reopen() {
            return Err(IoError::Disconnected);
        }
        Ok(Box::new(Link {
            bench: self.clone(),
            silent: knobs.silent_opens.contains(&n),
            pending: None,
        }))
    }
}

impl StreamTransport for Link {
    fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
        let b = &self.bench;
        let index = b.sent().len();
        if b.knobs.borrow().disconnect_sends.contains(&index) || !b.radio.borrow().connected() {
            return Err(IoError::Disconnected);
        }
        let f = SentFrame {
            path: frame.path(),
            entry: frame.entry().to_string(),
            bytes: frame.into_send(),
        };
        if let Some(h) = b.hook.borrow_mut().as_mut() {
            h(&f);
        }
        let answer = b.radio.borrow_mut().answer(&f.bytes);
        let now = b.now.get();
        b.events.borrow_mut().push(Ev::Send(now, f));
        self.pending = answer.filter(|_| !self.silent).map(|a| (now + LATENCY, a));
        Ok(())
    }

    fn recv(&mut self, deadline: Millis) -> crate::Result<Vec<u8>> {
        let b = &self.bench;
        b.recvs.set(b.recvs.get() + 1);
        if b.knobs.borrow().recv_error {
            return Err(IoError::Io {
                operation: "read".into(),
                source: std::io::Error::other("test"),
            });
        }
        if let Some((at, bytes)) = self.pending.take().filter(|(at, _)| *at <= deadline) {
            b.now.set(b.now.get().max(at));
            return Ok(bytes);
        }
        if !b.radio.borrow().connected() {
            return Err(IoError::Disconnected);
        }
        b.now.set(b.now.get().max(deadline));
        Err(IoError::Timeout)
    }

    fn now(&self) -> Millis {
        self.bench.now.get()
    }

    fn apply(&mut self, control: Control) -> crate::Result<()> {
        let b = &self.bench;
        if b.knobs.borrow().fail_apply {
            return Err(IoError::Unsupported("line".into()));
        }
        if let Control::Line(s) = &control {
            b.radio.borrow_mut().set_line_rate(s.rate);
        }
        b.events
            .borrow_mut()
            .push(Ev::Control(b.now.get(), control));
        Ok(())
    }
}

/// A fresh, empty backup directory.
fn backup_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rigpack-driver-unit-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn live(dir: &Path) -> DriverOptions {
    DriverOptions {
        live: true,
        backup_dir: Some(dir.to_path_buf()),
        reconnect_attempts: 5,
        reconnect_delay_ms: 250,
    }
}

fn write_with<P: DriverPack + 'static>(
    bench: &Bench,
    options: DriverOptions,
    image: Vec<u8>,
) -> Result<Report, DriverError> {
    let driver = Driver::<P>::new("toyclone", options);
    let mut opener = bench.clone();
    driver.write(image, &mut opener, &mut bench.clock())
}

fn write(bench: &Bench, options: DriverOptions, image: Vec<u8>) -> Result<Report, DriverError> {
    write_with::<TcGate>(bench, options, image)
}

fn written(r: Result<Report, DriverError>) -> Written {
    match r {
        Ok(Report::Written(w)) => w,
        other => panic!("expected a live write, got {other:?}"),
    }
}

fn dry(r: Result<Report, DriverError>) -> DryRunPlan {
    match r {
        Ok(Report::DryRun(p)) => p,
        other => panic!("expected a dry run, got {other:?}"),
    }
}

fn err(r: Result<Report, DriverError>) -> DriverError {
    r.expect_err("the write must fail")
}

fn untouched(b: &Bench) {
    assert!(b.events.borrow().is_empty(), "{:?}", b.events.borrow());
    assert_eq!(b.recvs.get(), 0);
}

#[test]
fn without_the_live_flag_the_driver_plans_and_touches_nothing() {
    let dir = backup_dir("dry");
    for options in [
        DriverOptions::default(),
        DriverOptions {
            backup_dir: Some(dir.clone()),
            ..DriverOptions::default()
        },
    ] {
        let b = Bench::new(FakeRadio::new(held()));
        let has_dir = options.backup_dir.is_some();
        let p = dry(write(&b, options, edited()));
        untouched(&b);
        assert_eq!(
            p.identity,
            Identity {
                model: "TC1A".into(),
                firmware: "1.01".into(),
                size: SIZE_A
            }
        );
        assert_eq!(p.image_size, SIZE_A);
        let sessions: Vec<_> = p
            .sessions
            .iter()
            .map(|s| (s.name, s.path, s.read_blocks, s.write_blocks))
            .collect();
        assert_eq!(
            sessions,
            [
                ("backup", GatePath::Read, 7, 0),
                ("write", GatePath::Write, 7, 7),
                ("read-back", GatePath::Read, 7, 0)
            ]
        );
        let want: &[&str] = if has_dir {
            &["live flag"]
        } else {
            &["live flag", "backup directory"]
        };
        assert_eq!(p.missing, want);
        assert_eq!(b.radio.borrow().image(), held());
    }
}

#[test]
fn the_kit_defaults() {
    let d = DriverOptions::default();
    assert!(!d.live && d.backup_dir.is_none());
    assert_eq!(
        d.reconnect_attempts,
        crate::driver::DEFAULT_RECONNECT_ATTEMPTS
    );
    assert_eq!(
        d.reconnect_delay_ms,
        crate::driver::DEFAULT_RECONNECT_DELAY_MS
    );
    // the wall clock waits
    let t = std::time::Instant::now();
    SystemClock.sleep(2);
    assert!(t.elapsed() >= std::time::Duration::from_millis(2));
}

#[test]
fn image_only_checks_come_before_any_frame_in_dry_run_and_live() {
    let dir = backup_dir("image-checks");
    for options in [DriverOptions::default(), live(&dir)] {
        let b = Bench::new(FakeRadio::new(held()));
        let mut unknown = edited();
        unknown[4..8].copy_from_slice(b"TC9Z");
        let e = err(write(&b, options.clone(), unknown));
        assert_eq!(e.code(), "image-unknown");
        let e = err(write(&b, options.clone(), edited()[..SIZE_A - 1].to_vec()));
        assert_eq!(e.code(), "image-size-plan");
        assert!(matches!(
            e,
            DriverError::ImageSizePlan {
                image: 1733,
                plan: 1734,
                ..
            }
        ));
        let text = e.to_string();
        assert!(text.contains("1733") && text.contains("1734"), "{text}");
        untouched(&b);
    }
}

#[test]
fn a_live_write_needs_an_existing_backup_directory() {
    let dir = backup_dir("no-dir");
    let file = dir.join("a-file");
    fs::write(&file, b"x").unwrap();
    for path in [None, Some(dir.join("missing")), Some(file)] {
        let b = Bench::new(FakeRadio::new(held()));
        let options = DriverOptions {
            live: true,
            backup_dir: path.clone(),
            ..DriverOptions::default()
        };
        let e = err(write(&b, options, edited()));
        assert_eq!(e.code(), "backup-dir-missing", "{path:?}");
        untouched(&b);
    }
}

/// The frames of each session: split at the opens.
fn sessions(b: &Bench) -> Vec<Vec<Ev>> {
    let mut out: Vec<Vec<Ev>> = Vec::new();
    for e in b.events.borrow().iter() {
        match e {
            Ev::Open(_) => out.push(Vec::new()),
            other => out.last_mut().unwrap().push(other.clone()),
        }
    }
    out
}

#[test]
fn a_live_write_backs_up_writes_reconnects_and_reads_back() {
    let dir = backup_dir("success");
    let b = Bench::new(FakeRadio::new(held()));
    // the hook sees the backup files before the first write-path frame
    let seen = Rc::new(Cell::new(false));
    let (d, s) = (dir.clone(), Rc::clone(&seen));
    let want = format!("toyclone-{}", sha(&held()));
    *b.hook.borrow_mut() = Some(Box::new(move |f: &SentFrame| {
        if f.path == GatePath::Write && !s.get() {
            s.set(true);
            let img = fs::read(d.join(format!("{want}.img"))).unwrap();
            assert_eq!(img, held());
            assert!(d.join(format!("{want}.json")).is_file());
        }
    }));
    let w = written(write(&b, live(&dir), edited()));
    assert!(seen.get());
    assert_eq!(b.radio.borrow().image(), edited());
    assert_eq!(w.identity.model, "TC1A");
    assert_eq!(w.reconnect_attempts, 1);
    // the backup: its digest is in its name and in the sidecar
    let bytes = fs::read(&w.backup).unwrap();
    assert_eq!(bytes, held());
    assert_eq!(w.sha256, sha(&bytes));
    assert!(w
        .backup
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains(&w.sha256));
    let side: Value = serde_json::from_slice(&fs::read(&w.sidecar).unwrap()).unwrap();
    let keys: Vec<&str> = side
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        [
            "firmware",
            "model",
            "pack",
            "rigpack_version",
            "sha256",
            "size"
        ]
    );
    assert_eq!(side["sha256"], w.sha256.as_str());
    assert_eq!(side["pack"], "toyclone");
    assert_eq!(side["model"], "TC1A");
    assert_eq!(side["firmware"], "1.01");
    assert_eq!(side["size"], SIZE_A);
    assert_eq!(side["rigpack_version"], env!("CARGO_PKG_VERSION"));
    // three sessions, each on its own path, every frame named by its admitting entry
    let s = sessions(&b);
    assert_eq!(s.len(), 3);
    let entries = |i: usize| -> Vec<(GatePath, String)> {
        s[i].iter()
            .filter_map(|e| match e {
                Ev::Send(_, f) => Some((f.path, f.entry.clone())),
                _ => None,
            })
            .collect()
    };
    let read: Vec<(GatePath, String)> = std::iter::once("rd_ident")
        .chain(std::iter::repeat_n("rd_block", 7))
        .map(|e| (GatePath::Read, e.to_string()))
        .collect();
    assert_eq!(entries(0), read);
    assert_eq!(entries(2), read);
    let write: Vec<(GatePath, String)> = std::iter::once("rd_ident")
        .chain(std::iter::repeat_n("rd_block", 7))
        .chain(std::iter::repeat_n("wr_block", 7))
        .chain(std::iter::once("wr_end"))
        .map(|e| (GatePath::Write, e.to_string()))
        .collect();
    assert_eq!(entries(1), write);
    // a line control before the first send of each session; sends spaced by inter_frame_ms (10) at least
    for session in &s {
        assert!(
            matches!(&session[0], Ev::Control(_, Control::Line(l)) if l.rate == 19200 && l.inter_frame_ms == 10),
            "{:?}",
            session[0]
        );
        let times: Vec<Millis> = session
            .iter()
            .filter_map(|e| match e {
                Ev::Send(t, _) => Some(*t),
                _ => None,
            })
            .collect();
        assert!(times.windows(2).all(|w| w[1] - w[0] >= 10), "{times:?}");
    }
}

#[test]
fn a_refused_read_frame_ends_the_run_and_its_batch_sends_nothing() {
    let dir = backup_dir("narrow");
    let b = Bench::new(FakeRadio::new(held()));
    let e = err(write_with::<TcNarrowRead>(&b, live(&dir), edited()));
    assert!(
        matches!(
            &e,
            DriverError::GateRefused {
                path: GatePath::Read,
                refusal: Refusal::BoundExceeded { entry, .. }
            } if entry == "rd_block"
        ),
        "{e:?}"
    );
    assert_eq!(e.code(), "gate-refused");
    // ident, the blocks at 0 and 256; the block at 512 ends above the bound and was not sent
    let sent = b.sent();
    assert_eq!(sent.len(), 3);
    assert!(sent.iter().all(|f| f.path == GatePath::Read));
    assert!(sent
        .iter()
        .all(|f| f.bytes.get(1..3) != Some(&[0x02, 0x00][..])));
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        0,
        "no backup was saved"
    );
}

fn read_only(b: &Bench) {
    assert!(!b.sent().is_empty());
    assert_eq!(b.write_frames(), 0, "only read-path frames");
}

#[test]
fn the_backup_identity_must_match_the_image() {
    let dir = backup_dir("identity");
    let cases: Vec<(FakeRadio, Vec<u8>, &str, &str, &str)> = vec![
        (
            FakeRadio::new(held()).with_model("TC1B"),
            edited(),
            "model-mismatch",
            "TC1B",
            "TC1A",
        ),
        (
            FakeRadio::new(held()).with_firmware("1.00"),
            edited(),
            "firmware-mismatch",
            "1.00",
            "1.01",
        ),
        (
            FakeRadio::new(image("TC1B", "1.10", SIZE_B)),
            image("TC1B", "1.10", SIZE_B),
            "size-mismatch",
            "1734",
            "3334",
        ),
        (
            FakeRadio::new(held()).with_model("TC9Z"),
            edited(),
            "backup-unknown",
            "",
            "",
        ),
    ];
    for (radio, img, code, radio_value, image_value) in cases {
        let b = Bench::new(radio);
        let e = err(write(&b, live(&dir), img));
        assert_eq!(e.code(), code, "{e}");
        let text = e.to_string();
        assert!(
            text.contains(radio_value) && text.contains(image_value),
            "{text}"
        );
        read_only(&b);
    }
    assert_eq!(
        fs::read_dir(&dir).unwrap().count(),
        0,
        "no backup was saved"
    );
}

#[test]
fn the_size_check_also_compares_the_size_of_the_backup_identity() {
    let id = Identity {
        model: "TC1A".into(),
        firmware: "1.01".into(),
        size: SIZE_A,
    };
    let other = Identity {
        size: SIZE_B,
        ..id.clone()
    };
    let e = check_identity(&id, Some(other), SIZE_A).unwrap_err();
    assert!(matches!(
        e,
        DriverError::SizeMismatch {
            radio: SIZE_B,
            image: SIZE_A
        }
    ));
    check_identity(&id, Some(id.clone()), SIZE_A).unwrap();
}

#[test]
fn an_existing_backup_file_is_kept_when_equal_and_never_overwritten() {
    let dir = backup_dir("exists");
    let name = dir.join(format!("toyclone-{}.img", sha(&held())));
    fs::write(&name, b"other content").unwrap();
    let b = Bench::new(FakeRadio::new(held()));
    let e = err(write(&b, live(&dir), edited()));
    assert_eq!(e.code(), "backup-exists-different");
    assert!(e.to_string().contains(&*name.to_string_lossy()));
    assert_eq!(fs::read(&name).unwrap(), b"other content");
    read_only(&b);
    // the same content: the run goes on
    fs::write(&name, held()).unwrap();
    let b = Bench::new(FakeRadio::new(held()));
    let w = written(write(&b, live(&dir), edited()));
    assert_eq!(w.backup, name);
}

#[test]
fn a_backup_file_that_cannot_be_written_stops_the_run() {
    let dir = backup_dir("io");
    // a directory where the backup file would go
    let name = dir.join(format!("toyclone-{}.img", sha(&held())));
    fs::create_dir(&name).unwrap();
    let b = Bench::new(FakeRadio::new(held()));
    let e = err(write(&b, live(&dir), edited()));
    assert_eq!(e.code(), "backup-io");
    read_only(&b);
}

#[test]
fn an_image_change_outside_the_writable_ranges_is_refused_before_any_write_frame() {
    let dir = backup_dir("policy");
    let mut img = edited();
    img[30] ^= 0x01; // the slot bitmaps: not writable
    let b = Bench::new(FakeRadio::new(held()));
    let e = err(write(&b, live(&dir), img));
    assert_eq!(e.code(), "policy-refused");
    assert!(matches!(
        e,
        DriverError::PolicyRefused(PolicyRefusal::Changed { offset: 30, .. })
    ));
    read_only(&b);
}

#[test]
fn a_write_machine_with_another_backup_sends_no_block_write() {
    let dir = backup_dir("digest");
    let b = Bench::new(FakeRadio::new(held()));
    let e = err(write_with::<TcTamperedBackup>(&b, live(&dir), edited()));
    assert_eq!(e.code(), "backup-digest");
    let text = e.to_string();
    assert!(text.contains(&sha(&held())), "{text}");
    assert_eq!(b.block_writes(), 0);
    assert_eq!(b.radio.borrow().image(), held());
}

#[test]
fn a_radio_that_changes_between_the_two_reads_gets_no_block_write() {
    let dir = backup_dir("changed");
    // the radio changes a byte before it answers the write session's ident
    let b = Bench::new(FakeRadio::new(held()).change_before_ident(2, 300, 0x77));
    let e = err(write(&b, live(&dir), edited()));
    assert!(
        matches!(
            &e,
            DriverError::MachineFailed { session: "write", failure }
                if failure.reason == Reason::UnexpectedAnswer && failure.address == Some(256)
        ),
        "{e:?}"
    );
    assert_eq!(b.block_writes(), 0);
}

#[test]
fn a_disconnect_during_the_write_ends_it_without_a_retry() {
    let dir = backup_dir("drop-write");
    let b = Bench::new(FakeRadio::new(held()).drop_at(DropAt::WriteFrame(2), Some(1)));
    let e = err(write(&b, live(&dir), edited()));
    assert_eq!(e.code(), "write-disconnected");
    assert!(
        matches!(&e, DriverError::WriteDisconnected { failure } if failure.reason == Reason::Disconnected && failure.address == Some(256)),
        "{e:?}"
    );
    // two opens (backup, write); nothing after the drop
    assert_eq!(b.opens().len(), 2);
    assert_eq!(b.block_writes(), 2);
    let last = b.events.borrow().last().cloned();
    assert!(matches!(last, Some(Ev::Send(_, f)) if f.entry == "wr_block"));
}

#[test]
fn a_send_that_finds_the_radio_gone_ends_the_write_too() {
    let dir = backup_dir("send-gone");
    // the backup session sends 8 frames; the write session's ninth send (its first block write) fails
    let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.disconnect_sends = vec![8 + 8]);
    let e = err(write(&b, live(&dir), edited()));
    assert_eq!(e.code(), "write-disconnected");
    assert_eq!(b.block_writes(), 0);
    assert_eq!(b.opens().len(), 2);
}

#[test]
fn the_driver_reconnects_with_spaced_attempts_before_the_read_back() {
    let dir = backup_dir("reconnect");
    let b = Bench::new(FakeRadio::new(held()).drop_at(DropAt::AfterWrite, Some(3)));
    let w = written(write(&b, live(&dir), edited()));
    assert_eq!(w.reconnect_attempts, 3);
    assert_eq!(b.radio.borrow().attempts(), 3);
    let opens = b.opens();
    assert_eq!(opens.len(), 2 + 3);
    let after: Vec<Millis> = opens[2..].windows(2).map(|w| w[1] - w[0]).collect();
    assert_eq!(after, [250, 250]);
    assert_eq!(sessions(&b).len(), 5);
}

#[test]
fn a_radio_that_never_comes_back_exhausts_the_reconnect() {
    let dir = backup_dir("gone");
    let b = Bench::new(FakeRadio::new(held()).drop_at(DropAt::AfterWrite, None));
    let e = err(write(&b, live(&dir), edited()));
    assert!(matches!(e, DriverError::ReconnectExhausted { attempts: 5 }));
    assert!(e.to_string().contains('5'));
    assert_eq!(b.opens().len(), 2 + 5);
}

#[test]
fn the_serial_opener_counts_a_missing_path_as_a_failed_attempt() {
    let missing = std::env::temp_dir().join(format!("rigpack-no-port-{}", std::process::id()));
    let mut opener = SerialOpener::new(&missing.to_string_lossy(), super::settings());
    let mut clock = TestClock(Rc::new(Cell::new(0)));
    let e = session::reconnect(&mut opener, &mut clock, 3, 100)
        .err()
        .unwrap();
    assert!(matches!(e, DriverError::ReconnectExhausted { attempts: 3 }));
    assert_eq!(clock.0.get(), 300);
}

#[test]
fn a_corrupted_byte_fails_the_read_back_by_offset_region_and_bytes() {
    let dir = backup_dir("corrupt");
    let b = Bench::new(FakeRadio::new(held()).corrupt_after_write(300));
    let e = err(write(&b, live(&dir), edited()));
    match &e {
        DriverError::ReadbackMismatch {
            offset,
            region,
            expected,
            read,
        } => {
            assert_eq!(*offset, 300);
            assert_eq!(region, "tc_image.channels");
            assert_eq!(*expected, edited()[300]);
            assert_eq!(*read, !edited()[300]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(e.code(), "readback-mismatch");
}

#[test]
fn a_changed_volatile_byte_is_not_a_read_back_difference() {
    let dir = backup_dir("volatile");
    let radio = FakeRadio::new(held()).alter_volatile_after_write();
    let at = radio.volatile_offset().unwrap();
    let b = Bench::new(radio);
    written(write(&b, live(&dir), edited()));
    assert_ne!(b.radio.borrow().image()[at], edited()[at]);
}

#[test]
fn transport_faults_end_the_run_with_their_codes() {
    // (knobs, code, session of a machine failure)
    let cases: Vec<(Knob, &str)> = vec![
        (Box::new(|k| k.fail_opens = vec![1]), "io"),
        (Box::new(|k| k.fail_opens = vec![2]), "io"),
        (Box::new(|k| k.fail_apply = true), "io"),
        (Box::new(|k| k.recv_error = true), "io"),
        (Box::new(|k| k.silent_opens = vec![1]), "machine-failed"),
        (Box::new(|k| k.silent_opens = vec![3]), "machine-failed"),
    ];
    for (i, (knob, code)) in cases.into_iter().enumerate() {
        let dir = backup_dir(&format!("fault-{i}"));
        let b = Bench::new(FakeRadio::new(held())).knobs(knob);
        let e = err(write(&b, live(&dir), edited()));
        assert_eq!(e.code(), code, "case {i}: {e}");
        match i {
            0 => untouched_but_open(&b),
            1 => assert_eq!(b.write_frames(), 0),
            4 => assert!(
                matches!(&e, DriverError::MachineFailed { session: "backup", failure } if failure.reason == Reason::Timeout)
            ),
            5 => assert!(
                matches!(
                    &e,
                    DriverError::MachineFailed {
                        session: "read-back",
                        ..
                    }
                ),
                "{e:?}"
            ),
            _ => {}
        }
    }
}

fn untouched_but_open(b: &Bench) {
    assert_eq!(b.opens().len(), 1);
    assert!(b.sent().is_empty());
}

#[test]
fn a_pack_protocol_without_a_usable_plan_is_a_pack_error() {
    let id = Identity {
        model: "TC1A".into(),
        firmware: "1.01".into(),
        size: SIZE_A,
    };
    let e = plan("not json", id, SIZE_A, Vec::new()).unwrap_err();
    assert_eq!(e.code(), "pack");
}

#[test]
fn every_error_has_a_stable_code() {
    use rigpack_proto::{Failure, ProtoError};
    let failure = Failure {
        reason: Reason::Timeout,
        step: "ident".into(),
        address: None,
        key: None,
    };
    let all = [
        (DriverError::ImageUnknown, "image-unknown"),
        (DriverError::BackupUnknown, "backup-unknown"),
        (
            DriverError::MachineFailed {
                session: "backup",
                failure: failure.clone(),
            },
            "machine-failed",
        ),
        (
            DriverError::WriteDisconnected { failure },
            "write-disconnected",
        ),
        (
            DriverError::Pack(ProtoError::Request {
                step: "x".into(),
                message: "y".into(),
            }),
            "pack",
        ),
        (DriverError::Io(IoError::Timeout), "io"),
        (
            DriverError::RateNotFound {
                rates: vec![1, 2],
                attempts: 3,
            },
            "rate-not-found",
        ),
        (DriverError::ProbeConfigure, "probe-configure"),
        (
            DriverError::BackupDigest {
                saved: "a".into(),
                got: "b".into(),
            },
            "backup-digest",
        ),
    ];
    for (e, code) in all {
        assert_eq!(e.code(), code);
        assert!(e.to_string().starts_with(code), "{e}");
    }
}

/// Packet sessions (G3, R9, R10): the driver over a packet link, with the synthetic toypacket pack and its sans-IO
/// fake radio behind a test-only packet transport on a virtual clock. Data-free: the images are built here.
mod packets {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::fs;
    use std::rc::Rc;

    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_pack_toypacket::driver::worst_case_stream;
    use rigpack_pack_toypacket::fake_radio::{FakeRadio, Fault, Reply, Who};
    use rigpack_pack_toypacket::proto::{announce_message, cmd, message, mode};
    use rigpack_pack_toypacket::seal::compress;
    use rigpack_pack_toypacket::{image as tp_image, tp_codec, TpGate};
    use rigpack_proto::{
        Action, ApprovedImage, DriverPack, GatePack, GatePath, GatedFrame, Identity, Machine,
        Millis, Outcome, ProtoError, Reason, Refinement, Refusal, Resolver, Session,
    };
    use serde_json::{json, Value};

    use super::{backup_dir, dry, err, sha, written};
    use crate::driver::link::Packets;
    use crate::driver::{packet_size, plan, run, GateFn};
    use crate::{
        Control, Driver, DriverError, DriverOptions, IoError, PacketOpener, PacketTransport,
        Report, SentFrame,
    };

    /// The answer latency of the test link.
    const LATENCY: Millis = 3;
    /// The reconnect pause of these tests (no other sleep of a run has this length).
    const DELAY: Millis = 777;
    /// The in_buffer_size of the toypacket USB settings.
    const IN_BUFFER: usize = 256;

    fn doc(channel: &str, model: &str, firmware: &str) -> Value {
        json!({
            "header": {"magic": "TPKT", "model_code": model, "firmware": firmware},
            "directory": [
                {"table": "channels", "flags": 0, "record_size": 16},
                {"table": "zones", "flags": 0, "record_size": 20},
                {"table": "settings", "flags": 0, "record_size": 12}],
            "channels": [
                {"freq_khz": 446006, "name": "Home", "mode": "NFM", "power": 2, "dwell_ms": 300},
                {"freq_khz": 145500, "name": "Rel", "mode": "FM", "power": 1, "dwell_ms": 0},
                {"freq_khz": 433500, "name": channel, "mode": 7, "power": 3, "dwell_ms": 5000},
                {"freq_khz": 118250, "name": "Air", "mode": "AM", "power": 0, "dwell_ms": 120}],
            "zones": [
                {"name": "Local", "members": 3, "first_channel": 0, "locked": false, "depth": 2},
                {"name": "Far", "members": 1, "first_channel": 3, "locked": true, "depth": 8}],
            "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
        })
    }

    fn build(channel: &str, model: &str, firmware: &str) -> Vec<u8> {
        tp_image::encode(&tp_codec(), &doc(channel, model, firmware)).unwrap()
    }

    /// What the radio holds before the write.
    fn held() -> Vec<u8> {
        build("Dor1", "TP1A", "1.01")
    }

    /// The image to write: another name in channel 2.
    fn edited() -> Vec<u8> {
        build("Dor2", "TP1A", "1.01")
    }

    /// The length of the compressed stream of the edited image (what the write session announces).
    fn stream_len() -> u64 {
        compress(&edited()).len() as u64
    }

    #[derive(Clone, Copy)]
    enum Cut {
        Send { open: usize, send: usize },
        Recv { open: usize, send: usize },
    }

    /// The radio, the virtual clock and what the links saw, shared by the opener, its links and the clock.
    #[derive(Clone)]
    struct Bench {
        radio: Rc<RefCell<FakeRadio>>,
        now: Rc<Cell<Millis>>,
        opens: Rc<Cell<usize>>,
        /// Open attempts (1 for the first) that fail.
        fail_opens: Rc<RefCell<Vec<usize>>>,
        cut: Option<Cut>,
        /// Frames that reached the radio: the line they came on and the frame.
        sent: Rc<RefCell<Vec<(usize, SentFrame)>>>,
        /// Receives: timeout and max_len.
        recvs: Rc<RefCell<Vec<(Millis, usize)>>>,
        sleeps: Rc<RefCell<Vec<Millis>>>,
        applied: Rc<RefCell<Vec<Control>>>,
        after_cut: Rc<Cell<usize>>,
    }

    impl Bench {
        fn new(radio: FakeRadio) -> Bench {
            Bench {
                radio: Rc::new(RefCell::new(radio)),
                now: Rc::default(),
                opens: Rc::default(),
                fail_opens: Rc::default(),
                cut: None,
                sent: Rc::default(),
                recvs: Rc::default(),
                sleeps: Rc::default(),
                applied: Rc::default(),
                after_cut: Rc::default(),
            }
        }

        fn holding(image: Vec<u8>) -> Bench {
            Bench::new(FakeRadio::new(image, Who::Normal))
        }

        fn cut(mut self, cut: Cut) -> Bench {
            self.cut = Some(cut);
            self
        }

        fn failing(self, opens: impl IntoIterator<Item = usize>) -> Bench {
            self.fail_opens.borrow_mut().extend(opens);
            self
        }

        fn frames(&self) -> Vec<SentFrame> {
            self.sent.borrow().iter().map(|(_, f)| f.clone()).collect()
        }

        fn write_frames(&self) -> usize {
            self.frames()
                .iter()
                .filter(|f| f.path == GatePath::Write)
                .count()
        }

        fn entries(&self) -> Vec<String> {
            self.frames().into_iter().map(|f| f.entry).collect()
        }

        fn reconnect_sleeps(&self) -> usize {
            self.sleeps.borrow().iter().filter(|&&s| s == DELAY).count()
        }
    }

    struct Clocked(Bench);

    impl crate::Clock for Clocked {
        fn sleep(&mut self, ms: Millis) {
            self.0.sleeps.borrow_mut().push(ms);
            self.0.now.set(self.0.now.get() + ms);
        }
    }

    struct Link {
        bench: Bench,
        open: usize,
        sends: usize,
        dead: bool,
        pending: Option<(Millis, Vec<u8>)>,
    }

    impl PacketOpener for Bench {
        fn open(&mut self) -> crate::Result<Box<dyn PacketTransport>> {
            self.opens.set(self.opens.get() + 1);
            if self.fail_opens.borrow().contains(&self.opens.get()) {
                return Err(IoError::Disconnected);
            }
            Ok(Box::new(Link {
                bench: self.clone(),
                open: self.opens.get(),
                sends: 0,
                dead: false,
                pending: None,
            }))
        }
    }

    impl PacketTransport for Link {
        fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
            let b = self.bench.clone();
            if self.dead {
                b.after_cut.set(b.after_cut.get() + 1);
                return Err(IoError::Disconnected);
            }
            self.sends += 1;
            if matches!(b.cut, Some(Cut::Send { open, send }) if (open, send) == (self.open, self.sends))
            {
                self.dead = true;
                return Err(IoError::Disconnected);
            }
            let f = SentFrame {
                path: frame.path(),
                entry: frame.entry().to_string(),
                bytes: frame.into_send(),
            };
            let reply = b.radio.borrow_mut().handle(&f.bytes);
            b.sent.borrow_mut().push((self.open, f));
            self.pending = match reply {
                Reply::Packet(p) => Some((b.now.get() + LATENCY, p)),
                Reply::Silence => None,
                Reply::Gone => {
                    self.dead = true;
                    None
                }
            };
            Ok(())
        }

        fn recv(&mut self, timeout: Millis, max_len: usize) -> crate::Result<Vec<u8>> {
            let b = self.bench.clone();
            b.recvs.borrow_mut().push((timeout, max_len));
            let cut = matches!(b.cut, Some(Cut::Recv { open, send }) if (open, send) == (self.open, self.sends));
            if self.dead || cut {
                self.dead = true;
                return Err(IoError::Disconnected);
            }
            let deadline = b.now.get() + timeout;
            match self.pending.take().filter(|(at, _)| *at <= deadline) {
                Some((at, mut bytes)) => {
                    b.now.set(b.now.get().max(at));
                    bytes.truncate(max_len);
                    Ok(bytes)
                }
                None => {
                    b.now.set(deadline);
                    Err(IoError::Timeout)
                }
            }
        }

        fn now(&self) -> Millis {
            self.bench.now.get()
        }

        fn apply(&mut self, control: Control) -> crate::Result<()> {
            self.bench.applied.borrow_mut().push(control);
            Ok(())
        }

        fn reset(&mut self) -> crate::Result<()> {
            Ok(())
        }
    }

    // ------------------------------------------------------------------ a pack with synthetic machines

    /// Turns the pack's own machine into the machine of a test.
    type Make = Box<dyn FnOnce(Box<dyn Machine>) -> Box<dyn Machine>>;

    thread_local! {
        /// Read sessions (backup, read-back) in order; when empty, the pack's own machine.
        static READS: RefCell<VecDeque<Make>> = RefCell::default();
        /// Write sessions; when empty, the pack's own machine.
        static WRITES: RefCell<VecDeque<Make>> = RefCell::default();
        /// The bound name the announce frame announces instead of `transfer_length`.
        static ANNOUNCE_AS: Cell<Option<&'static str>> = const { Cell::new(None) };
        /// What the synthetic machines were asked: `start`, `feed`, `tick`, `disconnected`.
        static CALLS: RefCell<Vec<&'static str>> = RefCell::default();
    }

    fn on_read(make: impl FnOnce(Box<dyn Machine>) -> Box<dyn Machine> + 'static) {
        READS.with(|r| r.borrow_mut().push_back(Box::new(make)));
    }

    fn on_write(make: impl FnOnce(Box<dyn Machine>) -> Box<dyn Machine> + 'static) {
        WRITES.with(|r| r.borrow_mut().push_back(Box::new(make)));
    }

    fn calls() -> Vec<&'static str> {
        CALLS.with(|c| c.borrow().clone())
    }

    /// toypacket with the machines of the test.
    struct TpTest;

    impl GatePack for TpTest {
        const PROTOCOL: &'static str = <TpGate as GatePack>::PROTOCOL;
        const REFINEMENTS: &'static [Refinement] = <TpGate as GatePack>::REFINEMENTS;
        const RESOLVERS: &'static [Resolver] = <TpGate as GatePack>::RESOLVERS;
    }

    fn made(
        queue: &'static std::thread::LocalKey<RefCell<VecDeque<Make>>>,
        own: Result<Box<dyn Machine>, ProtoError>,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        let make = queue.with(|q| q.borrow_mut().pop_front());
        own.map(|m| match make {
            Some(f) => f(m),
            None => m,
        })
    }

    impl DriverPack for TpTest {
        fn identity(image: &[u8]) -> Option<Identity> {
            TpGate::identity(image)
        }

        fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            made(&READS, TpGate::read_machine(identity))
        }

        fn write_machine(
            identity: &Identity,
            image: ApprovedImage,
        ) -> Result<Box<dyn Machine>, ProtoError> {
            made(&WRITES, TpGate::write_machine(identity, image))
        }

        fn session(identity: &Identity) -> Session<'_> {
            TpGate::session(identity)
        }

        fn regions(identity: &Identity) -> &'static [rigpack_spec::Region] {
            TpGate::regions(identity)
        }

        fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
            let a = TpGate::announced(frame)?;
            Some(ANNOUNCE_AS.with(Cell::get).map_or(a, |name| (name, a.1)))
        }
    }

    /// A machine that plays its batches in order, whatever the radio answers, then ends with `Done`.
    struct Scripted {
        batches: VecDeque<Vec<Action>>,
        on_disconnect: Vec<Action>,
    }

    impl Scripted {
        fn boxed(batches: Vec<Vec<Action>>, on_disconnect: Vec<Action>) -> Box<dyn Machine> {
            Box::new(Scripted {
                batches: batches.into(),
                on_disconnect,
            })
        }

        fn next(&mut self, call: &'static str) -> Vec<Action> {
            CALLS.with(|c| c.borrow_mut().push(call));
            self.batches
                .pop_front()
                .unwrap_or_else(|| vec![Action::Done(Outcome::Completed)])
        }
    }

    impl Machine for Scripted {
        fn start(&mut self, _now: Millis) -> Vec<Action> {
            self.next("start")
        }

        fn feed(&mut self, _bytes: &[u8], _now: Millis) -> Vec<Action> {
            self.next("feed")
        }

        fn tick(&mut self, _now: Millis) -> Vec<Action> {
            self.next("tick")
        }

        fn disconnected(&mut self) -> Vec<Action> {
            CALLS.with(|c| c.borrow_mut().push("disconnected"));
            self.on_disconnect.clone()
        }
    }

    /// The pack's own machine with every batch edited.
    struct Edited {
        inner: Box<dyn Machine>,
        edit: Box<dyn FnMut(Vec<Action>) -> Vec<Action>>,
    }

    impl Machine for Edited {
        fn start(&mut self, now: Millis) -> Vec<Action> {
            let a = self.inner.start(now);
            (self.edit)(a)
        }

        fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
            let a = self.inner.feed(bytes, now);
            (self.edit)(a)
        }

        fn tick(&mut self, now: Millis) -> Vec<Action> {
            let a = self.inner.tick(now);
            (self.edit)(a)
        }

        fn disconnected(&mut self) -> Vec<Action> {
            self.inner.disconnected()
        }
    }

    fn send(frame: Vec<u8>) -> Action {
        Action::Send(frame)
    }

    fn wait() -> Action {
        Action::Wait(1_000_000)
    }

    fn data(address: u16, length: u16) -> Vec<u8> {
        message(
            cmd::WRITE,
            mode::NORMAL,
            address,
            length,
            &vec![0u8; usize::from(length)],
        )
    }

    fn announce(transfer: u32) -> Vec<u8> {
        announce_message(transfer, 172)
    }

    // ------------------------------------------------------------------ runs

    fn options(dir: Option<&std::path::Path>, live: bool) -> DriverOptions {
        DriverOptions {
            live,
            backup_dir: dir.map(std::path::Path::to_path_buf),
            reconnect_attempts: 4,
            reconnect_delay_ms: DELAY,
        }
    }

    fn write_with<P: DriverPack + 'static>(
        bench: &Bench,
        name: &str,
        image: Vec<u8>,
    ) -> Result<Report, DriverError> {
        let dir = backup_dir(&format!("packet-{name}"));
        let r = Driver::<P>::new("toypacket", options(Some(&dir), true)).write_packets(
            image,
            &mut bench.clone(),
            &mut Clocked(bench.clone()),
        );
        fs::remove_dir_all(&dir).unwrap();
        r
    }

    fn write(bench: &Bench, name: &str) -> Result<Report, DriverError> {
        write_with::<TpTest>(bench, name, edited())
    }

    fn bound_exceeded(e: &DriverError) -> bool {
        matches!(e, DriverError::GateRefused { path: GatePath::Write, refusal: Refusal::BoundExceeded { entry, bound } }
            if entry == "wr_block" && bound == "transfer_length")
    }

    // ------------------------------------------------------------------ REQ-1: the rule order over packets

    #[test]
    fn a_dry_run_over_packets_plans_like_the_stream_driver_and_opens_nothing() {
        let b = Bench::holding(held());
        let dir = backup_dir("packet-dry");
        for opts in [
            DriverOptions::default(),
            options(Some(&dir), false),
            options(None, false),
        ] {
            let p = dry(
                Driver::<TpGate>::new("toypacket", opts.clone()).write_packets(
                    edited(),
                    &mut b.clone(),
                    &mut Clocked(b.clone()),
                ),
            );
            let id = TpGate::identity(&edited()).unwrap();
            let expected = plan(TpGate::PROTOCOL, id.clone(), 172, p.missing.clone()).unwrap();
            assert_eq!(p, expected);
            assert_eq!(id.model, "TP1A");
            let blocks: Vec<(&str, GatePath, usize, usize)> = p
                .sessions
                .iter()
                .map(|s| (s.name, s.path, s.read_blocks, s.write_blocks))
                .collect();
            assert_eq!(
                blocks,
                [
                    ("backup", GatePath::Read, 3, 0),
                    ("write", GatePath::Write, 3, 3),
                    ("read-back", GatePath::Read, 3, 0)
                ]
            );
            assert!(p.missing.contains(&"live flag"));
        }
        assert_eq!(b.opens.get(), 0);
        assert!(b.sent.borrow().is_empty() && b.sleeps.borrow().is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_live_packet_write_needs_a_backup_directory_and_a_pack_with_usb_settings() {
        let b = Bench::holding(held());
        let e = err(
            Driver::<TpGate>::new("toypacket", options(None, true)).write_packets(
                edited(),
                &mut b.clone(),
                &mut Clocked(b.clone()),
            ),
        );
        assert_eq!(e.code(), "backup-dir-missing");
        // toyclone declares no usb settings: no packet session, before anything is opened (even a dry run)
        for live in [false, true] {
            let e = err(
                Driver::<TcGate>::new("toyclone", options(None, live)).write_packets(
                    super::edited(),
                    &mut b.clone(),
                    &mut Clocked(b.clone()),
                ),
            );
            assert_eq!(e.code(), "pack", "{e}");
            assert!(e.to_string().contains("usb"), "{e}");
        }
        assert_eq!(packet_size("not json").unwrap_err().code(), "pack");
        assert_eq!(packet_size(TpGate::PROTOCOL).unwrap(), IN_BUFFER);
        // an image the pack cannot tell (the maintenance identity) is refused before anything is opened
        let maint = build("Dor2", "TPMT", "1.01");
        let e = err(write_with::<TpGate>(&b, "maint-image", maint));
        assert_eq!(e.code(), "image-unknown");
        assert_eq!(b.opens.get(), 0);
    }

    #[test]
    fn a_live_packet_write_backs_up_writes_with_the_announced_bound_reconnects_and_reads_back() {
        let b = Bench::holding(held());
        let dir = backup_dir("packet-live");
        let w = written(
            Driver::<TpGate>::new("toypacket", options(Some(&dir), true)).write_packets(
                edited(),
                &mut b.clone(),
                &mut Clocked(b.clone()),
            ),
        );
        assert_eq!(b.radio.borrow().image(), edited().as_slice());
        assert_eq!(w.identity.model, "TP1A");
        assert_eq!(w.sha256, sha(&held()));
        assert!(w
            .backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains(&w.sha256));
        assert_eq!(fs::read(&w.backup).unwrap(), held());
        assert!(w.sidecar.is_file());
        assert_eq!(w.reconnect_attempts, 1);
        assert_eq!(b.opens.get(), 3);
        // backup (enter, ident, 3 reads, leave), write (enter, ident, 3 reads, announce, the stream, leave), read-back
        let blocks = stream_len().div_ceil(64) as usize;
        let lines: Vec<(usize, GatePath)> =
            b.sent.borrow().iter().map(|(l, f)| (*l, f.path)).collect();
        assert_eq!(lines.len(), 6 + 6 + blocks + 1 + 6);
        assert!(lines[..6].iter().all(|l| *l == (1, GatePath::Read)));
        assert!(lines[6..13 + blocks]
            .iter()
            .all(|l| *l == (2, GatePath::Write)));
        assert!(lines[13 + blocks..]
            .iter()
            .all(|l| *l == (3, GatePath::Read)));
        let entries = b.entries();
        assert_eq!(entries.iter().filter(|e| *e == "wr_announce").count(), 1);
        assert_eq!(entries.iter().filter(|e| *e == "wr_block").count(), blocks);
        // every receive asks for one packet of the pack's in_buffer_size, waiting what is left to the deadline
        let recvs = b.recvs.borrow();
        assert_eq!(recvs.len(), lines.len());
        assert!(recvs.iter().all(|&(t, n)| n == IN_BUFFER && t > 0));
        assert_eq!(
            recvs[0].0, 500,
            "the enter step's timeout, sent at the link's now"
        );
        assert_eq!(b.reconnect_sleeps(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_refused_batch_on_a_packet_link_sends_nothing_even_after_admissible_frames() {
        let b = Bench::holding(held());
        on_read(|_| {
            Scripted::boxed(
                vec![vec![
                    send(message(cmd::IDENT, mode::NORMAL, 0, 0, &[])),
                    send(data(0, 4)),
                    wait(),
                ]],
                vec![],
            )
        });
        let e = err(write(&b, "refused-read"));
        assert!(
            matches!(
                &e,
                DriverError::GateRefused {
                    path: GatePath::Read,
                    refusal: Refusal::NotAdmitted { .. }
                }
            ),
            "{e:?}"
        );
        assert!(b.sent.borrow().is_empty());
        assert_eq!(b.opens.get(), 1);
    }

    #[test]
    fn identity_and_policy_refusals_end_the_run_before_the_write_session_opens() {
        let mut locked_zone = edited();
        locked_zone[140] ^= 0x01;
        let cases: Vec<(&str, Vec<u8>, Vec<u8>)> = vec![
            ("model-mismatch", build("Dor1", "TP1B", "1.01"), edited()),
            ("firmware-mismatch", build("Dor1", "TP1A", "1.00"), edited()),
            ("policy-refused", held(), locked_zone),
        ];
        for (code, radio, image) in cases {
            let b = Bench::holding(radio);
            let e = err(write_with::<TpGate>(&b, code, image));
            assert_eq!(e.code(), code, "{e}");
            assert_eq!(b.opens.get(), 1, "{code}");
            assert_eq!(b.write_frames(), 0, "{code}");
        }
        // a backup the pack cannot tell (a short image) is refused the same way
        let b = Bench::holding(held());
        on_read(|_| {
            Scripted::boxed(
                vec![vec![Action::Done(Outcome::Image(vec![0; 100]))]],
                vec![],
            )
        });
        let e = err(write(&b, "backup-unknown"));
        assert_eq!(e.code(), "backup-unknown");
        assert_eq!(b.opens.get(), 1);
    }

    #[test]
    fn a_passed_deadline_ticks_the_machine_without_a_receive_and_configure_reaches_the_link() {
        let b = Bench::holding(held());
        CALLS.with(|c| c.borrow_mut().clear());
        let line = super::super::settings();
        on_read(move |_| {
            Scripted::boxed(
                vec![
                    vec![
                        Action::Configure(line),
                        send(message(cmd::IDENT, mode::NORMAL, 0, 0, &[])),
                    ],
                    vec![Action::Failed(rigpack_proto::Failure {
                        reason: Reason::Timeout,
                        step: "ident".into(),
                        address: None,
                        key: None,
                    })],
                ],
                vec![],
            )
        });
        let e = err(write(&b, "ticked"));
        assert_eq!(e.code(), "machine-failed");
        assert_eq!(calls(), ["start", "tick"]);
        assert!(b.recvs.borrow().is_empty(), "no receive after the deadline");
        assert_eq!(b.applied.borrow().len(), 1);
        assert_eq!(b.frames().len(), 1);
    }

    // ------------------------------------------------------------------ REQ-2: disconnects and the reconnect

    #[test]
    fn a_packet_disconnect_in_the_write_session_ends_it_without_a_reconnect() {
        for (i, cut) in [
            Cut::Send { open: 2, send: 7 },
            Cut::Recv { open: 2, send: 7 },
        ]
        .into_iter()
        .enumerate()
        {
            let b = Bench::holding(held()).cut(cut);
            let e = err(write(&b, &format!("cut-write-{i}")));
            assert!(
                matches!(&e, DriverError::WriteDisconnected { failure } if failure.reason == Reason::Disconnected),
                "{e:?}"
            );
            assert_eq!(b.opens.get(), 2);
            assert_eq!(b.after_cut.get(), 0);
            assert_eq!(b.reconnect_sleeps(), 0);
            assert!(b.sent.borrow().iter().all(|(l, _)| *l <= 2));
        }
        // a radio that is gone after an answer of the write session ends it the same way
        let b = Bench::new(FakeRadio::new(held(), Who::Normal).with_fault(Fault::Disconnect(8)));
        let e = err(write(&b, "gone-write"));
        assert_eq!(e.code(), "write-disconnected");
        assert_eq!(b.opens.get(), 2);
    }

    #[test]
    fn a_read_machine_that_answers_a_packet_disconnect_with_frames_sends_none_of_them() {
        let b = Bench::holding(held()).cut(Cut::Recv { open: 1, send: 1 });
        let ident = message(cmd::IDENT, mode::NORMAL, 0, 0, &[]);
        let again = ident.clone();
        on_read(move |_| {
            Scripted::boxed(
                vec![vec![send(ident), Action::Wait(500)]],
                vec![send(again.clone()), send(again)],
            )
        });
        let e = err(write(&b, "send-after"));
        assert!(
            matches!(
                &e,
                DriverError::SendAfterDisconnect {
                    session: "backup",
                    frames: 2
                }
            ),
            "{e:?}"
        );
        assert_eq!(b.frames().len(), 1);
        assert_eq!(b.after_cut.get(), 0);
        assert_eq!(b.opens.get(), 1);
    }

    #[test]
    fn the_packet_driver_reconnects_through_the_packet_opener_with_spaced_attempts() {
        let b = Bench::holding(held()).failing([3, 4]);
        let w = written(write(&b, "reconnect"));
        assert_eq!(w.reconnect_attempts, 3);
        assert_eq!(b.reconnect_sleeps(), 3);
        assert_eq!(b.opens.get(), 5);
        assert_eq!(b.radio.borrow().image(), edited().as_slice());

        let b = Bench::holding(held()).failing(3..=6);
        let e = err(write(&b, "exhausted"));
        assert!(
            matches!(e, DriverError::ReconnectExhausted { attempts: 4 }),
            "{e:?}"
        );
        assert_eq!(b.reconnect_sleeps(), 4);
        assert_eq!(b.opens.get(), 6);
    }

    // ------------------------------------------------------------------ REQ-3: narrowing an announced bound

    /// A write session of a synthetic machine: its batches, after the pack's own machine is dropped.
    fn scripted_write(batches: Vec<Vec<Action>>) {
        on_write(move |_| Scripted::boxed(batches, vec![]));
    }

    #[test]
    fn a_data_frame_beyond_the_announced_length_is_refused_and_never_sent() {
        let l: u16 = 40;
        // the same frame ending at the announced length is admitted
        let b = Bench::holding(held());
        scripted_write(vec![
            vec![send(announce(l.into())), wait()],
            vec![send(data(0, l)), wait()],
        ]);
        let e = err(write(&b, "narrow-at"));
        assert_ne!(e.code(), "gate-refused", "{e}");
        assert_eq!(b.entries().iter().filter(|e| *e == "wr_block").count(), 1);
        // one byte further is refused by the narrowed bound, though the static bound admits it
        assert!(u64::from(l) + 1 < worst_case_stream(172) as u64);
        let b = Bench::holding(held());
        scripted_write(vec![
            vec![send(announce(l.into())), wait()],
            vec![send(data(0, l + 1)), wait()],
        ]);
        let e = err(write(&b, "narrow-beyond"));
        assert!(bound_exceeded(&e), "{e:?}");
        assert_eq!(b.entries().last().map(String::as_str), Some("wr_announce"));
        assert_eq!(b.opens.get(), 2);
    }

    #[test]
    fn a_batch_with_the_announce_and_a_frame_beyond_it_sends_neither() {
        let b = Bench::holding(held());
        scripted_write(vec![vec![send(announce(40)), send(data(0, 41)), wait()]]);
        let e = err(write(&b, "narrow-batch"));
        assert!(bound_exceeded(&e), "{e:?}");
        assert_eq!(b.write_frames(), 0);
    }

    #[test]
    fn a_second_announcement_narrows_further_and_never_widens() {
        let b = Bench::holding(held());
        scripted_write(vec![
            vec![send(announce(60)), wait()],
            vec![send(announce(40)), wait()],
            vec![send(data(0, 41)), wait()],
        ]);
        let e = err(write(&b, "narrow-twice"));
        assert!(bound_exceeded(&e), "{e:?}");
        assert_eq!(b.write_frames(), 2);

        let b = Bench::holding(held());
        scripted_write(vec![
            vec![send(announce(40)), wait()],
            vec![send(announce(60)), wait()],
        ]);
        let e = err(write(&b, "widen"));
        assert!(
            matches!(&e, DriverError::AnnouncedBound { bound, announced: 60, limit: Some(40) } if bound == "transfer_length"),
            "{e:?}"
        );
        assert_eq!(e.code(), "announced-bound");
        assert!(e.to_string().contains("transfer_length"), "{e}");
        assert_eq!(b.write_frames(), 1, "the larger announcement is not sent");
    }

    #[test]
    fn an_announcement_above_the_static_bound_or_of_an_unknown_bound_is_never_sent() {
        let limit = worst_case_stream(172) as u64;
        let b = Bench::holding(held());
        scripted_write(vec![vec![send(announce(limit as u32 + 1)), wait()]]);
        let e = err(write(&b, "above-static"));
        assert!(
            matches!(&e, DriverError::AnnouncedBound { announced, limit: Some(l), .. } if *announced == limit + 1 && *l == limit),
            "{e:?}"
        );
        assert_eq!(b.write_frames(), 0);

        let b = Bench::holding(held());
        ANNOUNCE_AS.with(|a| a.set(Some("no_such_bound")));
        scripted_write(vec![vec![send(announce(40)), wait()]]);
        let e = err(write(&b, "unknown-bound"));
        ANNOUNCE_AS.with(|a| a.set(None));
        assert!(
            matches!(&e, DriverError::AnnouncedBound { bound, limit: None, .. } if bound == "no_such_bound"),
            "{e:?}"
        );
        assert!(e.to_string().contains("no such bound"), "{e}");
        assert_eq!(b.write_frames(), 0);
    }

    thread_local! {
        /// The gates a run built: path and the narrowed bounds.
        static GATES: RefCell<Vec<(GatePath, crate::driver::session::Narrowed)>> = RefCell::default();
    }

    fn recording(
        path: GatePath,
        identity: &Identity,
        narrowed: &[(&'static str, u64)],
    ) -> Result<GateFn, ProtoError> {
        GATES.with(|g| g.borrow_mut().push((path, narrowed.to_vec())));
        (Driver::<TpGate>::fns().gate)(path, identity, narrowed)
    }

    fn failing_when_narrowed(
        path: GatePath,
        identity: &Identity,
        narrowed: &[(&'static str, u64)],
    ) -> Result<GateFn, ProtoError> {
        if narrowed.is_empty() {
            return recording(path, identity, narrowed);
        }
        Err(ProtoError::Spec {
            step: "gate".into(),
            message: "test".into(),
        })
    }

    fn run_fns(
        b: &Bench,
        pack: &crate::driver::PackFns,
        name: &str,
    ) -> Result<Report, DriverError> {
        let dir = backup_dir(&format!("packet-fns-{name}"));
        let mut opener = b.clone();
        let r = run(
            pack,
            "toypacket",
            &options(Some(&dir), true),
            edited(),
            &mut Packets {
                opener: &mut opener,
                max_len: IN_BUFFER,
            },
            &mut Clocked(b.clone()),
        );
        fs::remove_dir_all(&dir).unwrap();
        r
    }

    #[test]
    fn the_narrowing_lasts_for_the_write_session_only() {
        GATES.with(|g| g.borrow_mut().clear());
        let b = Bench::holding(held());
        let mut pack = Driver::<TpGate>::fns();
        pack.gate = recording;
        written(run_fns(&b, &pack, "scope"));
        let gates = GATES.with(|g| g.borrow().clone());
        assert_eq!(
            gates,
            [
                (GatePath::Read, vec![]),
                (GatePath::Write, vec![]),
                (GatePath::Write, vec![("transfer_length", stream_len())]),
                (GatePath::Read, vec![]),
            ]
        );
        // a gate that cannot be rebuilt ends the write before the announcing frame is sent
        let b = Bench::holding(held());
        pack.gate = failing_when_narrowed;
        let e = err(run_fns(&b, &pack, "rebuild"));
        assert_eq!(e.code(), "pack", "{e}");
        assert!(!b.entries().contains(&"wr_announce".to_string()));
    }

    #[test]
    fn narrowed_bounds_replace_only_static_bounds_and_only_downwards() {
        use crate::driver::narrow_bounds;
        let s = [("a", 10), ("b", 20)];
        assert_eq!(narrow_bounds(&s, &[]), s);
        assert_eq!(narrow_bounds(&s, &[("b", 5)]), [("a", 10), ("b", 5)]);
        assert_eq!(narrow_bounds(&s, &[("b", 50), ("c", 1)]), s);
    }

    #[test]
    fn a_pack_without_the_hook_announces_nothing() {
        let frame = announce(40);
        assert_eq!(TcGate::announced(&frame), None);
        assert_eq!(TpGate::announced(&frame), Some(("transfer_length", 40)));
    }

    #[test]
    fn an_edited_write_machine_still_runs_through_the_driver() {
        // the pack's own machine behind the test wrapper: the write completes as without it
        let b = Bench::holding(held());
        on_write(|inner| {
            Box::new(Edited {
                inner,
                edit: Box::new(|a| a),
            })
        });
        written(write(&b, "edited-plain"));
        assert_eq!(b.radio.borrow().image(), edited().as_slice());
    }
}

/// The serial rate search and the rate change inside a session (G3, R10; schema 0.3.2) against the toyclone fake
/// radio with a line rate: it answers only at the rate the bench's line is set to.
mod rate {
    use super::*;
    use rigpack_pack_toyclone::driver::{TcOddRate, TcProbeConfigure, TcProbeWrite, TcRateChange};
    use rigpack_pack_toypacket::gate::TpGate;

    use crate::RateFound;

    fn search<P: DriverPack + 'static>(b: &Bench) -> Result<RateFound, DriverError> {
        let mut opener = b.clone();
        Driver::<P>::new("toyclone", DriverOptions::default())
            .search_rate(&mut opener, &mut b.clock())
    }

    /// The line rates applied, in order.
    fn lines(b: &Bench) -> Vec<u32> {
        b.events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                Ev::Control(_, Control::Line(s)) => Some(s.rate),
                _ => None,
            })
            .collect()
    }

    /// The send times of each opened line.
    fn send_times(b: &Bench) -> Vec<Vec<Millis>> {
        sessions(b)
            .iter()
            .map(|s| {
                s.iter()
                    .filter_map(|e| match e {
                        Ev::Send(t, _) => Some(*t),
                        _ => None,
                    })
                    .collect()
            })
            .collect()
    }

    fn read_frames_only(b: &Bench) {
        let sent = b.sent();
        assert!(!sent.is_empty());
        for f in sent {
            assert_eq!((f.path, f.entry.as_str()), (GatePath::Read, "rd_ident"));
        }
        assert_eq!(b.write_frames(), 0);
    }

    #[test]
    fn the_search_finds_the_rate_the_radio_listens_at() {
        let b = Bench::new(FakeRadio::new(held()).with_line_rate(12500));
        let found = search::<TcGate>(&b).unwrap();
        assert_eq!(
            found,
            RateFound {
                rate: 12500,
                candidate: 3,
                attempt: 1
            }
        );
        assert_eq!(b.opens().len(), 3);
        assert_eq!(lines(&b), [19200, 25000, 12500]);
        // two probes on each silent candidate, the second one the ident's timeout plus the pause later
        let times = send_times(&b);
        assert_eq!(times.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
        for t in &times[..2] {
            assert_eq!(t[1] - t[0], 500 + 100);
        }
        read_frames_only(&b);
    }

    #[test]
    fn a_radio_at_no_candidate_rate_ends_the_search_with_rate_not_found() {
        let b = Bench::new(FakeRadio::new(held()).with_line_rate(9600));
        let e = search::<TcGate>(&b).unwrap_err();
        assert_eq!(e.code(), "rate-not-found");
        assert!(
            matches!(&e, DriverError::RateNotFound { rates, attempts: 2 } if rates == &[19200, 25000, 12500]),
            "{e}"
        );
        assert_eq!(b.opens().len(), 3);
        assert_eq!(b.sent().len(), 6);
        read_frames_only(&b);
    }

    #[test]
    fn a_probe_frame_outside_the_read_allowlist_ends_the_search_unsent() {
        let b = Bench::new(FakeRadio::new(held()).with_line_rate(12500));
        let e = search::<TcProbeWrite>(&b).unwrap_err();
        assert!(
            matches!(
                e,
                DriverError::GateRefused {
                    path: GatePath::Read,
                    ..
                }
            ),
            "{e}"
        );
        assert_eq!(b.opens().len(), 1, "no further line is opened");
        assert!(b.sent().is_empty());
    }

    #[test]
    fn a_probe_configure_ends_the_search_before_its_batch() {
        let b = Bench::new(FakeRadio::new(held()).with_line_rate(19200));
        let e = search::<TcProbeConfigure>(&b).unwrap_err();
        assert_eq!(e.code(), "probe-configure");
        assert!(b.sent().is_empty());
        assert_eq!(lines(&b), [19200], "only the search's own line setting");
    }

    #[test]
    fn a_disconnect_during_a_probe_ends_the_search_without_another_candidate() {
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.disconnect_sends = vec![0]);
        let e = search::<TcGate>(&b).unwrap_err();
        assert!(
            matches!(&e, DriverError::MachineFailed { session: "probe", failure } if failure.reason == Reason::Disconnected),
            "{e}"
        );
        assert_eq!(b.opens().len(), 1);
    }

    #[test]
    fn a_pack_without_a_rate_search_never_calls_the_opener() {
        let b = Bench::new(FakeRadio::new(held()));
        let e = search::<TpGate>(&b).unwrap_err();
        assert_eq!(e.code(), "pack");
        assert!(e.to_string().contains("rate_search"), "{e}");
        untouched(&b);
    }

    #[test]
    fn transport_faults_and_a_pack_without_a_probe_end_the_search() {
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.fail_opens = vec![1]);
        assert_eq!(search::<TcGate>(&b).unwrap_err().code(), "io");
        assert!(b.sent().is_empty());
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.fail_apply = true);
        assert_eq!(search::<TcGate>(&b).unwrap_err().code(), "io");
        assert!(b.sent().is_empty());
        // the narrowing variant has the rate search of the pack's protocol, but no probe machine
        let b = Bench::new(FakeRadio::new(held()));
        let e = search::<TcNarrowRead>(&b).unwrap_err();
        assert_eq!(e.code(), "pack");
        assert!(e.to_string().contains("probe"), "{e}");
        assert!(b.sent().is_empty());
    }

    #[test]
    fn a_rate_change_is_applied_before_the_next_frame_in_every_session() {
        let dir = backup_dir("rate-change");
        let b = Bench::new(FakeRadio::new(held()).with_line_rate(19200));
        let w = written(write_with::<TcRateChange>(&b, live(&dir), edited()));
        assert_eq!(w.reconnect_attempts, 1);
        let all = sessions(&b);
        assert_eq!(all.len(), 3);
        for s in &all {
            let at = |want: &dyn Fn(&Ev) -> bool| s.iter().position(want).unwrap();
            let change = at(&|e| matches!(e, Ev::Send(_, f) if f.entry == "rd_rate_change"));
            let line = at(&|e| matches!(e, Ev::Control(_, Control::Line(l)) if l.rate == 25000));
            let block = at(&|e| matches!(e, Ev::Send(_, f) if f.entry == "rd_block"));
            assert!(change < line && line < block, "{s:?}");
        }
        assert_eq!(lines(&b), [19200, 25000, 19200, 25000, 19200, 25000]);
        assert_eq!(b.radio.borrow().image(), &edited()[..]);
    }

    #[test]
    fn a_request_for_an_undeclared_rate_is_refused_with_nothing_of_its_batch_sent() {
        let dir = backup_dir("rate-odd");
        let b = Bench::new(FakeRadio::new(held()).with_line_rate(19200));
        let e = err(write_with::<TcOddRate>(&b, live(&dir), edited()));
        assert!(
            matches!(
                &e,
                DriverError::GateRefused {
                    path: GatePath::Read,
                    ..
                }
            ),
            "{e}"
        );
        assert_eq!(b.sent().len(), 1, "only the ident");
        assert_eq!(lines(&b), [19200], "no line setting after the opening one");
        assert_eq!(b.opens().len(), 1);
    }

    #[test]
    fn a_radio_that_does_not_switch_ends_the_session_with_a_timeout_and_no_reopen() {
        let dir = backup_dir("rate-no-switch");
        let b = Bench::new(
            FakeRadio::new(held())
                .with_line_rate(19200)
                .ack_without_switch(),
        );
        let e = err(write_with::<TcRateChange>(&b, live(&dir), edited()));
        assert!(
            matches!(&e, DriverError::MachineFailed { session: "backup", failure } if failure.reason == Reason::Timeout && failure.step == "read_block"),
            "{e}"
        );
        assert_eq!(b.opens().len(), 1);
    }

    #[test]
    fn a_disconnect_after_the_rate_change_of_the_write_session_ends_it() {
        let dir = backup_dir("rate-drop");
        let b = Bench::new(
            FakeRadio::new(held())
                .with_line_rate(19200)
                .drop_at(DropAt::RateChange(2), Some(1)),
        );
        let e = err(write_with::<TcRateChange>(&b, live(&dir), edited()));
        assert_eq!(e.code(), "write-disconnected");
        assert_eq!(b.opens().len(), 2, "no reopen before the error");
        let last = sessions(&b).pop().unwrap();
        let sent_after = last
            .iter()
            .skip_while(|e| !matches!(e, Ev::Send(_, f) if f.entry == "rd_rate_change"))
            .filter(|e| matches!(e, Ev::Send(..)))
            .count();
        assert_eq!(sent_after, 1, "nothing is sent after the disconnect");
        assert_eq!(b.block_writes(), 0);
    }
}
