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
