//! The driver (G3, R10) against the toyclone fake radio, wrapped in a test-only stream transport with a virtual
//! clock. Data-free: the images are built here (header and zeros).

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rigpack_pack_toyclone::fake_radio::{DropAt, FakeRadio};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, GatePath, Identity, Millis, PolicyRefusal, Reason, Refusal};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::bench::{edited, held, image, Bench, Ev, Knob, TestClock, SIZE_A, SIZE_B};
use super::doubles::{TcBadPlan, TcNarrowRead, TcNoWrite, TcTamperedBackup};
use crate::driver::{check_identity, session};
use crate::{
    Clock, Control, Driver, DriverError, DriverOptions, DryRunPlan, IoError, Opener, Report,
    SentFrame, SerialOpener, SystemClock, Written,
};

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

/// A fresh, empty backup directory.
pub(super) fn backup_dir(name: &str) -> PathBuf {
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
        // the tests of a full write; `partial` is the same without the marker
        all_blocks: true,
        allow_unverified: false,
        clone: false,
        allow_secret_change: false,
        operator_values: Default::default(),
        sources: None,
        expected_plan: None,
    }
}

/// [`live`] as a pack with `partial_write` runs it by default: only the changed blocks are written.
fn partial(dir: &Path) -> DriverOptions {
    DriverOptions {
        all_blocks: false,
        sources: None,
        expected_plan: None,
        ..live(dir)
    }
}

fn write_with<P: DriverPack + 'static>(
    bench: &Bench,
    options: DriverOptions,
    image: Vec<u8>,
) -> Result<Report, DriverError> {
    let driver = Driver::<P>::new(options);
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

/// toyclone's dictionary without its usb object: the protocol of a pack that cannot run a packet session.
fn without_usb() -> &'static str {
    let mut v: serde_json::Value =
        serde_json::from_str(<TcGate as rigpack_proto::GatePack>::PROTOCOL).unwrap();
    assert!(v.as_object_mut().unwrap().remove("usb").is_some());
    Box::leak(v.to_string().into_boxed_str())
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
        // toyclone's plan allows a partial write; the dry run only names it (the backup is unknown)
        assert!(p.partial_write);
        assert_eq!(b.radio.borrow().image(), held());
    }
}

#[test]
fn the_kit_defaults() {
    let d = DriverOptions::default();
    assert!(!d.live && d.backup_dir.is_none() && !d.all_blocks);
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
        let text = e.to_string();
        match &path {
            Some(p) => {
                assert!(text.contains("does not accept files"), "{text}");
                assert!(text.contains(&format!("{p:?}")), "{text}");
            }
            None => assert!(text.contains("no backup folder given"), "{text}"),
        }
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
    assert!(matches!(
        &e,
        DriverError::ReconnectExhausted {
            attempts: 5,
            last: Some(_)
        }
    ));
    let DriverError::ReconnectExhausted {
        last: Some(last), ..
    } = &e
    else {
        unreachable!()
    };
    assert_eq!(
        e.to_string(),
        format!("reconnect-exhausted: no connection after 5 attempts; last failure: {last}")
    );
    assert_eq!(e.code(), "reconnect-exhausted");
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
    assert!(matches!(
        e,
        DriverError::ReconnectExhausted {
            attempts: 3,
            last: Some(_)
        }
    ));
    assert!(e.to_string().contains("; last failure: "), "{e}");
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

/// The frames of a session's write path, by entry.
fn write_entries(b: &Bench) -> Vec<String> {
    b.sent()
        .iter()
        .filter(|f| f.path == GatePath::Write)
        .map(|f| f.entry.clone())
        .collect()
}

#[test]
fn a_partial_write_sends_only_the_changed_blocks_and_reads_back_the_whole_image() {
    let dir = backup_dir("partial");
    let b = Bench::new(FakeRadio::new(held()));
    let w = written(write(&b, partial(&dir), edited()));
    // the edit is in block 0: one block write, between the backup read of the write session and its end frame
    let want: Vec<String> = std::iter::once("rd_ident")
        .chain(std::iter::repeat_n("rd_block", 7))
        .chain(["wr_block", "wr_end"])
        .map(str::to_string)
        .collect();
    assert_eq!(write_entries(&b), want);
    assert_eq!(w.blocks_written, 1);
    assert_eq!(w.reconnect_attempts, 1);
    assert_eq!(b.radio.borrow().image(), edited());
    assert_eq!(sessions(&b).len(), 3);
}

#[test]
fn all_blocks_writes_every_block_and_reports_the_count() {
    let dir = backup_dir("all-blocks");
    let b = Bench::new(FakeRadio::new(held()));
    let w = written(write(&b, live(&dir), edited()));
    assert_eq!(w.blocks_written, 7);
    assert_eq!(
        write_entries(&b)
            .iter()
            .filter(|e| *e == "wr_block")
            .count(),
        7
    );
    // the marker also forces the write of an image that equals the backup
    let dir = backup_dir("all-blocks-unchanged");
    let b = Bench::new(FakeRadio::new(held()));
    let w = written(write(&b, live(&dir), held()));
    assert_eq!(w.blocks_written, 7);
    assert_eq!(sessions(&b).len(), 3);
}

#[test]
fn an_unchanged_image_in_partial_mode_stops_after_the_backup_and_never_asks_for_a_write_machine() {
    for (i, factory_panics) in [false, true].into_iter().enumerate() {
        let dir = backup_dir(&format!("unchanged-{i}"));
        let b = Bench::new(FakeRadio::new(held()));
        let r = if factory_panics {
            write_with::<TcNoWrite>(&b, partial(&dir), held())
        } else {
            write(&b, partial(&dir), held())
        };
        let Ok(Report::Unchanged(u)) = r else {
            panic!("expected Unchanged, got {r:?}");
        };
        assert_eq!(u.identity.model, "TC1A");
        assert_eq!(u.sha256, sha(&held()));
        assert_eq!(fs::read(&u.backup).unwrap(), held());
        assert!(u.sidecar.is_file());
        // one opened line: the backup read on the read path; nothing on the write path
        assert_eq!(b.opens().len(), 1);
        assert_eq!(b.write_frames(), 0);
        assert!(b.sent().iter().all(|f| f.path == GatePath::Read));
    }
}

#[test]
fn a_partial_write_is_read_back_whole_and_a_difference_in_an_unwritten_block_is_found() {
    let dir = backup_dir("partial-corrupt");
    let b = Bench::new(FakeRadio::new(held()).corrupt_after_write(300));
    let e = err(write(&b, partial(&dir), edited()));
    assert!(
        matches!(&e, DriverError::ReadbackMismatch { offset: 300, .. }),
        "{e:?}"
    );
    // byte 300 is in block 1, which the write did not send
    assert_eq!(
        write_entries(&b)
            .iter()
            .filter(|e| *e == "wr_block")
            .count(),
        1
    );
}

#[test]
fn the_dry_run_names_a_partial_write_unless_all_blocks_is_set() {
    for (all_blocks, want) in [(false, true), (true, false)] {
        let b = Bench::new(FakeRadio::new(held()));
        let options = DriverOptions {
            all_blocks,
            ..DriverOptions::default()
        };
        let p = dry(write(&b, options, edited()));
        assert_eq!(p.partial_write, want);
        // the write session may send every write block
        assert_eq!(p.sessions[1].write_blocks, 7);
        untouched(&b);
    }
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
    let b = Bench::new(FakeRadio::new(held()));
    let e = err(write_with::<TcBadPlan>(
        &b,
        DriverOptions::default(),
        edited(),
    ));
    assert_eq!(e.code(), "pack");
    untouched(&b);
    assert_eq!(
        crate::driver::block_plan_of("not json").unwrap_err().code(),
        "pack"
    );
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
            DriverError::UndeclaredRate {
                rate: 1,
                declared: vec![2],
            },
            "configure-rate",
        ),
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

    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_pack_toypacket::driver::worst_case_stream;
    use rigpack_pack_toypacket::fake_radio::{FakeRadio, Fault, Who};
    use rigpack_pack_toypacket::proto::{announce_message, cmd, message, mode};
    use rigpack_pack_toypacket::seal::compress;
    use rigpack_pack_toypacket::{image as tp_image, tp_codec, TpGate};
    use rigpack_proto::{
        Action, ApprovedImage, DriverPack, GatePack, GatePath, Identity, Machine, Millis, Outcome,
        ProtoError, Reason, Refinement, Refusal, Resolver, Session,
    };
    use serde_json::{json, Value};

    use super::{backup_dir, dry, err, sha, written};
    use crate::driver::link::Packets;
    use crate::driver::{packet_size, plan, run, GateFn};
    use crate::tests::bench::{Cut, PacketBench as Bench};
    use crate::{Driver, DriverError, DriverOptions, PacketOpener, Report};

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
        const ID: &'static str = <TpGate as GatePack>::ID;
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
        fn model_access(model: &str) -> rigpack_proto::ModelAccess {
            TpGate::model_access(model)
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TpGate as DriverPack>::spec()
        }
        fn identity(image: &[u8]) -> Option<Identity> {
            TpGate::identity(image)
        }

        crate::tests::doubles::tp_hooks!();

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
            ..DriverOptions::default()
        }
    }

    fn write_with<P: DriverPack + 'static>(
        bench: &Bench,
        name: &str,
        image: Vec<u8>,
    ) -> Result<Report, DriverError> {
        let dir = backup_dir(&format!("packet-{name}"));
        let r = Driver::<P>::new(options(Some(&dir), true)).write_packets(
            image,
            &mut bench.clone(),
            &mut bench.clock(),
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
            let p = dry(Driver::<TpGate>::new(opts.clone()).write_packets(
                edited(),
                &mut b.clone(),
                &mut b.clock(),
            ));
            let id = TpGate::identity(&edited()).unwrap();
            let mut expected = plan(
                &crate::driver::block_plan_of(TpGate::PROTOCOL).unwrap(),
                id.clone(),
                172,
                p.missing.clone(),
                false,
            );
            // `plan` leaves the model status to the driver; TP1A is verified in the pack
            assert_eq!(p.model_status, rigpack_spec::ModelStatus::Verified);
            expected.model_status = p.model_status;
            expected.image_sha256 = p.image_sha256.clone();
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
        let e = err(Driver::<TpGate>::new(options(None, true)).write_packets(
            edited(),
            &mut b.clone(),
            &mut b.clock(),
        ));
        assert_eq!(e.code(), "backup-dir-missing");
        // a pack without usb settings (toyclone's dictionary without its usb object): no packet session, before
        // anything is opened (even a dry run)
        let mut pack = Driver::<TcGate>::fns();
        pack.protocol = super::without_usb();
        for live in [false, true] {
            let e = err(crate::driver::run_packets(
                &pack,
                &options(None, live),
                super::edited(),
                &mut b.clone(),
                &mut b.clock(),
            ));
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
            Driver::<TpGate>::new(options(Some(&dir), true)).write_packets(
                edited(),
                &mut b.clone(),
                &mut b.clock(),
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
        assert_eq!(b.sleeps_of(DELAY), 1);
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
    fn a_passed_deadline_ticks_the_machine_without_a_receive() {
        let b = Bench::holding(held());
        CALLS.with(|c| c.borrow_mut().clear());
        on_read(move |_| {
            Scripted::boxed(
                vec![
                    vec![send(message(cmd::IDENT, mode::NORMAL, 0, 0, &[]))],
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
        assert!(b.applied.borrow().is_empty());
        assert_eq!(b.frames().len(), 1);
    }

    /// toypacket declares no serial rate: a `Configure` on its packet session ends it with `configure-rate`, and
    /// nothing of its batch reaches the link.
    #[test]
    fn a_configure_on_a_packet_session_of_a_pack_without_rates_is_refused() {
        let b = Bench::holding(held());
        CALLS.with(|c| c.borrow_mut().clear());
        let line = super::super::settings();
        on_read(move |_| {
            Scripted::boxed(
                vec![vec![
                    send(message(cmd::IDENT, mode::NORMAL, 0, 0, &[])),
                    Action::Configure(line),
                ]],
                vec![],
            )
        });
        let e = err(write(&b, "configure"));
        assert_eq!(e.code(), "configure-rate");
        match &e {
            DriverError::UndeclaredRate { rate, declared } => {
                assert_eq!(*rate, 9600);
                assert!(declared.is_empty());
            }
            other => panic!("{other}"),
        }
        assert!(e.to_string().contains("9600"), "{e}");
        assert_eq!(calls(), ["start"]);
        assert!(b.applied.borrow().is_empty(), "nothing applied");
        assert!(b.frames().is_empty(), "nothing of the batch sent");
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
                matches!(&e, DriverError::Left { error, leave: crate::LeaveOutcome::Unsent }
                    if matches!(&**error, DriverError::WriteDisconnected { failure } if failure.reason == Reason::Disconnected)),
                "{e:?}"
            );
            assert_eq!(b.opens.get(), 2);
            // only the declared leave frame is handed once to the dead link (refused there)
            assert_eq!(b.after_cut.get(), 1);
            assert_eq!(b.sleeps_of(DELAY), 0);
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
        assert_eq!(b.sleeps_of(DELAY), 3);
        assert_eq!(b.opens.get(), 5);
        assert_eq!(b.radio.borrow().image(), edited().as_slice());

        let b = Bench::holding(held()).failing(3..=6);
        let e = err(write(&b, "exhausted"));
        assert!(
            matches!(
                e,
                DriverError::ReconnectExhausted {
                    attempts: 4,
                    last: Some(_)
                }
            ),
            "{e:?}"
        );
        assert_eq!(b.sleeps_of(DELAY), 4);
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
            &options(Some(&dir), true),
            edited(),
            &mut Packets {
                opener: &mut opener,
                max_len: IN_BUFFER,
            },
            &mut b.clock(),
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

    // ------------------------------------------------------------------ the public loop and the read entry

    fn tp_id() -> Identity {
        TpGate::identity(&held()).unwrap()
    }

    #[test]
    fn a_packet_read_through_the_public_loop_ends_with_the_image() {
        let b = Bench::holding(held());
        let mut m = TpGate::read_machine(&tp_id()).unwrap();
        let mut t = b.clone().open().unwrap();
        let end = crate::run_session::<TpGate>(
            "read",
            crate::SessionPath::Read,
            &tp_id(),
            &mut *m,
            &mut crate::PacketLink::new(&mut *t, IN_BUFFER),
            &mut b.clock(),
        )
        .unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Image(held())));
        assert_eq!(end.frames, b.frames().len());
        assert!(b.frames().iter().all(|f| f.path == GatePath::Read));
        assert!(b.recvs.borrow().iter().all(|&(_, max)| max == IN_BUFFER));
        // a refused frame in a batch: nothing of it reaches the packet link
        let b = Bench::holding(held());
        let mut m = Scripted::boxed(
            vec![vec![
                send(message(cmd::IDENT, mode::NORMAL, 0, 0, &[])),
                send(announce(1)),
                wait(),
            ]],
            vec![],
        );
        let mut t = b.clone().open().unwrap();
        let e = crate::run_session::<TpGate>(
            "read",
            crate::SessionPath::Read,
            &tp_id(),
            &mut *m,
            &mut crate::PacketLink::new(&mut *t, IN_BUFFER),
            &mut b.clock(),
        )
        .unwrap_err();
        assert_eq!(e.code(), "gate-refused", "{e}");
        assert!(b.frames().is_empty());
    }

    #[test]
    fn the_packet_read_entry_reads_and_saves_the_image() {
        let dir = backup_dir("packet-read");
        let b = Bench::holding(held());
        let r = Driver::<TpGate>::new(options(Some(&dir), false))
            .read_packets(&tp_id(), &mut b.clone(), &mut b.clock())
            .unwrap();
        assert_eq!(r.image, held());
        assert_eq!(r.identity, tp_id());
        let stem = format!("toypacket-{}", sha(&held()));
        assert_eq!(r.backup, dir.join(format!("{stem}.img")));
        assert_eq!(r.sidecar, dir.join(format!("{stem}.json")));
        let side: Value = serde_json::from_slice(&fs::read(&r.sidecar).unwrap()).unwrap();
        assert_eq!(side["pack"], "toypacket");
        assert_eq!(side["sha256"], sha(&held()));
        assert_eq!(b.opens.get(), 1);
        assert_eq!(b.write_frames(), 0);
        assert!(b.recvs.borrow().iter().all(|&(_, max)| max == IN_BUFFER));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_packet_write_saves_its_backup_under_the_pack_id() {
        let dir = backup_dir("packet-id");
        let b = Bench::holding(held());
        let w = written(
            Driver::<TpGate>::new(options(Some(&dir), true)).write_packets(
                edited(),
                &mut b.clone(),
                &mut b.clock(),
            ),
        );
        let stem = format!("toypacket-{}", sha(&held()));
        assert_eq!(w.backup, dir.join(format!("{stem}.img")));
        assert_eq!(w.sidecar, dir.join(format!("{stem}.json")));
        fs::remove_dir_all(dir).unwrap();
    }

    /// toypacket with an id that names a path outside the backup directory.
    struct TpEscape;

    impl GatePack for TpEscape {
        const ID: &'static str = "../x";
        const PROTOCOL: &'static str = <TpGate as GatePack>::PROTOCOL;
        const REFINEMENTS: &'static [Refinement] = <TpGate as GatePack>::REFINEMENTS;
        const RESOLVERS: &'static [Resolver] = <TpGate as GatePack>::RESOLVERS;
    }

    impl DriverPack for TpEscape {
        fn model_access(model: &str) -> rigpack_proto::ModelAccess {
            TpGate::model_access(model)
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TpGate as DriverPack>::spec()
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
            TpGate::session(identity)
        }
        fn regions(identity: &Identity) -> &'static [rigpack_spec::Region] {
            TpGate::regions(identity)
        }
    }

    #[test]
    fn an_invalid_pack_id_opens_no_packet_device() {
        let dir = backup_dir("packet-id-bad");
        let b = Bench::holding(held());
        let driver = Driver::<TpEscape>::new(options(Some(&dir), true));
        let e = err(driver.write_packets(edited(), &mut b.clone(), &mut b.clock()));
        assert_eq!(e.code(), "pack", "{e}");
        let e = driver
            .read_packets(&tp_id(), &mut b.clone(), &mut b.clock())
            .unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
        assert_eq!(b.opens.get(), 0);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pack_gate_of_toypacket_is_the_gate_of_its_session() {
        let frames = [
            message(cmd::IDENT, mode::NORMAL, 0, 0, &[]),
            announce(1),
            announce(u32::MAX),
            data(0, 16),
            vec![0xff; 8],
        ];
        for path in [GatePath::Read, GatePath::Write] {
            let kit = crate::pack_gate::<TpGate>(path, &tp_id()).unwrap();
            let own = rigpack_proto::Gate::<TpGate>::new(path, &TpGate::session(&tp_id())).unwrap();
            for f in &frames {
                assert_eq!(
                    kit.check(f).map(|g| g.entry().to_string()),
                    own.check(f).map(|g| g.entry().to_string())
                );
            }
        }
    }
}

/// The serial rate search and the rate change inside a session (G3, R10; schema 0.3.2) against the toyclone fake
/// radio with a line rate: it answers only at the rate the bench's line is set to.
mod rate {
    use super::*;
    use crate::tests::doubles::{TcOddRate, TcProbeConfigure, TcProbeWrite, TcRateChange};
    use rigpack_pack_toypacket::gate::TpGate;

    use crate::RateFound;

    fn search<P: DriverPack + 'static>(b: &Bench) -> Result<RateFound, DriverError> {
        let mut opener = b.clone();
        Driver::<P>::new(DriverOptions::default()).search_rate(&mut opener, &mut b.clock())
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

/// The public session loop ([`crate::run_session`]), the read entry ([`Driver::read`]), the declared rates of a
/// `Configure`, [`crate::pack_gate`] and the pack id, over the toyclone fake radio.
mod session_api {
    use super::*;
    use crate::tests::doubles::{
        disconnected_calls, TcSendAfterDisconnect, TcUndeclaredRate, ODD_RATE,
    };
    use rigpack_pack_toyclone::proto::IMAGE_LENGTH;
    use rigpack_pack_toyclone::PACK_ID;
    use rigpack_proto::{
        Action, ApprovedImage, Failure, Gate, GatePack, ImagePolicy, Machine, Outcome, ProtoError,
        Refinement, Resolver, Session,
    };

    use crate::driver::session::image_of;
    use crate::{
        pack_gate, run_session, save_backup, ReadImage, SessionEnd, SessionPath, StreamLink,
    };

    fn id() -> Identity {
        TcGate::identity(&held()).unwrap()
    }

    /// A machine that answers each call with the next batch, and a disconnect with `on_disconnect`.
    struct Batches {
        batches: std::collections::VecDeque<Vec<Action>>,
        on_disconnect: Vec<Action>,
    }

    impl Batches {
        fn new(batches: Vec<Vec<Action>>, on_disconnect: Vec<Action>) -> Batches {
            Batches {
                batches: batches.into(),
                on_disconnect,
            }
        }
        fn next(&mut self) -> Vec<Action> {
            self.batches.pop_front().unwrap_or_default()
        }
    }

    impl Machine for Batches {
        fn start(&mut self, _now: Millis) -> Vec<Action> {
            self.next()
        }
        fn feed(&mut self, _bytes: &[u8], _now: Millis) -> Vec<Action> {
            self.next()
        }
        fn tick(&mut self, _now: Millis) -> Vec<Action> {
            self.next()
        }
        fn disconnected(&mut self) -> Vec<Action> {
            std::mem::take(&mut self.on_disconnect)
        }
    }

    const IDENT: &[u8] = b"TC?\r\n";
    const END: &[u8] = b"TCEND\r\n";

    fn failure(reason: Reason) -> Failure {
        Failure {
            reason,
            step: "ident".into(),
            address: None,
            key: None,
        }
    }

    /// Run `machine` through the public loop on a fresh line of `b`.
    fn session(
        b: &Bench,
        path: SessionPath<'_>,
        machine: &mut dyn Machine,
    ) -> Result<SessionEnd, DriverError> {
        let mut opener = b.clone();
        let mut t = opener.open().unwrap();
        let mut link = StreamLink::new(&mut *t);
        run_session::<TcGate>("test", path, &id(), machine, &mut link, &mut b.clock())
    }

    fn saved(name: &str) -> (PathBuf, crate::SavedBackup) {
        let dir = backup_dir(name);
        let s = save_backup::<TcGate>(&dir, &id(), &held()).unwrap();
        (dir, s)
    }

    fn approved() -> ApprovedImage {
        ImagePolicy::<TcGate>::load()
            .unwrap()
            .approve(&held(), edited())
            .unwrap()
    }

    #[test]
    fn a_read_through_the_public_loop_ends_with_the_image_and_sends_only_read_frames() {
        let b = Bench::new(FakeRadio::new(held()));
        let mut m = TcGate::read_machine(&id()).unwrap();
        let end = session(&b, SessionPath::Read, &mut *m).unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Image(held())));
        assert_eq!(end.frames, b.sent().len());
        assert!(end.frames > 2);
        assert!(b.sent().iter().all(|f| f.path == GatePath::Read));
    }

    #[test]
    fn a_write_through_the_public_loop_needs_the_saved_backup() {
        let (dir, saved) = saved("session-write");
        assert_eq!(saved.sha256(), sha(&held()));
        assert!(saved
            .image()
            .ends_with(format!("toyclone-{}.img", sha(&held()))));
        assert!(saved
            .sidecar()
            .ends_with(format!("toyclone-{}.json", sha(&held()))));
        let b = Bench::new(FakeRadio::new(held()));
        let mut m = TcGate::write_machine(&id(), approved()).unwrap();
        let end = session(&b, SessionPath::Write(&saved), &mut *m).unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Completed));
        assert_eq!(b.radio.borrow().image(), &edited()[..]);
        assert!(b.write_frames() > 0);
        // a write machine that holds another backup ends before any block is written
        let b = Bench::new(FakeRadio::new(held()));
        let mut m = TcTamperedBackup::write_machine(&id(), approved()).unwrap();
        let e = run_session::<TcTamperedBackup>(
            "write",
            SessionPath::Write(&saved),
            &id(),
            &mut *m,
            &mut StreamLink::new(&mut *b.clone().open().unwrap()),
            &mut b.clock(),
        )
        .unwrap_err();
        assert_eq!(e.code(), "backup-digest", "{e}");
        assert_eq!(b.block_writes(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_save_backup_on_the_read_path_ends_with_backup_digest() {
        let b = Bench::new(FakeRadio::new(held()));
        let mut m = Batches::new(vec![vec![Action::SaveBackup(held())]], vec![]);
        let e = session(&b, SessionPath::Read, &mut m).unwrap_err();
        assert_eq!(e.code(), "backup-digest");
        assert!(b.sent().is_empty());
    }

    #[test]
    fn a_batch_with_one_refused_frame_sends_nothing_of_it() {
        let b = Bench::new(FakeRadio::new(held()));
        let mut m = Batches::new(
            vec![vec![
                Action::Send(IDENT.to_vec()),
                Action::Wait(10),
                Action::Send(END.to_vec()),
            ]],
            vec![],
        );
        let e = session(&b, SessionPath::Read, &mut m).unwrap_err();
        assert_eq!(e.code(), "gate-refused");
        assert!(b.sent().is_empty());
    }

    #[test]
    fn a_failed_machine_and_a_non_image_outcome_end_the_session_with_the_machine() {
        let b = Bench::new(FakeRadio::new(held()));
        let mut m = Batches::new(vec![vec![Action::Failed(failure(Reason::Timeout))]], vec![]);
        let end = session(&b, SessionPath::Read, &mut m).unwrap();
        assert_eq!(end.outcome, Err(failure(Reason::Timeout)));
        assert_eq!(end.frames, 0);
        assert_eq!(image_of(Outcome::Completed), Vec::<u8>::new());
        assert_eq!(image_of(Outcome::Image(vec![1])), vec![1]);
    }

    #[test]
    fn the_disconnect_rules_hold_through_the_public_loop() {
        // the write path ends with write-disconnected, whatever the machine answers
        let (dir, saved) = saved("session-disconnect");
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.disconnect_sends = vec![3]);
        let mut m = Batches::new(
            vec![vec![Action::Send(IDENT.to_vec()), Action::Wait(100)]; 10],
            vec![Action::Send(IDENT.to_vec())],
        );
        let e = session(&b, SessionPath::Write(&saved), &mut m).unwrap_err();
        assert_eq!(e.code(), "write-disconnected", "{e}");
        assert_eq!(b.sent().len(), 3);
        // a read path whose machine answers with frames: none of them reaches the link
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.disconnect_sends = vec![2]);
        let before = disconnected_calls();
        let mut m = TcSendAfterDisconnect::read_machine(&id()).unwrap();
        let e = run_session::<TcSendAfterDisconnect>(
            "read",
            SessionPath::Read,
            &id(),
            &mut *m,
            &mut StreamLink::new(&mut *b.clone().open().unwrap()),
            &mut b.clock(),
        )
        .unwrap_err();
        assert_eq!(e.code(), "send-after-disconnect", "{e}");
        assert_eq!(disconnected_calls(), before + 1);
        assert_eq!(b.sent().len(), 2);
        // a read path whose machine answers with its failure
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.disconnect_sends = vec![2]);
        let mut m = TcGate::read_machine(&id()).unwrap();
        let e = session(&b, SessionPath::Read, &mut *m).unwrap_err();
        assert_eq!(e.code(), "machine-failed", "{e}");
        assert_eq!(b.sent().len(), 2);
        fs::remove_dir_all(dir).unwrap();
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

    #[test]
    fn a_configure_with_an_undeclared_rate_is_refused_before_the_transport() {
        let dir = backup_dir("rate-undeclared");
        let b = Bench::new(FakeRadio::new(held()).with_line_rate(19200));
        let e = err(write_with::<TcUndeclaredRate>(&b, live(&dir), edited()));
        assert_eq!(e.code(), "configure-rate", "{e}");
        match &e {
            DriverError::UndeclaredRate { rate, declared } => {
                assert_eq!(*rate, ODD_RATE);
                assert_eq!(declared, &[12500, 19200, 25000]);
            }
            other => panic!("{other}"),
        }
        let entries: Vec<String> = b.sent().into_iter().map(|f| f.entry).collect();
        assert_eq!(
            entries,
            ["rd_ident", "rd_rate_change"],
            "nothing of the batch"
        );
        assert_eq!(lines(&b), [19200], "the line rate is unchanged");
        assert_eq!(b.opens().len(), 1);
        // the same at the start of a session
        let b = Bench::new(FakeRadio::new(held()));
        let mut odd = crate::tests::settings();
        odd.rate = ODD_RATE;
        let mut m = Batches::new(
            vec![vec![Action::Configure(odd), Action::Send(IDENT.to_vec())]],
            vec![],
        );
        let e = session(&b, SessionPath::Read, &mut m).unwrap_err();
        assert_eq!(e.code(), "configure-rate");
        assert!(lines(&b).is_empty() && b.sent().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    /// Frames of both paths, some admitted and some refused by the toyclone gates.
    fn corpus() -> Vec<Vec<u8>> {
        let read = |addr: u16| {
            let mut f = vec![0x52, (addr >> 8) as u8, addr as u8, 0x01, 0x00];
            f.push(rigpack_pack_toyclone::proto::checksum(&f));
            f
        };
        vec![
            IDENT.to_vec(),
            END.to_vec(),
            read(0),
            read(0x0500),
            read(0x0700),
            read(0x2000),
            b"TCRATE 25000\r\n".to_vec(),
            b"TCRATE 50000\r\n".to_vec(),
            b"nonsense".to_vec(),
        ]
    }

    fn verdicts<P: GatePack>(g: &Gate<P>) -> Vec<Result<String, Refusal>> {
        corpus()
            .iter()
            .map(|f| g.check(f).map(|x| x.entry().to_string()))
            .collect()
    }

    #[test]
    fn pack_gate_is_the_gate_of_the_pack_session() {
        for path in [GatePath::Read, GatePath::Write] {
            let kit = pack_gate::<TcGate>(path, &id()).unwrap();
            let own = Gate::<TcGate>::new(path, &TcGate::session(&id())).unwrap();
            assert_eq!(verdicts(&kit), verdicts(&own));
            assert_eq!(kit.path(), path);
        }
        assert!(
            verdicts(&pack_gate::<TcGate>(GatePath::Read, &id()).unwrap())
                .iter()
                .any(Result::is_err)
        );
    }

    #[test]
    fn the_narrowed_driver_gate_never_raises_or_adds_a_bound() {
        let gate = Driver::<TcGate>::fns().gate;
        let decide = |narrowed: &[(&'static str, u64)]| {
            let g = gate(GatePath::Write, &id(), narrowed).unwrap();
            corpus()
                .into_iter()
                .map(|f| match g.actions(vec![Action::Send(f)]) {
                    Ok(_) => "ok".to_string(),
                    Err(r) => r.to_string(),
                })
                .collect::<Vec<_>>()
        };
        let own = Gate::<TcGate>::new(GatePath::Write, &TcGate::session(&id())).unwrap();
        let statics: Vec<String> = verdicts(&own)
            .into_iter()
            .map(|v| v.map_or_else(|r| r.to_string(), |_| "ok".to_string()))
            .collect();
        assert_eq!(decide(&[]), statics);
        assert_eq!(decide(&[(IMAGE_LENGTH, u64::MAX)]), statics, "never raised");
        assert_eq!(decide(&[("other_bound", 1)]), statics, "never added");
        let lowered = decide(&[(IMAGE_LENGTH, 0x100)]);
        assert_ne!(lowered, statics);
        for (l, s) in lowered.iter().zip(&statics) {
            if s != "ok" {
                assert_ne!(
                    l, "ok",
                    "a lowered bound admits nothing the static one refuses"
                );
            }
        }
    }

    // ---- the pack id ----

    macro_rules! tc_with_id {
        ($t:ident, $id:expr) => {
            struct $t;
            impl GatePack for $t {
                const ID: &'static str = $id;
                const PROTOCOL: &'static str = TcGate::PROTOCOL;
                const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
                const RESOLVERS: &'static [Resolver] = TcGate::RESOLVERS;
            }
            impl DriverPack for $t {
                fn model_access(model: &str) -> rigpack_proto::ModelAccess {
                    TcGate::model_access(model)
                }
                fn spec() -> &'static rigpack_spec::Spec {
                    <TcGate as DriverPack>::spec()
                }
                fn identity(image: &[u8]) -> Option<Identity> {
                    TcGate::identity(image)
                }
                fn radio_owned() -> rigpack_proto::RadioOwned {
                    TcGate::radio_owned()
                }
                crate::tests::doubles::tc_hooks!();
                crate::tests::doubles::tc_compat!();
                fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
                    TcGate::read_machine(identity)
                }
                fn write_machine(
                    identity: &Identity,
                    image: ApprovedImage,
                ) -> Result<Box<dyn Machine>, ProtoError> {
                    TcGate::write_machine(identity, image)
                }
                fn session(identity: &Identity) -> Session<'_> {
                    TcGate::session(identity)
                }
                fn regions(identity: &Identity) -> &'static [rigpack_spec::Region] {
                    TcGate::regions(identity)
                }
            }
        };
    }
    tc_with_id!(TcOther, "toyclone.other2");
    tc_with_id!(TcEscape, "../x");
    tc_with_id!(TcEmpty, "");
    tc_with_id!(TcUpper, "Toyclone");
    tc_with_id!(TcTrailing, "toyclone.");

    #[test]
    fn the_pack_ids_are_the_codec_ids() {
        assert_eq!(<TcGate as GatePack>::ID, PACK_ID);
        assert_eq!(
            <rigpack_pack_toypacket::TpGate as GatePack>::ID,
            rigpack_pack_toypacket::PACK_ID
        );
    }

    #[test]
    fn the_backup_files_are_named_with_the_pack_id() {
        let dir = backup_dir("id-other");
        let b = Bench::new(FakeRadio::new(held()));
        let w = written(write_with::<TcOther>(&b, live(&dir), edited()));
        let stem = format!("toyclone.other2-{}", sha(&held()));
        assert!(w.backup.ends_with(format!("{stem}.img")));
        assert!(w.sidecar.ends_with(format!("{stem}.json")));
        let side: Value = serde_json::from_slice(&fs::read(&w.sidecar).unwrap()).unwrap();
        assert_eq!(side["pack"], "toyclone.other2");
        fs::remove_dir_all(dir).unwrap();
    }

    fn bad_id(e: DriverError) {
        assert_eq!(e.code(), "pack", "{e}");
        assert!(e.to_string().contains("dotted key"), "{e}");
    }

    #[test]
    fn an_invalid_pack_id_is_refused_before_anything_is_opened() {
        let dir = backup_dir("id-bad");
        for (write, read, save) in [
            (
                write_with::<TcEscape> as fn(&Bench, DriverOptions, Vec<u8>) -> _,
                read_with::<TcEscape> as fn(&Bench, DriverOptions) -> _,
                save_backup::<TcEscape> as fn(&Path, &Identity, &[u8]) -> _,
            ),
            (
                write_with::<TcEmpty>,
                read_with::<TcEmpty>,
                save_backup::<TcEmpty>,
            ),
            (
                write_with::<TcUpper>,
                read_with::<TcUpper>,
                save_backup::<TcUpper>,
            ),
            (
                write_with::<TcTrailing>,
                read_with::<TcTrailing>,
                save_backup::<TcTrailing>,
            ),
        ] {
            let b = Bench::new(FakeRadio::new(held()));
            bad_id(err(write(&b, live(&dir), edited())));
            bad_id(err(write(&b, DriverOptions::default(), edited())));
            bad_id(read(&b, live(&dir)).unwrap_err());
            bad_id(save(&dir, &id(), &held()).unwrap_err());
            untouched(&b);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    // ---- the read entry ----

    fn read_with<P: DriverPack + 'static>(
        b: &Bench,
        options: DriverOptions,
    ) -> Result<ReadImage, DriverError> {
        let mut opener = b.clone();
        Driver::<P>::new(options).read(&id(), &mut opener, &mut b.clock())
    }

    fn read_options(dir: &Path) -> DriverOptions {
        DriverOptions {
            backup_dir: Some(dir.to_path_buf()),
            ..DriverOptions::default()
        }
    }

    #[test]
    fn the_read_entry_reads_and_saves_the_image() {
        let dir = backup_dir("read");
        let b = Bench::new(FakeRadio::new(held()));
        let r = read_with::<TcGate>(&b, read_options(&dir)).unwrap();
        assert_eq!(r.image, held());
        assert_eq!(r.identity, id());
        assert_eq!(r.sha256, sha(&held()));
        let stem = format!("toyclone-{}", sha(&held()));
        assert_eq!(r.backup, dir.join(format!("{stem}.img")));
        assert_eq!(r.sidecar, dir.join(format!("{stem}.json")));
        assert_eq!(fs::read(&r.backup).unwrap(), held());
        let side: Value = serde_json::from_slice(&fs::read(&r.sidecar).unwrap()).unwrap();
        assert_eq!(side["pack"], "toyclone");
        assert_eq!(side["model"], "TC1A");
        assert_eq!(side["firmware"], "1.01");
        assert_eq!(side["size"], SIZE_A);
        assert_eq!(side["sha256"], sha(&held()));
        assert_eq!(side["rigpack_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(b.opens().len(), 1);
        assert_eq!(b.write_frames(), 0);
        // the same read again keeps the equal files
        let b = Bench::new(FakeRadio::new(held()));
        assert_eq!(read_with::<TcGate>(&b, read_options(&dir)).unwrap(), r);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_read_entry_reports_the_firmware_and_refuses_another_model_or_size() {
        let dir = backup_dir("read-identity");
        let b = Bench::new(FakeRadio::new(held()).with_firmware("1.00"));
        assert_eq!(
            read_with::<TcGate>(&b, read_options(&dir))
                .unwrap()
                .identity
                .firmware,
            "1.00"
        );
        let b = Bench::new(FakeRadio::new(held()).with_model("TC1B"));
        let e = read_with::<TcGate>(&b, read_options(&dir)).unwrap_err();
        assert_eq!(e.code(), "model-mismatch");
        assert!(e.to_string().contains("TC1B") && e.to_string().contains("TC1A"));
        let b = Bench::new(FakeRadio::new(image("TC1B", "1.10", SIZE_B)));
        let mut opener = b.clone();
        let want = TcGate::identity(&image("TC1B", "1.10", SIZE_B)).unwrap();
        let e = Driver::<TcGate>::new(read_options(&dir))
            .read(&want, &mut opener, &mut b.clock())
            .unwrap_err();
        assert_eq!(e.code(), "size-mismatch");
        assert!(e.to_string().contains("1734") && e.to_string().contains("3334"));
        let b = Bench::new(FakeRadio::new(held()).with_model("TC9Z"));
        let e = read_with::<TcGate>(&b, read_options(&dir)).unwrap_err();
        assert_eq!(e.code(), "backup-unknown");
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            2,
            "only the first read"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_read_entry_needs_a_backup_directory_and_never_overwrites() {
        let b = Bench::new(FakeRadio::new(held()));
        for options in [
            DriverOptions::default(),
            read_options(Path::new("/nonexistent/rigpack-read")),
        ] {
            let e = read_with::<TcGate>(&b, options).unwrap_err();
            assert_eq!(e.code(), "backup-dir-missing");
        }
        untouched(&b);
        let dir = backup_dir("read-exists");
        let file = dir.join(format!("toyclone-{}.img", sha(&held())));
        fs::write(&file, b"other").unwrap();
        let e = read_with::<TcGate>(&b, read_options(&dir)).unwrap_err();
        assert_eq!(e.code(), "backup-exists-different");
        assert_eq!(fs::read(&file).unwrap(), b"other");
        // an opener that fails ends the read with its error; a pack without USB settings reads no packets
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.fail_opens = vec![1]);
        let e = read_with::<TcGate>(&b, read_options(&dir)).unwrap_err();
        assert_eq!(e.code(), "io");
        assert_eq!(b.opens().len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_disconnect_during_the_read_ends_it_without_a_reopen() {
        let dir = backup_dir("read-disconnect");
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.disconnect_sends = vec![3]);
        let e = read_with::<TcGate>(&b, read_options(&dir)).unwrap_err();
        assert_eq!(e.code(), "machine-failed", "{e}");
        assert_eq!(b.opens().len(), 1);
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.disconnect_sends = vec![3]);
        let e = read_with::<TcSendAfterDisconnect>(&b, read_options(&dir)).unwrap_err();
        assert_eq!(e.code(), "send-after-disconnect", "{e}");
        assert_eq!(b.opens().len(), 1);
        assert_eq!(b.sent().len(), 3);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    thread_local! {
        static WRITE_CALLS: Cell<usize> = const { Cell::new(0) };
        static POLICY_CALLS: Cell<usize> = const { Cell::new(0) };
    }

    fn vendor_counted(backup: &[u8]) -> Vec<std::ops::Range<usize>> {
        POLICY_CALLS.with(|c| c.set(c.get() + 1));
        (TcGate::RESOLVERS[0].resolve)(backup)
    }

    /// The TC-1 whose read machine sends a write-set frame; its write factory and its image policy count calls.
    struct TcReadsWrite;

    impl GatePack for TcReadsWrite {
        const ID: &'static str = "toyclone";
        const PROTOCOL: &'static str = TcGate::PROTOCOL;
        const REFINEMENTS: &'static [Refinement] = TcGate::REFINEMENTS;
        const RESOLVERS: &'static [Resolver] = &[Resolver {
            name: "tc_vendor_area",
            resolve: vendor_counted,
        }];
    }

    impl DriverPack for TcReadsWrite {
        fn model_access(model: &str) -> rigpack_proto::ModelAccess {
            TcGate::model_access(model)
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TcGate as DriverPack>::spec()
        }
        fn identity(image: &[u8]) -> Option<Identity> {
            TcGate::identity(image)
        }
        fn radio_owned() -> rigpack_proto::RadioOwned {
            TcGate::radio_owned()
        }
        crate::tests::doubles::tc_hooks!();
        crate::tests::doubles::tc_compat!();
        fn read_machine(_identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            Ok(Box::new(Batches::new(
                vec![vec![
                    Action::Send(IDENT.to_vec()),
                    Action::Send(END.to_vec()),
                    Action::Wait(100),
                ]],
                vec![],
            )))
        }
        fn write_machine(
            identity: &Identity,
            image: ApprovedImage,
        ) -> Result<Box<dyn Machine>, ProtoError> {
            WRITE_CALLS.with(|c| c.set(c.get() + 1));
            TcGate::write_machine(identity, image)
        }
        fn session(identity: &Identity) -> Session<'_> {
            TcGate::session(identity)
        }
        fn regions(identity: &Identity) -> &'static [rigpack_spec::Region] {
            TcGate::regions(identity)
        }
    }

    #[test]
    fn a_read_whose_machine_sends_a_write_frame_is_refused_without_the_write_side() {
        let dir = backup_dir("read-write-frame");
        let b = Bench::new(FakeRadio::new(held()));
        let e = read_with::<TcReadsWrite>(&b, read_options(&dir)).unwrap_err();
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
        assert!(b.sent().is_empty(), "nothing of the batch");
        assert_eq!(WRITE_CALLS.with(Cell::get), 0);
        assert_eq!(POLICY_CALLS.with(Cell::get), 0);
        // the counters count: a policy approval calls the resolver
        ImagePolicy::<TcReadsWrite>::load()
            .unwrap()
            .approve(&held(), edited())
            .unwrap();
        assert_eq!(POLICY_CALLS.with(Cell::get), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pack_without_usb_settings_reads_no_packets() {
        let dir = backup_dir("read-packets-no-usb");
        let mut opener = crate::FakePacketOpener::new(vec![]);
        let mut pack = Driver::<TcGate>::fns();
        pack.protocol = super::without_usb();
        let e = crate::driver::read_packets(
            &pack,
            &read_options(&dir),
            &id(),
            &mut opener,
            &mut SystemClock,
        )
        .unwrap_err();
        assert_eq!(e.code(), "pack");
        fs::remove_dir_all(dir).unwrap();
    }
}

/// The session loop and the rate search over a link behind a bridge (ADR 0015): the line setting of a `Configure` is
/// carried out by the made-up vendor requests of the toy bridge, each gated with the session's gate before any of
/// them is performed, in place of applying the control. A request the gate refuses ends the session before anything
/// of its control or its batch reaches the link.
mod bridge {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::tests::doubles::{tc_bridge_line, TC_BRIDGE_UNLISTED};
    use crate::{
        run_session, Opener, PacketLink, PacketTransport, RateFound, SessionLink, SessionPath,
        StreamLink, StreamTransport,
    };
    use rigpack_proto::{
        Gate, GatedFrame, GatedVendorRequest, Outcome, Refusal, Session, TransportSettings,
        VendorRequest,
    };

    /// What a bridge adds to the vendor requests of a line setting.
    #[derive(Clone, Copy, PartialEq)]
    enum Map {
        /// Only the listed rate and line-control requests.
        Listed,
        /// Then a request the table does not list.
        Unlisted,
        /// Then the latch request, which the table admits on the write path only.
        WriteOnly,
        /// The mapping fails.
        Fails,
        /// The bridge maps nothing: the control is applied.
        Nothing,
        /// Performing a request fails.
        PerformFails,
    }

    #[derive(Default)]
    struct Log {
        performed: Vec<(VendorRequest, String)>,
        sent: Vec<Vec<u8>>,
        applied: Vec<Control>,
        opens: usize,
    }

    /// A stream transport to the toyclone fake radio behind the toy bridge: a performed rate request sets the line
    /// rate the radio hears.
    struct Bridge {
        radio: Rc<RefCell<FakeRadio>>,
        log: Rc<RefCell<Log>>,
        map: Map,
        now: Millis,
        pending: Option<Vec<u8>>,
    }

    impl StreamTransport for Bridge {
        fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
            self.log.borrow_mut().sent.push(frame.bytes().to_vec());
            self.pending = self.radio.borrow_mut().answer(frame.bytes());
            Ok(())
        }
        fn recv(&mut self, deadline: Millis) -> crate::Result<Vec<u8>> {
            match self.pending.take() {
                Some(answer) => {
                    self.now += 1;
                    Ok(answer)
                }
                None => {
                    self.now = self.now.max(deadline);
                    Err(IoError::Timeout)
                }
            }
        }
        fn now(&self) -> Millis {
            self.now
        }
        fn apply(&mut self, control: Control) -> crate::Result<()> {
            self.log.borrow_mut().applied.push(control);
            Ok(())
        }
        fn vendor_requests(&self, control: &Control) -> crate::Result<Vec<VendorRequest>> {
            let Control::Line(line) = control else {
                return Ok(Vec::new());
            };
            let mut requests = tc_bridge_line(line);
            match self.map {
                Map::Unlisted => {
                    requests.push(VendorRequest::out(TC_BRIDGE_UNLISTED, 0, 0, vec![]))
                }
                Map::WriteOnly => requests.push(VendorRequest::out(53, 0, 0, vec![1])),
                Map::Fails => return Err(IoError::Unsupported("toy bridge mapping".into())),
                Map::Nothing => requests.clear(),
                Map::Listed | Map::PerformFails => {}
            }
            Ok(requests)
        }
        fn vendor(&mut self, request: GatedVendorRequest) -> crate::Result<Vec<u8>> {
            if self.map == Map::PerformFails {
                return Err(IoError::Unsupported("toy bridge transfer".into()));
            }
            if request.request() == 49 {
                let rate = u32::from(request.value()) * 100;
                self.radio.borrow_mut().set_line_rate(rate);
            }
            let fields = VendorRequest {
                request: request.request(),
                value: request.value(),
                index: request.index(),
                data: request.data().clone(),
            };
            self.log
                .borrow_mut()
                .performed
                .push((fields, request.entry().to_string()));
            Ok(Vec::new())
        }
    }

    fn bridge(radio: FakeRadio, map: Map) -> (Bridge, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        let b = Bridge {
            radio: Rc::new(RefCell::new(radio)),
            log: Rc::clone(&log),
            map,
            now: 0,
            pending: None,
        };
        (b, log)
    }

    fn id() -> Identity {
        TcGate::identity(&held()).unwrap()
    }

    /// The vendor requests of toyclone's serial line settings.
    fn line_requests(rate: u32) -> Vec<VendorRequest> {
        let line = rigpack_pack_toyclone::proto::protocol()
            .transport
            .clone()
            .unwrap();
        tc_bridge_line(&TransportSettings { rate, ..line })
    }

    fn read(link: &mut dyn SessionLink) -> Result<crate::SessionEnd, DriverError> {
        let mut m = TcGate::read_machine(&id()).unwrap();
        run_session::<TcGate>(
            "read",
            SessionPath::Read,
            &id(),
            &mut *m,
            link,
            &mut NoSleep,
        )
    }

    struct NoSleep;

    impl Clock for NoSleep {
        fn sleep(&mut self, _ms: Millis) {}
    }

    fn performed(log: &Rc<RefCell<Log>>) -> Vec<VendorRequest> {
        log.borrow()
            .performed
            .iter()
            .map(|(r, _)| r.clone())
            .collect()
    }

    #[test]
    fn the_line_setting_of_a_read_session_goes_as_gated_vendor_requests_in_order() {
        let (mut b, log) = bridge(FakeRadio::new(held()), Map::Listed);
        let end = read(&mut StreamLink::new(&mut b)).unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Image(held())));
        assert_eq!(performed(&log), line_requests(19200));
        let entries: Vec<String> = log
            .borrow()
            .performed
            .iter()
            .map(|(_, e)| e.clone())
            .collect();
        assert_eq!(entries, ["tc_bridge_rate", "tc_bridge_line"]);
        assert!(
            log.borrow().applied.is_empty(),
            "the control itself is not applied"
        );
        assert_eq!(log.borrow().sent.len(), end.frames);
    }

    #[test]
    fn an_unlisted_vendor_request_ends_the_session_before_anything_reaches_the_link() {
        let (mut b, log) = bridge(FakeRadio::new(held()), Map::Unlisted);
        let e = read(&mut StreamLink::new(&mut b)).unwrap_err();
        assert_eq!(e.code(), "gate-refused");
        assert!(
            matches!(
                &e,
                DriverError::GateRefused {
                    path: GatePath::Read,
                    refusal: Refusal::NotAdmitted { .. }
                }
            ),
            "{e}"
        );
        let log = log.borrow();
        assert!(log.performed.is_empty() && log.sent.is_empty() && log.applied.is_empty());
    }

    #[test]
    fn a_vendor_request_admitted_only_on_the_write_path_is_refused_in_a_read_session() {
        let (mut b, log) = bridge(FakeRadio::new(held()), Map::WriteOnly);
        let e = read(&mut StreamLink::new(&mut b)).unwrap_err();
        assert!(
            matches!(
                &e,
                DriverError::GateRefused {
                    path: GatePath::Read,
                    refusal: Refusal::NotAdmitted {
                        path: GatePath::Read
                    }
                }
            ),
            "{e}"
        );
        assert!(log.borrow().performed.is_empty() && log.borrow().sent.is_empty());
    }

    #[test]
    fn a_failed_mapping_or_transfer_ends_the_session_as_io() {
        let (mut b, log) = bridge(FakeRadio::new(held()), Map::Fails);
        let e = read(&mut StreamLink::new(&mut b)).unwrap_err();
        assert_eq!(e.code(), "io", "{e}");
        assert!(log.borrow().sent.is_empty());
        let (mut b, log) = bridge(FakeRadio::new(held()), Map::PerformFails);
        let e = read(&mut StreamLink::new(&mut b)).unwrap_err();
        assert!(matches!(e, DriverError::Io(IoError::Unsupported(_))), "{e}");
        assert!(log.borrow().sent.is_empty());
    }

    #[test]
    fn a_bridge_that_maps_nothing_applies_the_control() {
        let (mut b, log) = bridge(FakeRadio::new(held()), Map::Nothing);
        read(&mut StreamLink::new(&mut b)).unwrap();
        assert!(log.borrow().performed.is_empty());
        assert!(matches!(log.borrow().applied[..], [Control::Line(_)]));
    }

    /// A packet transport over the same bridge: one packet per receive.
    struct PacketBridge(Bridge);

    impl PacketTransport for PacketBridge {
        fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
            self.0.send(frame)
        }
        fn recv(&mut self, timeout: Millis, _max_len: usize) -> crate::Result<Vec<u8>> {
            let deadline = self.0.now + timeout;
            self.0.recv(deadline)
        }
        fn now(&self) -> Millis {
            self.0.now
        }
        fn apply(&mut self, control: Control) -> crate::Result<()> {
            self.0.apply(control)
        }
        fn reset(&mut self) -> crate::Result<()> {
            Ok(())
        }
        fn vendor_requests(&self, control: &Control) -> crate::Result<Vec<VendorRequest>> {
            self.0.vendor_requests(control)
        }
        fn vendor(&mut self, request: GatedVendorRequest) -> crate::Result<Vec<u8>> {
            self.0.vendor(request)
        }
    }

    #[test]
    fn a_packet_link_passes_the_bridge_through() {
        let (b, log) = bridge(FakeRadio::new(held()), Map::Listed);
        let mut t = PacketBridge(b);
        t.reset().unwrap();
        let end = read(&mut PacketLink::new(&mut t, 4096)).unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Image(held())));
        assert_eq!(performed(&log), line_requests(19200));
    }

    /// A link with no bridge methods of its own: it maps nothing and performs nothing.
    struct Plain;

    impl SessionLink for Plain {
        fn send(&mut self, _frame: GatedFrame) -> crate::Result<()> {
            Ok(())
        }
        fn recv(&mut self, _deadline: Millis) -> crate::Result<Vec<u8>> {
            Err(IoError::Timeout)
        }
        fn now(&self) -> Millis {
            0
        }
        fn apply(&mut self, _control: Control) -> crate::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_link_without_a_bridge_maps_no_control_and_refuses_a_vendor_request() {
        let mut plain = Plain;
        assert!(plain
            .vendor_requests(&Control::ModemLines {
                dtr: true,
                rts: true
            })
            .unwrap()
            .is_empty());
        let gate = Gate::<TcGate>::new(GatePath::Read, &Session::default()).unwrap();
        let gated = gate.check_vendor(&line_requests(19200)[0]).unwrap();
        let e = plain.vendor(gated).unwrap_err();
        assert!(e.to_string().contains("tc_bridge_rate"), "{e}");
        // the stream and packet transports' own defaults too
        let gated = gate.check_vendor(&line_requests(19200)[1]).unwrap();
        let mut fake = crate::Transcript::new(crate::Kind::Stream, vec![]).stream_fake();
        assert!(
            StreamTransport::vendor_requests(&fake, &Control::Timeout(1))
                .unwrap()
                .is_empty()
        );
        assert!(StreamTransport::vendor(&mut fake, gated).is_err());
        let gated = gate.check_vendor(&line_requests(19200)[1]).unwrap();
        let mut fake = crate::Transcript::new(crate::Kind::Packet, vec![]).packet_fake();
        assert!(
            PacketTransport::vendor_requests(&fake, &Control::Timeout(1))
                .unwrap()
                .is_empty()
        );
        assert!(PacketTransport::vendor(&mut fake, gated).is_err());
    }

    /// Hands out a fresh bridge to the same radio for each open.
    struct Bridges {
        radio: Rc<RefCell<FakeRadio>>,
        log: Rc<RefCell<Log>>,
        map: Map,
    }

    impl Opener for Bridges {
        fn open(&mut self) -> crate::Result<Box<dyn StreamTransport>> {
            self.log.borrow_mut().opens += 1;
            Ok(Box::new(Bridge {
                radio: Rc::clone(&self.radio),
                log: Rc::clone(&self.log),
                map: self.map,
                now: 0,
                pending: None,
            }))
        }
    }

    fn search(radio: FakeRadio, map: Map) -> (Result<RateFound, DriverError>, Rc<RefCell<Log>>) {
        let log = Rc::new(RefCell::new(Log::default()));
        let mut opener = Bridges {
            radio: Rc::new(RefCell::new(radio)),
            log: Rc::clone(&log),
            map,
        };
        let found =
            Driver::<TcGate>::new(DriverOptions::default()).search_rate(&mut opener, &mut NoSleep);
        (found, log)
    }

    #[test]
    fn the_rate_search_sets_each_candidate_through_gated_vendor_requests() {
        let (found, log) = search(FakeRadio::new(held()).with_line_rate(12500), Map::Listed);
        assert_eq!(found.unwrap().rate, 12500);
        let want: Vec<VendorRequest> = [19200, 25000, 12500]
            .into_iter()
            .flat_map(line_requests)
            .collect();
        assert_eq!(performed(&log), want);
        assert!(log.borrow().applied.is_empty());
    }

    #[test]
    fn a_failed_vendor_transfer_ends_the_rate_search_before_any_probe() {
        let (found, log) = search(FakeRadio::new(held()), Map::PerformFails);
        let e = found.unwrap_err();
        assert_eq!(e.code(), "io", "{e}");
        assert_eq!(log.borrow().opens, 1);
        assert!(log.borrow().sent.is_empty());
    }

    #[test]
    fn a_refused_vendor_request_ends_the_rate_search_before_any_probe() {
        let (found, log) = search(FakeRadio::new(held()), Map::Unlisted);
        let e = found.unwrap_err();
        assert_eq!(e.code(), "gate-refused", "{e}");
        let log = log.borrow();
        assert_eq!(log.opens, 1);
        assert!(log.performed.is_empty() && log.sent.is_empty());
    }
}

/// The identity read (G3, R10; ADR 0023) against the toyclone fake radio: one read-path session behind the gate of the
/// empty session, no backup, no write path.
mod identify {
    use super::*;
    use crate::tests::doubles::{
        TcIdentBlock, TcIdentCompleted, TcIdentConfigure, TcIdentNoWrite, TcIdentSave, TcIdentWrite,
    };

    fn identify<P: DriverPack + 'static>(
        b: &Bench,
        options: DriverOptions,
    ) -> Result<Identity, DriverError> {
        let mut opener = b.clone();
        Driver::<P>::new(options).identify(&mut opener, &mut b.clock())
    }

    fn who() -> Identity {
        Identity {
            model: "TC1A".into(),
            firmware: String::new(),
            size: SIZE_A,
        }
    }

    #[test]
    fn the_identify_reads_the_ident_on_one_line_and_needs_no_backup_folder() {
        let b = Bench::new(FakeRadio::new(held()));
        assert_eq!(
            identify::<TcGate>(&b, DriverOptions::default()).unwrap(),
            who()
        );
        assert_eq!(b.opens().len(), 1);
        let sent = b.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].path, sent[0].entry.as_str()),
            (GatePath::Read, "rd_ident")
        );
        assert_eq!(b.write_frames(), 0);
        // a live flag and a backup folder that does not exist change nothing
        let missing = std::env::temp_dir().join("rigpack-identify-missing-dir");
        let options = DriverOptions {
            live: true,
            backup_dir: Some(missing.clone()),
            ..DriverOptions::default()
        };
        let b = Bench::new(FakeRadio::new(held()));
        assert_eq!(identify::<TcGate>(&b, options).unwrap(), who());
        assert!(!missing.exists());
    }

    #[test]
    fn a_pack_without_an_identify_machine_opens_nothing() {
        let b = Bench::new(FakeRadio::new(held()));
        let e = identify::<TcNarrowRead>(&b, DriverOptions::default()).unwrap_err();
        assert_eq!(e.code(), "pack");
        assert!(e.to_string().contains("identify"), "{e}");
        untouched(&b);
        assert!(b.opens().is_empty());
    }

    #[test]
    fn a_machine_that_does_not_end_with_an_identity_is_a_pack_error() {
        let b = Bench::new(FakeRadio::new(held()));
        let e = identify::<TcIdentCompleted>(&b, DriverOptions::default()).unwrap_err();
        assert_eq!(e.code(), "pack");
        assert_eq!(b.opens().len(), 1);
    }

    #[test]
    fn a_silent_radio_fails_the_session_named_identify() {
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.silent_opens = vec![1]);
        let e = identify::<TcGate>(&b, DriverOptions::default()).unwrap_err();
        assert_eq!(e.code(), "machine-failed");
        assert!(
            matches!(&e, DriverError::MachineFailed { session: "identify", failure } if failure.reason == Reason::Timeout),
            "{e}"
        );
        assert_eq!(b.opens().len(), 1, "nothing is reopened or retried");
    }

    #[test]
    fn a_disconnect_ends_the_identify_under_the_read_path_rules() {
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.disconnect_sends = vec![0]);
        let e = identify::<TcGate>(&b, DriverOptions::default()).unwrap_err();
        assert!(
            matches!(&e, DriverError::MachineFailed { session: "identify", failure } if failure.reason == Reason::Disconnected),
            "{e}"
        );
        assert_eq!(b.opens().len(), 1);
    }

    #[test]
    fn a_frame_the_empty_session_does_not_admit_is_refused_and_sends_nothing() {
        // a toyclone block read names the session bound image_length, which the empty session lacks
        let b = Bench::new(FakeRadio::new(held()));
        let e = identify::<TcIdentBlock>(&b, DriverOptions::default()).unwrap_err();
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
        assert!(b.sent().is_empty());
        // a write_set frame is not on the read path at all
        let b = Bench::new(FakeRadio::new(held()));
        let e = identify::<TcIdentWrite>(&b, DriverOptions::default()).unwrap_err();
        assert_eq!(e.code(), "gate-refused");
        assert!(b.sent().is_empty());
        assert_eq!(b.write_frames(), 0);
    }

    #[test]
    fn identify_never_asks_for_a_write_machine_or_writes_a_file() {
        let dir = backup_dir("identify-no-files");
        let b = Bench::new(FakeRadio::new(held()));
        let options = DriverOptions {
            live: true,
            backup_dir: Some(dir.clone()),
            ..DriverOptions::default()
        };
        assert_eq!(identify::<TcIdentNoWrite>(&b, options).unwrap(), who());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_save_backup_of_an_identify_machine_ends_it_and_a_configure_is_applied() {
        let b = Bench::new(FakeRadio::new(held()));
        let e = identify::<TcIdentSave>(&b, DriverOptions::default()).unwrap_err();
        assert_eq!(e.code(), "backup-digest");
        assert!(b.sent().is_empty());
        let b = Bench::new(FakeRadio::new(held()));
        assert_eq!(
            identify::<TcIdentConfigure>(&b, DriverOptions::default()).unwrap(),
            who()
        );
        assert!(b
            .events
            .borrow()
            .iter()
            .any(|e| matches!(e, Ev::Control(_, Control::Line(_)))));
    }

    #[test]
    fn identify_packets_needs_the_usb_settings_of_the_pack() {
        let mut opener = crate::FakePacketOpener::new(vec![]);
        let mut pack = Driver::<TcGate>::fns();
        pack.protocol = super::without_usb();
        let e = crate::driver::identify::identify_packets(&pack, &mut opener, &mut SystemClock)
            .unwrap_err();
        assert_eq!(e.code(), "pack");
        assert!(e.to_string().contains("usb"), "{e}");
    }

    #[test]
    fn a_line_that_does_not_open_and_a_gate_that_cannot_be_built_end_the_identify() {
        let b = Bench::new(FakeRadio::new(held())).knobs(|k| k.fail_opens = vec![1]);
        let e = identify::<TcGate>(&b, DriverOptions::default()).unwrap_err();
        assert_eq!(e.code(), "io");
        assert!(b.sent().is_empty());
        // the empty-session gate cannot be built: a pack error before anything is opened
        let b = Bench::new(FakeRadio::new(held()));
        let mut pack = Driver::<TcGate>::fns();
        pack.probe_gate = || {
            Err(rigpack_proto::ProtoError::Spec {
                step: "gate".to_string(),
                message: "no gate".to_string(),
            })
        };
        let mut opener = b.clone();
        let e = crate::driver::identify::identify(
            &pack,
            &mut crate::driver::link::Streams(&mut opener),
            &mut b.clock(),
        )
        .unwrap_err();
        assert_eq!(e.code(), "pack");
        untouched(&b);
    }

    #[test]
    fn an_invalid_pack_id_opens_nothing() {
        let b = Bench::new(FakeRadio::new(held()));
        let mut pack = Driver::<TcGate>::fns();
        pack.id = "../x";
        let mut opener = b.clone();
        let e = crate::driver::identify::identify(
            &pack,
            &mut crate::driver::link::Streams(&mut opener),
            &mut b.clock(),
        )
        .unwrap_err();
        assert_eq!(e.code(), "pack");
        untouched(&b);
    }
}

/// A session bound that an accepted answer narrows on the read path (R10.22, ADR 0055): a scripted machine reports
/// `(bound, value)` after an answer, and the session core gates the rest of that read session with the smaller bound.
mod answer_bound {
    use std::collections::VecDeque;

    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_pack_toyclone::proto::{TcHooks, IMAGE_LENGTH};
    use rigpack_proto::{
        Action, Block, BlockHooks, DriverPack, GatedFrame, Machine, Millis, Outcome, Refusal,
    };

    use super::{held, GatePath, SIZE_A};
    use crate::{
        run_session, Clock, Control, DriverError, IoError, SessionEnd, SessionLink, SessionPath,
    };

    /// A machine that sends one scripted frame per call and reports the scripted bound after each answer.
    struct Announcer {
        frames: VecDeque<Vec<u8>>,
        announces: VecDeque<Option<(&'static str, u64)>>,
        pending: Option<(&'static str, u64)>,
    }

    impl Announcer {
        fn next(&mut self) -> Vec<Action> {
            match self.frames.pop_front() {
                Some(f) => vec![Action::Send(f)],
                None => vec![Action::Done(Outcome::Completed)],
            }
        }
    }

    impl Machine for Announcer {
        fn start(&mut self, _now: Millis) -> Vec<Action> {
            self.next()
        }
        fn feed(&mut self, _bytes: &[u8], _now: Millis) -> Vec<Action> {
            self.pending = self.announces.pop_front().flatten();
            self.next()
        }
        fn tick(&mut self, _now: Millis) -> Vec<Action> {
            vec![Action::Done(Outcome::Completed)]
        }
        fn disconnected(&mut self) -> Vec<Action> {
            vec![Action::Done(Outcome::Completed)]
        }
        fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
            self.pending.take()
        }
    }

    #[derive(Default)]
    struct Answering {
        sent: Vec<Vec<u8>>,
        unanswered: usize,
    }

    impl SessionLink for Answering {
        fn send(&mut self, frame: GatedFrame) -> Result<(), IoError> {
            self.sent.push(frame.bytes().to_vec());
            self.unanswered += 1;
            Ok(())
        }
        fn recv(&mut self, _deadline: Millis) -> Result<Vec<u8>, IoError> {
            if self.unanswered == 0 {
                return Err(IoError::Timeout);
            }
            self.unanswered -= 1;
            Ok(vec![0xAA])
        }
        fn now(&self) -> Millis {
            0
        }
        fn apply(&mut self, _control: Control) -> Result<(), IoError> {
            Ok(())
        }
    }

    struct NoClock;

    impl Clock for NoClock {
        fn sleep(&mut self, _ms: Millis) {}
    }

    fn read(address: u32, length: usize) -> Vec<u8> {
        TcHooks.read_request(&Block { address, length })
    }

    fn run(
        frames: Vec<Vec<u8>>,
        announces: Vec<Option<(&'static str, u64)>>,
    ) -> (Result<SessionEnd, DriverError>, Vec<Vec<u8>>) {
        let identity = TcGate::identity(&held()).unwrap();
        let mut link = Answering::default();
        let mut machine = Announcer {
            frames: frames.into(),
            announces: announces.into(),
            pending: None,
        };
        let result = run_session::<TcGate>(
            "read",
            SessionPath::Read,
            &identity,
            &mut machine,
            &mut link,
            &mut NoClock,
        );
        (result, link.sent)
    }

    fn on_bound(e: &DriverError) -> bool {
        matches!(
            e,
            DriverError::GateRefused {
                path: GatePath::Read,
                refusal: Refusal::BoundExceeded { bound, .. }
            } if bound == IMAGE_LENGTH
        )
    }

    #[test]
    fn an_answer_narrows_the_bound_and_a_read_past_it_is_refused_and_not_sent() {
        let frames = vec![read(0, 256), read(256, 256), read(512, 256)];
        let (result, sent) = run(frames.clone(), vec![Some((IMAGE_LENGTH, 512)), None]);
        let e = result.unwrap_err();
        assert!(on_bound(&e), "{e:?}");
        assert_eq!(sent, frames[..2]);
        let (result, sent) = run(frames.clone(), vec![None, None]);
        assert!(result.is_ok());
        assert_eq!(sent, frames);
    }

    #[test]
    fn a_larger_value_or_an_unknown_bound_changes_nothing_and_a_second_value_only_narrows() {
        let last = SIZE_A as u32 - 256;
        for announce in [
            Some((IMAGE_LENGTH, SIZE_A as u64 + 1000)),
            Some(("no_such_bound", 10)),
        ] {
            let (result, sent) = run(vec![read(0, 256), read(last, 256)], vec![announce]);
            assert!(result.is_ok(), "{announce:?}");
            assert_eq!(sent.len(), 2);
        }
        let (result, sent) = run(
            vec![read(0, 256), read(256, 256), read(512, 256)],
            vec![Some((IMAGE_LENGTH, 512)), Some((IMAGE_LENGTH, 1024))],
        );
        assert!(on_bound(&result.unwrap_err()));
        assert_eq!(sent.len(), 2);
    }

    #[test]
    fn the_narrowing_lasts_for_one_session() {
        let last = SIZE_A as u32 - 256;
        let frames = vec![read(0, 256), read(last, 256)];
        let (result, _) = run(frames.clone(), vec![Some((IMAGE_LENGTH, 512))]);
        assert!(on_bound(&result.unwrap_err()));
        let (result, sent) = run(frames.clone(), vec![None]);
        assert!(result.is_ok());
        assert_eq!(sent, frames);
    }
}
