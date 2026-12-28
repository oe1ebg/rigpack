//! Unit tier of the per-run secret, the unlock and the re-lock (schema 0.3.33, P60, ADR 0040 WP-A2) on the toypacket
//! fake radio locked with its made-up phrase.

use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toypacket::fake_radio::{FakeRadio as PacketRadio, Fault, Who};
use rigpack_pack_toypacket::proto::{LOCKED_FIRMWARE, LOCK_PHRASE};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    DriverPack, GatePath, GatedFrame, Identity, Millis, SecretValue, UnlockEntry, UnlockPath,
};
use serde_json::json;

use super::{unlock, Report};
use crate::error::{DriverError, IoError};
use crate::tests::bench::{Cut, PacketBench};
use crate::{Control, Driver, DriverOptions, Interrupt, PacketOpener, PacketTransport};

/// The made-up secret that the locked toy radio takes (its phrase without the pad).
const GOOD: &str = "ok";

/// A made-up TP-1 image of `firmware` whose first channel is named `name`.
fn image(firmware: &str, name: &str) -> Vec<u8> {
    let doc = json!({
        "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": firmware},
        "directory": [
            {"table": "channels", "flags": 0, "record_size": 16},
            {"table": "zones", "flags": 0, "record_size": 20},
            {"table": "settings", "flags": 0, "record_size": 12}],
        "channels": [
            {"freq_khz": 446006, "name": name, "mode": "NFM", "power": 2, "dwell_ms": 300},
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

fn locked_image() -> Vec<u8> {
    image(LOCKED_FIRMWARE, "Home")
}

fn locked_identity() -> Identity {
    TpGate::identity(&locked_image()).unwrap()
}

/// The made-up `secret` admitted for a read of the locked identity, with its unlock entry.
fn admitted(secret: &str) -> Option<(SecretValue, UnlockEntry)> {
    let pack = Driver::<TpGate>::fns();
    unlock::admit(
        &pack,
        Some(&locked_identity()),
        &[UnlockPath::Read],
        Some(SecretValue::new(secret)),
    )
    .unwrap()
}

fn locked_radio() -> PacketBench {
    PacketBench::new(PacketRadio::new(locked_image(), Who::Normal).locked(LOCK_PHRASE))
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-unlock-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn files(d: &Path) -> usize {
    fs::read_dir(d).unwrap().count()
}

fn options(d: &Path, live: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(d.to_path_buf()),
        ..DriverOptions::default()
    }
}

fn driver(d: &Path, live: bool, secret: Option<&str>) -> Driver<TpGate> {
    let driver = Driver::<TpGate>::new(options(d, live));
    match secret {
        Some(s) => driver.with_secret(SecretValue::new(s)),
        None => driver,
    }
}

fn read(b: &PacketBench, name: &str, secret: Option<&str>) -> Result<(), DriverError> {
    let d = dir(name);
    let r =
        driver(&d, false, secret).read_packets(&locked_identity(), &mut b.clone(), &mut b.clock());
    fs::remove_dir_all(&d).unwrap();
    r.map(drop)
}

/// The entries of the frames sent on line `line` (from 1).
fn line(b: &PacketBench, line: usize) -> Vec<String> {
    b.sent
        .borrow()
        .iter()
        .filter(|(l, _)| *l == line)
        .map(|(_, f)| f.entry.clone())
        .collect()
}

fn count(b: &PacketBench, entry: &str) -> usize {
    b.entries().iter().filter(|e| *e == entry).count()
}

#[test]
fn a_read_of_the_locked_identity_unlocks_first_and_relocks_before_the_leave() {
    let b = locked_radio();
    read(&b, "read", Some(GOOD)).unwrap();
    let sent = line(&b, 1);
    assert_eq!(sent.first().map(String::as_str), Some("cr_unlock"));
    let n = sent.len();
    assert_eq!(sent[n - 2..], ["cr_relock", "rd_leave"]);
    assert_eq!(count(&b, "cr_unlock"), 1);
    assert_eq!(count(&b, "cr_relock"), 1);
    assert_eq!(b.radio.borrow().unlock_frames(), 1);
    assert_eq!(b.radio.borrow().relocks(), 1);
    assert!(!b.radio.borrow().unlocked());
    // every credential frame that reached the radio is a gated frame naming its credential entry
    for f in b.frames().iter().filter(|f| f.entry.starts_with("cr_")) {
        assert_eq!(f.path, rigpack_proto::GatePath::Read);
    }
}

#[test]
fn without_the_secret_a_read_and_a_write_of_the_locked_identity_end_before_anything_opens() {
    let b = locked_radio();
    let e = read(&b, "missing", None).unwrap_err();
    assert_eq!(e.code(), "secret-missing");
    let text = e.to_string();
    assert!(
        text.contains("tp_phrase") && text.contains("2 to 4"),
        "{text}"
    );
    let d = dir("missing-write");
    for live in [false, true] {
        let e = driver(&d, live, None)
            .write_packets(
                image(LOCKED_FIRMWARE, "Away"),
                &mut b.clone(),
                &mut b.clock(),
            )
            .unwrap_err();
        assert_eq!(e.code(), "secret-missing");
    }
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(b.opens.get(), 0);
}

#[test]
fn a_secret_that_does_not_fit_the_slot_ends_with_secret_invalid_and_never_shows_it() {
    let b = locked_radio();
    for bad in ["q", "qwxyz", "ö"] {
        let e = read(&b, "invalid", Some(bad)).unwrap_err();
        assert_eq!(e.code(), "secret-invalid");
        let text = format!("{e} {e:?}");
        assert!(!text.contains(bad), "{text}");
        assert!(!text.contains(&format!("{} bytes", bad.len())), "{text}");
    }
    assert_eq!(b.opens.get(), 0);
}

#[test]
fn a_refused_unlock_ends_the_read_after_exactly_one_unlock_frame() {
    let b = locked_radio();
    let e = read(&b, "refused", Some("no")).unwrap_err();
    assert!(
        matches!(&e, DriverError::UnlockRefused { session, step } if session == "read" && step == "tp_unlock_step"),
        "{e:?}"
    );
    assert_eq!(e.code(), "unlock-refused");
    assert!(!e.to_string().contains("no "), "{e}");
    assert_eq!(b.entries(), ["cr_unlock"]);
    assert_eq!(b.radio.borrow().unlock_frames(), 1);
}

#[test]
fn a_link_cut_during_the_unlock_is_a_refused_unlock() {
    for cut in [
        Cut::Send { open: 1, send: 1 },
        Cut::Recv { open: 1, send: 1 },
    ] {
        let b = locked_radio().cut(cut);
        let e = read(&b, "cut", Some(GOOD)).unwrap_err();
        assert_eq!(e.code(), "unlock-refused", "{e:?}");
        assert!(count(&b, "cr_unlock") <= 1);
        assert_eq!(b.opens.get(), 1);
    }
}

#[test]
fn a_refused_relock_ends_a_finished_read_with_relock_failed_after_its_leave() {
    let b = PacketBench::new(
        PacketRadio::new(locked_image(), Who::Normal)
            .locked(LOCK_PHRASE)
            .refusing_relock(),
    );
    let e = read(&b, "relock", Some(GOOD)).unwrap_err();
    assert!(
        matches!(&e, DriverError::RelockFailed { session, step, sessions, written: false }
            if session == "read" && step == "tp_relock_step" && sessions == &["read"]),
        "{e:?}"
    );
    assert_eq!(e.code(), "relock-failed");
    let text = e.to_string();
    assert!(text.contains("nothing further was written"), "{text}");
    assert_eq!(count(&b, "cr_relock"), 1);
    let sent = line(&b, 1);
    assert_eq!(sent.last().map(String::as_str), Some("rd_leave"));
}

#[test]
fn a_live_write_unlocks_and_relocks_every_session_on_a_listed_path() {
    let b = locked_radio();
    let d = dir("write");
    let r = driver(&d, true, Some(GOOD))
        .write_packets(
            image(LOCKED_FIRMWARE, "Away"),
            &mut b.clone(),
            &mut b.clock(),
        )
        .unwrap();
    assert!(matches!(r, Report::Written(_)), "{r:?}");
    let opens = b.opens.get();
    assert!(opens >= 3, "{opens}");
    for l in 1..=opens {
        let sent = line(&b, l);
        assert_eq!(sent.first().map(String::as_str), Some("cr_unlock"), "{l}");
        assert_eq!(sent.iter().filter(|e| *e == "cr_unlock").count(), 1, "{l}");
        assert_eq!(sent.iter().filter(|e| *e == "cr_relock").count(), 1, "{l}");
    }
    assert!(b.write_frames() > 0);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_refused_unlock_in_the_backup_read_saves_nothing_and_opens_no_further_session() {
    let b = locked_radio();
    let d = dir("write-refused");
    let e = driver(&d, true, Some("no"))
        .write_packets(
            image(LOCKED_FIRMWARE, "Away"),
            &mut b.clone(),
            &mut b.clock(),
        )
        .unwrap_err();
    assert!(
        matches!(&e, DriverError::UnlockRefused { session, .. } if session == "backup"),
        "{e:?}"
    );
    assert_eq!(files(&d), 0);
    assert_eq!(b.opens.get(), 1);
    assert_eq!(b.write_frames(), 0);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_dry_run_with_a_fitting_secret_opens_nothing() {
    let b = locked_radio();
    let d = dir("dry");
    let r = driver(&d, false, Some(GOOD))
        .write_packets(
            image(LOCKED_FIRMWARE, "Away"),
            &mut b.clone(),
            &mut b.clock(),
        )
        .unwrap();
    assert!(matches!(r, Report::DryRun(_)));
    assert_eq!(b.opens.get(), 0);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_secret_for_an_identity_without_an_unlock_entry_is_dropped_and_changes_nothing() {
    let plain = || PacketBench::holding(image("1.01", "Home"));
    let identity = TpGate::identity(&image("1.01", "Home")).unwrap();
    let (with, without) = (plain(), plain());
    for (b, secret) in [(&with, Some(GOOD)), (&without, None)] {
        let d = dir("plain");
        driver(&d, false, secret)
            .read_packets(&identity, &mut b.clone(), &mut b.clock())
            .unwrap();
        fs::remove_dir_all(&d).unwrap();
    }
    assert_eq!(with.frames(), without.frames());
    assert_eq!(count(&with, "cr_unlock"), 0);
}

#[test]
fn identify_of_the_locked_identity_sends_no_unlock_frame() {
    let b = locked_radio();
    let d = dir("identify");
    let _ = driver(&d, false, Some(GOOD)).identify_packets(&mut b.clone(), &mut b.clock());
    assert_eq!(count(&b, "cr_unlock"), 0);
    fs::remove_dir_all(&d).unwrap();
}

/// An interrupt raised at the `n`-th ask.
struct After(usize);

impl Interrupt for After {
    fn interrupted(&mut self) -> bool {
        self.0 = self.0.saturating_sub(1);
        self.0 == 0
    }
}

#[test]
fn an_interrupted_read_relocks_before_its_leave() {
    let b = locked_radio();
    let d = dir("interrupt");
    let e = driver(&d, false, Some(GOOD))
        .read_packets_interruptible(
            &locked_identity(),
            &mut b.clone(),
            &mut b.clock(),
            &mut After(2),
        )
        .unwrap_err();
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(e.code(), "interrupted", "{e:?}");
    let sent = line(&b, 1);
    assert_eq!(sent.first().map(String::as_str), Some("cr_unlock"));
    let n = sent.len();
    assert_eq!(sent[n - 2..], ["cr_relock", "rd_leave"]);
    assert_eq!(b.radio.borrow().relocks(), 1);
}

/// The read of `b` interrupted at the `n`-th progress, its error, or none when the read ran to its end.
fn read_interrupted_at(b: &PacketBench, n: usize, secret: Option<&str>) -> Option<DriverError> {
    let identity = TpGate::identity(b.radio.borrow().image()).unwrap();
    let d = dir(&format!("progress-{n}"));
    let r = driver(&d, false, secret).read_packets_interruptible(
        &identity,
        &mut b.clone(),
        &mut b.clock(),
        &mut After(n),
    );
    fs::remove_dir_all(&d).unwrap();
    r.err()
}

#[test]
fn an_interrupt_at_every_progress_of_a_read_sends_exactly_one_leave_frame() {
    // R10.19: the last progress included, where the machine's own leave frame waits behind the progress
    for locked in [false, true] {
        let mut points = 0;
        for n in 1.. {
            let b = match locked {
                true => locked_radio(),
                false => PacketBench::holding(image("1.01", "Home")),
            };
            let Some(e) = read_interrupted_at(&b, n, locked.then_some(GOOD)) else {
                break;
            };
            points += 1;
            assert_eq!(e.code(), "interrupted", "{locked} {n}: {e:?}");
            assert_eq!(
                e.leave(),
                Some(crate::error::LeaveOutcome::Answered),
                "{locked} {n}"
            );
            assert_eq!(count(&b, "rd_leave"), 1, "{locked} {n}");
            let sent = line(&b, 1);
            assert_eq!(sent.last().map(String::as_str), Some("rd_leave"));
            if locked {
                // the re-lock once, before the leave frame
                assert_eq!(count(&b, "cr_relock"), 1, "{n}");
                let k = sent.len();
                assert_eq!(sent[k - 2..], ["cr_relock", "rd_leave"], "{n}");
                assert_eq!(b.radio.borrow().relocks(), 1);
            }
        }
        assert!(points >= 3, "{locked}: {points} progress points");
    }
}

#[test]
fn an_interrupt_at_every_progress_of_the_backup_read_of_a_live_write_sends_one_leave_and_no_write()
{
    let edited = image("1.01", "Away");
    let mut points = 0;
    for n in 1.. {
        let b = PacketBench::holding(image("1.01", "Home"));
        let d = dir(&format!("backup-progress-{n}"));
        let r = driver(&d, true, None).write_packets_interruptible(
            edited.clone(),
            &mut b.clone(),
            &mut b.clock(),
            &mut After(n),
        );
        fs::remove_dir_all(&d).unwrap();
        if b.opens.get() > 1 {
            // the interrupt fell after the backup read
            break;
        }
        points += 1;
        let e = r.map(drop).unwrap_err();
        assert_eq!(e.code(), "interrupted", "{n}: {e:?}");
        assert_eq!(e.leave(), Some(crate::error::LeaveOutcome::Answered), "{n}");
        assert_eq!(count(&b, "rd_leave"), 1, "{n}");
        assert_eq!(b.write_frames(), 0, "{n}");
    }
    assert!(points >= 3, "{points} progress points");
}

#[test]
fn the_debug_output_of_a_driver_and_of_its_errors_never_holds_the_secret() {
    let d = dir("debug");
    let held = driver(&d, false, Some("zq"));
    let text = format!("{held:?}");
    assert!(text.contains("<held>") && !text.contains("zq"), "{text}");
    assert!(format!("{:?}", driver(&d, false, None)).contains("<none>"));
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn admit_drops_a_secret_when_the_identity_is_unknown_or_out_of_scope() {
    let pack = Driver::<TpGate>::fns();
    let paths = [UnlockPath::Read, UnlockPath::Write];
    let secret = || Some(SecretValue::new(GOOD));
    assert!(unlock::admit(&pack, None, &paths, secret())
        .unwrap()
        .is_none());
    let other = TpGate::identity(&image("1.01", "Home")).unwrap();
    assert!(unlock::admit(&pack, Some(&other), &paths, secret())
        .unwrap()
        .is_none());
    assert!(
        unlock::admit(&pack, Some(&locked_identity()), &paths, secret())
            .unwrap()
            .is_some()
    );
}

/// The locked radio with `fault`.
fn faulty(fault: Fault) -> PacketBench {
    PacketBench::new(
        PacketRadio::new(locked_image(), Who::Normal)
            .locked(LOCK_PHRASE)
            .with_fault(fault),
    )
}

#[test]
fn a_session_that_fails_after_an_accepted_unlock_still_relocks_once() {
    let b = faulty(Fault::Nak(1));
    let e = read(&b, "failed", Some(GOOD)).unwrap_err();
    assert!(
        e.code() != "unlock-refused" && e.code() != "relock-failed",
        "{e:?}"
    );
    let sent = line(&b, 1);
    assert_eq!(sent.first().map(String::as_str), Some("cr_unlock"));
    assert_eq!(count(&b, "cr_unlock"), 1);
    assert_eq!(count(&b, "cr_relock"), 1);
    let relock = sent.iter().position(|e| e == "cr_relock").unwrap();
    assert!(sent[..relock].iter().all(|e| e != "rd_leave"), "{sent:?}");
    assert_eq!(b.radio.borrow().relocks(), 1);
}

#[test]
fn a_session_that_ends_by_disconnect_sends_no_relock() {
    let b = faulty(Fault::Disconnect(2));
    let e = read(&b, "gone", Some(GOOD)).unwrap_err();
    assert!(e.code() != "relock-failed", "{e:?}");
    assert_eq!(count(&b, "cr_unlock"), 1);
    assert_eq!(count(&b, "cr_relock"), 0);
}

#[test]
fn a_disconnect_during_the_relock_sends_it_once_and_no_leave_follows() {
    let whole = locked_radio();
    read(&whole, "whole", Some(GOOD)).unwrap();
    // the re-lock is the second last packet of the read, before its leave
    let relock = whole.radio.borrow().packets() - 2;
    let b = faulty(Fault::Disconnect(relock));
    let e = read(&b, "relock-gone", Some(GOOD)).unwrap_err();
    assert!(e.code() != "unlock-refused", "{e:?}");
    assert_eq!(count(&b, "cr_relock"), 1);
    // the held batch's leave frame is handed once to the same link (R10.19), which fails it: it never reaches the
    // radio, and no re-lock follows it
    assert_eq!(count(&b, "rd_leave"), 0);
    assert_eq!(e.leave(), Some(crate::error::LeaveOutcome::Unsent), "{e:?}");
}

/// The packet link of `bench` with a fault that is not a disconnect in session `open`: at the send of its re-lock
/// frame, or at the receive of the answer.
struct RelockFault {
    bench: PacketBench,
    open: usize,
    at_send: bool,
}

struct RelockFaultLink {
    link: Box<dyn PacketTransport>,
    armed: bool,
    at_send: bool,
    relocking: bool,
}

fn fault<T>() -> crate::Result<T> {
    Err(IoError::Unsupported("fault".into()))
}

impl PacketOpener for RelockFault {
    fn open(&mut self) -> crate::Result<Box<dyn PacketTransport>> {
        let link = self.bench.open()?;
        Ok(Box::new(RelockFaultLink {
            link,
            armed: self.bench.opens.get() == self.open,
            at_send: self.at_send,
            relocking: false,
        }))
    }
}

impl PacketTransport for RelockFaultLink {
    fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
        self.relocking = self.armed && frame.entry() == "cr_relock";
        if self.relocking && self.at_send {
            return fault();
        }
        self.link.send(frame)
    }

    fn recv(&mut self, timeout: Millis, max_len: usize) -> crate::Result<Vec<u8>> {
        if self.relocking {
            return fault();
        }
        self.link.recv(timeout, max_len)
    }

    fn now(&self) -> Millis {
        self.link.now()
    }

    fn apply(&mut self, control: Control) -> crate::Result<()> {
        self.link.apply(control)
    }

    fn reset(&mut self) -> crate::Result<()> {
        self.link.reset()
    }
}

#[test]
fn a_link_fault_at_the_relock_of_a_live_write_installs_the_image_and_ends_with_io_and_no_read_back()
{
    let away = image(LOCKED_FIRMWARE, "Away");
    let whole = locked_radio();
    let d = dir("relock-fault-whole");
    driver(&d, true, Some(GOOD))
        .write_packets(away.clone(), &mut whole.clone(), &mut whole.clock())
        .unwrap();
    fs::remove_dir_all(&d).unwrap();
    // the write session is the one line on the write path; the read-back follows it
    let open = whole
        .sent
        .borrow()
        .iter()
        .find(|(_, f)| f.path == GatePath::Write)
        .unwrap()
        .0;
    assert!(whole.opens.get() > open);
    let sent = line(&whole, open);
    for at_send in [true, false] {
        let b = locked_radio();
        let d = dir("relock-fault");
        let mut opener = RelockFault {
            bench: b.clone(),
            open,
            at_send,
        };
        let e = driver(&d, true, Some(GOOD))
            .write_packets(away.clone(), &mut opener, &mut b.clock())
            .unwrap_err();
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(e.code(), "io", "{at_send}: {e:?}");
        assert_eq!(e.leave(), Some(crate::error::LeaveOutcome::Answered));
        // every frame of a whole write session, the leave frame once and last; a re-lock that failed at its send
        // never reached the radio
        let want: Vec<String> = sent
            .iter()
            .filter(|f| !at_send || *f != "cr_relock")
            .cloned()
            .collect();
        assert_eq!(line(&b, open), want, "{at_send}");
        assert_eq!(want.iter().filter(|f| *f == "rd_leave").count(), 1);
        assert_eq!(want.last().map(String::as_str), Some("rd_leave"));
        // the radio holds the complete image, and no read-back was opened
        assert_eq!(b.radio.borrow().image(), &away[..], "{at_send}");
        assert_eq!(b.opens.get(), open, "{at_send}");
    }
}

#[test]
fn the_session_unlock_needs_the_packs_frames_and_a_frame_the_secret_fits() {
    let identity = locked_identity();
    let other = TpGate::identity(&image("1.01", "Home")).unwrap();
    let base = Driver::<TpGate>::fns();
    let no_unlock = super::PackFns {
        unlock_frame: |_, _| None,
        ..Driver::<TpGate>::fns()
    };
    let no_relock = super::PackFns {
        relock_frame: |_, _| None,
        ..Driver::<TpGate>::fns()
    };
    let unfit = super::PackFns {
        unlock_frame: |_, _| Some(Vec::new()),
        ..Driver::<TpGate>::fns()
    };
    // outside a run with a secret no session unlocks
    assert!(unlock::session_unlock(&base, &identity, GatePath::Read)
        .unwrap()
        .is_none());
    let codes = unlock::scoped(admitted(GOOD), || {
        let some = unlock::session_unlock(&base, &identity, GatePath::Write)?;
        assert!(some.is_some_and(|u| u.relock.is_some() && u.relock_step == "tp_relock_step"));
        assert!(unlock::session_unlock(&base, &other, GatePath::Read)?.is_none());
        let code =
            |pack: &super::PackFns| match unlock::session_unlock(pack, &identity, GatePath::Read) {
                Err(e) => (e.code(), e.to_string()),
                Ok(_) => ("none", String::new()),
            };
        Ok([code(&no_unlock), code(&no_relock), code(&unfit)])
    })
    .unwrap();
    assert!(codes[0].1.contains("no unlock frame"), "{codes:?}");
    assert!(codes[1].1.contains("no re-lock frame"), "{codes:?}");
    assert_eq!(codes[2].0, "secret-invalid", "{codes:?}");
    assert!(codes.iter().all(|(_, t)| !t.contains(GOOD)), "{codes:?}");
    // a re-lock noted outside a run changes nothing
    unlock::note_relock_failed("read", "tp_relock_step");
}

/// Every `.rs`, `.ts`, `.js` and `.svelte` file under `dir`, with its text.
fn sources(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if path.is_dir() && !["node_modules", "target", "dist"].contains(&name.as_str()) {
            sources(&path, out);
        } else if [".rs", ".ts", ".js", ".svelte"]
            .iter()
            .any(|x| name.ends_with(x))
        {
            out.push((path.clone(), fs::read_to_string(&path).unwrap_or_default()));
        }
    }
}

/// The shell files that take the caller's per-run secret and hand it to the driver or the session core (ADR 0040 WP-A4):
/// the CLI's secret sources and its radio runs, and the wasm session. No other shell, binding or MCP file names it.
const SECRET_HANDLERS: [&str; 4] = [
    "crates/rigpack-cli/src/radio.rs",
    "crates/rigpack-cli/src/secret.rs",
    "crates/rigpack-wasm/src/radio.rs",
    "crates/rigpack-wasm/src/lib.rs",
];

/// A test file of a shell (it may name the per-run input to exercise it).
fn is_test(rel: &str) -> bool {
    rel.contains("/tests/") || rel.ends_with("_tests.rs") || rel.ends_with(".test.ts")
}

/// No shell, binding or MCP code builds a marked gate: the only caller of `Gate::new_with_secret` outside the gate is
/// the driver's table of pack functions. Only the shell files that take the caller's per-run secret hand one to the
/// driver or the session core, and no MCP file does (ADR 0040 WP-A4, SPEC G3).
#[test]
fn no_shell_binding_or_mcp_code_builds_a_marked_gate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for d in [
        "crates/rigpack-cli",
        "crates/rigpack-py",
        "crates/rigpack-wasm",
        "packages",
    ] {
        sources(&root.join(d), &mut found);
    }
    assert!(!found.is_empty());
    let mut handlers = Vec::new();
    for (path, text) in &found {
        let rel = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        for word in ["new_with_secret", "marked_gate", "Gate::new_with"] {
            assert!(!text.contains(word), "{rel} names {word}");
        }
        let names = ["with_secret(", "SecretValue"]
            .iter()
            .any(|w| text.contains(w));
        if names && !is_test(&rel) {
            assert!(
                SECRET_HANDLERS.contains(&rel.as_str()),
                "{rel} names the secret"
            );
            handlers.push(rel.clone());
        }
        if rel
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .starts_with("mcp")
            && !is_test(&rel)
        {
            assert!(!names, "{rel} names the secret");
        }
    }
    assert!(
        handlers
            .iter()
            .any(|h| h.starts_with("crates/rigpack-wasm")),
        "{handlers:?}"
    );
    let mut io = Vec::new();
    sources(&root.join("crates/rigpack-io/src"), &mut io);
    let builders: Vec<String> = io
        .iter()
        .filter(|(p, t)| t.contains("new_with_secret(") && !p.ends_with("unlock_tests.rs"))
        .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(builders, ["mod.rs"]);
}

// ------------------------------------------------------------------ a failed re-lock ends the run (REQ-10)

#[test]
fn a_refused_relock_in_the_backup_read_opens_no_later_session_and_writes_nothing() {
    let b = PacketBench::new(
        PacketRadio::new(locked_image(), Who::Normal)
            .locked(LOCK_PHRASE)
            .refusing_relock(),
    );
    let d = dir("write-relock");
    let e = driver(&d, true, Some(GOOD))
        .write_packets(
            image(LOCKED_FIRMWARE, "Away"),
            &mut b.clone(),
            &mut b.clock(),
        )
        .unwrap_err();
    fs::remove_dir_all(&d).unwrap();
    assert!(
        matches!(&e, DriverError::RelockFailed { session, step, sessions, written: false }
            if session == "backup" && step == "tp_relock_step" && sessions == &["backup"]),
        "{e:?}"
    );
    assert_eq!(e.code(), "relock-failed");
    let text = e.to_string();
    assert!(
        text.contains("nothing further was written") && !text.contains("verified"),
        "{text}"
    );
    // the backup read alone unlocked and sent its one re-lock: no drift check, write session or read-back followed
    assert_eq!(count(&b, "cr_unlock"), 1);
    assert_eq!(count(&b, "cr_relock"), 1);
    assert_eq!(b.radio.borrow().unlock_frames(), 1);
    assert_eq!(b.write_frames(), 0);
    assert!((2..=b.opens.get()).all(|l| line(&b, l).is_empty()));
}

#[test]
fn after_a_failed_relock_only_the_read_back_of_an_opened_write_still_opens() {
    let pack = Driver::<TpGate>::fns();
    let identity = locked_identity();
    let secret = || admitted(GOOD);
    // before the write session: the next session of either path ends with relock-failed before it opens
    for path in [GatePath::Read, GatePath::Write] {
        let e = unlock::scoped(secret(), || {
            unlock::session_unlock(&pack, &identity, GatePath::Read)?;
            unlock::note_relock_failed("backup", "tp_relock_step");
            unlock::session_unlock(&pack, &identity, path).map(drop)
        })
        .unwrap_err();
        assert!(
            matches!(&e, DriverError::RelockFailed { session, sessions, written: false, .. }
                if session == "backup" && sessions == &["backup"]),
            "{e:?}"
        );
    }
    // once the write session has opened, the read-back and the verification read still open; every failure is kept
    // and the run ends with the first one, every one listed and the write marked done
    let e = unlock::scoped(secret(), || {
        unlock::session_unlock(&pack, &identity, GatePath::Write)?;
        unlock::note_relock_failed("write", "tp_relock_step");
        assert!(unlock::session_unlock(&pack, &identity, GatePath::Read)?.is_some());
        unlock::note_relock_failed("read-back", "tp_relock_step");
        assert!(unlock::session_unlock(&pack, &identity, GatePath::Read)?.is_some());
        let failed: Vec<String> = unlock::relocks_failed()
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert_eq!(failed, ["write", "read-back"]);
        Ok(())
    })
    .unwrap_err();
    assert!(
        matches!(&e, DriverError::RelockFailed { session, sessions, written: true, .. }
            if session == "write" && sessions == &["write", "read-back"]),
        "{e:?}"
    );
    // the text lists every failed session and says plainly that the write was done, verified and kept
    let text = e.to_string();
    assert!(
        text.contains("write") && text.contains("read-back") && text.contains("done and verified"),
        "{text}"
    );
    // a failure inside the run's own error keeps that error
    let e = unlock::scoped(secret(), || -> Result<(), DriverError> {
        unlock::note_relock_failed("read", "tp_relock_step");
        Err(DriverError::Interrupted)
    })
    .unwrap_err();
    assert_eq!(e.code(), "interrupted");
    assert!(unlock::relocks_failed().is_empty());
}

// ------------------------------------------------------------------ no credential frame twice (REQ-11)

/// A read-path session machine that sends `frame`, then once sends it again as a declared block-read retry would (with
/// a repeat of the frame), then ends.
struct Retrying {
    frame: Vec<u8>,
    fed: usize,
    repeat: bool,
}

impl rigpack_proto::Machine for Retrying {
    fn start(&mut self, now: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        vec![
            rigpack_proto::Action::Send(self.frame.clone()),
            rigpack_proto::Action::Wait(now + 200),
        ]
    }

    fn feed(&mut self, _: &[u8], now: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        self.fed += 1;
        match self.fed {
            1 => {
                self.repeat = true;
                vec![
                    rigpack_proto::Action::Send(self.frame.clone()),
                    rigpack_proto::Action::Wait(now + 200),
                ]
            }
            _ => vec![rigpack_proto::Action::Done(
                rigpack_proto::Outcome::Completed,
            )],
        }
    }

    fn tick(&mut self, _: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        vec![rigpack_proto::Action::Failed(rigpack_proto::Failure {
            reason: rigpack_proto::Reason::Timeout,
            step: "read_block".to_string(),
            address: None,
            key: None,
        })]
    }

    fn disconnected(&mut self) -> Vec<rigpack_proto::Action> {
        Vec::new()
    }

    fn take_repeat(&mut self) -> Option<rigpack_proto::Repeat> {
        std::mem::take(&mut self.repeat).then_some(rigpack_proto::Repeat {
            window_ms: 5,
            pause_ms: 5,
        })
    }
}

/// The test's link to the locked fake radio: every frame goes to the radio, its answers come back in order; with
/// `event` set, that frame arrives before the answer to the first frame.
struct RadioLink {
    radio: PacketRadio,
    now: rigpack_proto::Millis,
    pending: std::collections::VecDeque<Vec<u8>>,
    event: Option<Vec<u8>>,
    sent: Vec<Vec<u8>>,
}

impl RadioLink {
    fn answer(&mut self, step: super::step::Step) -> super::step::Event {
        use super::step::{Event, Step};
        use rigpack_pack_toypacket::fake_radio::Reply;
        self.now += 1;
        match step {
            Step::Clock => Event::Tick { now: self.now },
            Step::Map(_) => Event::Requests(Vec::new()),
            Step::Control(_) | Step::Vendor(_) => Event::Applied,
            Step::Sleep(_) => Event::Slept,
            Step::Progress(_) => Event::Noted,
            Step::Open { .. } => Event::Opened,
            Step::Send { frame, .. } => {
                let bytes = frame.bytes().to_vec();
                if let Reply::Packet(p) = self.radio.handle(&bytes) {
                    self.pending.push_back(p);
                }
                if let Some(event) = self.event.take().filter(|_| self.sent.is_empty()) {
                    self.pending.push_front(event);
                }
                self.sent.push(bytes);
                Event::Sent { now: self.now }
            }
            Step::Receive { .. } => match self.pending.pop_front() {
                Some(bytes) => Event::Received {
                    bytes,
                    now: self.now,
                },
                None => Event::Received {
                    bytes: Vec::new(),
                    now: self.now + 1000,
                },
            },
            other => panic!("unexpected step {other:?}"),
        }
    }
}

/// One read-path session of `machine` in a run with the good secret, on the locked radio; `event` arrives before the
/// unlock answer.
fn unlocked_session(
    machine: Box<dyn rigpack_proto::Machine>,
    event: Option<Vec<u8>>,
) -> (Result<super::SessionEnd, DriverError>, RadioLink) {
    use super::step::{Core, Output};
    let mut link = RadioLink {
        radio: PacketRadio::new(locked_image(), Who::Normal).locked(LOCK_PHRASE),
        now: 0,
        pending: Default::default(),
        event,
        sent: Vec::new(),
    };
    let end = unlock::scoped(admitted(GOOD), || {
        let mut core = Core::new(super::flow::session_on(
            Driver::<TpGate>::fns(),
            "read",
            None,
            locked_identity(),
            super::exchange::Held::Owned(machine),
            super::served::Serving::Off,
        ));
        let mut output = core.start();
        loop {
            match output {
                Output::Step(step) => output = core.step(link.answer(step)),
                Output::End(result) => return result,
            }
        }
    });
    (end, link)
}

fn ident_frame() -> Vec<u8> {
    use rigpack_pack_toypacket::proto::{cmd, message, mode};
    message(cmd::IDENT, mode::NORMAL, 0, 0, &[])
}

fn sent_with(link: &RadioLink, sync: u8) -> usize {
    link.sent
        .iter()
        .filter(|f| f.first() == Some(&sync))
        .count()
}

#[test]
fn a_read_with_a_block_read_retry_and_a_repeat_never_sends_the_unlock_frame_twice() {
    use rigpack_pack_toypacket::proto::{RELOCK_SYNC, UNLOCK_SYNC};
    let machine = Retrying {
        frame: ident_frame(),
        fed: 0,
        repeat: false,
    };
    let (end, link) = unlocked_session(Box::new(machine), None);
    let end = end.unwrap();
    assert_eq!(end.outcome, Ok(rigpack_proto::Outcome::Completed));
    // the machine's frame went out twice; the unlock and the re-lock once each, the unlock first
    let ident = ident_frame();
    assert_eq!(link.sent.iter().filter(|f| **f == ident).count(), 2);
    assert_eq!(sent_with(&link, UNLOCK_SYNC), 1);
    assert_eq!(sent_with(&link, RELOCK_SYNC), 1);
    assert_eq!(
        link.sent.first().and_then(|f| f.first()),
        Some(&UNLOCK_SYNC)
    );
    assert_eq!(link.radio.unlock_frames(), 1);
    assert_eq!(link.radio.relocks(), 1);
}

#[test]
fn an_event_before_the_unlock_answer_is_set_aside_and_the_answer_still_counts() {
    use rigpack_pack_toypacket::proto::{packet, RELOCK_SYNC, UNLOCK_SYNC};
    // the declared link alert: the packet envelope with the command word 7f01 and one level byte
    let alert = packet(&[0x7f, 0x01, 0x03]);
    let machine = Retrying {
        frame: ident_frame(),
        fed: 1,
        repeat: false,
    };
    let (end, link) = unlocked_session(Box::new(machine), Some(alert));
    let end = end.unwrap();
    // the unlock was accepted: the machine ran and the session re-locked; no credential frame went out twice
    assert_eq!(end.outcome, Ok(rigpack_proto::Outcome::Completed));
    assert_eq!(sent_with(&link, UNLOCK_SYNC), 1);
    assert_eq!(sent_with(&link, RELOCK_SYNC), 1);
    assert_eq!(link.sent.iter().filter(|f| **f == ident_frame()).count(), 1);
    assert_eq!(link.radio.unlock_frames(), 1);
    assert_eq!(link.radio.relocks(), 1);
}

#[test]
fn a_run_drops_its_secret_and_a_later_run_on_the_same_driver_ends_with_secret_missing() {
    // ADR 0040 WP-A3: the secret is never remembered across runs, after a success and after a refused unlock
    for (secret, ok) in [(GOOD, true), ("no", false)] {
        let d = dir("forget");
        let held = driver(&d, false, Some(secret));
        let b = locked_radio();
        let first = held.read_packets(&locked_identity(), &mut b.clone(), &mut b.clock());
        assert_eq!(first.is_ok(), ok, "{secret}");
        let text = format!("{held:?}");
        assert!(
            text.contains("<none>") && !text.contains("<held>"),
            "{text}"
        );
        let later = locked_radio();
        let e = held
            .read_packets(&locked_identity(), &mut later.clone(), &mut later.clock())
            .unwrap_err();
        assert_eq!(e.code(), "secret-missing");
        assert_eq!(later.opens.get(), 0);
        assert!(later.entries().is_empty());
        fs::remove_dir_all(&d).unwrap();
    }
}

// ------------------------------------------------------------------ the session core takes the secret (ADR 0040 WP-A4)

/// The conformance folder.
fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance")
}

/// The recorded unlock scenarios of the toy packet radio: name, transcripts in file order, the `driver` record.
fn scenarios() -> Vec<(String, Vec<crate::Transcript>, serde_json::Value)> {
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(conformance().join("MANIFEST.json")).unwrap()).unwrap();
    let mut out: std::collections::BTreeMap<String, Vec<(String, serde_json::Value)>> =
        Default::default();
    for key in manifest["files"].as_object().unwrap().keys() {
        let Some((scenario, file)) = key
            .strip_prefix("toypacket/unlock/")
            .and_then(|r| r.split_once('/'))
        else {
            continue;
        };
        let doc = serde_json::from_slice(&fs::read(conformance().join(key)).unwrap()).unwrap();
        out.entry(scenario.to_string())
            .or_default()
            .push((file.to_string(), doc));
    }
    out.into_iter()
        .map(|(name, mut files)| {
            files.sort_by(|a, b| a.0.cmp(&b.0));
            let first = files[0].1["driver"].clone();
            let transcripts = files
                .iter()
                .map(|(_, d)| crate::Transcript::from_json(d).unwrap())
                .collect();
            (name, transcripts, first)
        })
        .collect()
}

/// A clock that never waits.
struct Quiet;

impl crate::Clock for Quiet {
    fn sleep(&mut self, _ms: rigpack_proto::Millis) {}
}

/// What a replay sent, link by link (bytes, path, entry), and how it ended (`ok` or the error code).
type Replayed = (Vec<Vec<(Vec<u8>, GatePath, String)>>, String);

fn replayed<T>(opener: &crate::FakePacketOpener, result: Result<T, DriverError>) -> Replayed {
    let links = opener
        .links()
        .iter()
        .map(|l| {
            l.borrow()
                .sent()
                .iter()
                .map(|f| (f.bytes.clone(), f.path, f.entry.clone()))
                .collect()
        })
        .collect();
    let end = match result {
        Ok(_) => "ok".to_string(),
        Err(e) => e.code().to_string(),
    };
    (links, end)
}

#[test]
fn the_step_core_replays_every_recorded_unlock_scenario_as_the_native_driver_does() {
    use super::step;
    let all = scenarios();
    assert_eq!(all.len(), 4);
    for (name, transcripts, first) in all {
        let image = fs::read(conformance().join(first["image"].as_str().unwrap())).unwrap();
        let identity = TpGate::identity(&image).unwrap();
        let secret = first["secret"].as_str().unwrap();
        let d = dir(&format!("core-{name}"));
        // the native driver's replay
        let mut native = crate::FakePacketOpener::new(transcripts.clone());
        let r = driver(&d, false, Some(secret)).read_packets(&identity, &mut native, &mut Quiet);
        let native = replayed(&native, r);
        // the step core with the scenario's identity and secret, pumped outside any run of the driver
        let mut pumped = crate::FakePacketOpener::new(transcripts);
        let core = step::read_packets::<TpGate>(&options(&d, false), &identity)
            .with_secret(SecretValue::new(secret));
        let r = super::pump(core, &mut super::PacketLines(&mut pumped), &mut Quiet);
        let pumped = replayed(&pumped, r);
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(pumped, native, "{name}");
        assert_eq!(pumped.1, first["expect"].as_str().unwrap_or("ok"), "{name}");
        assert!(
            pumped.0.iter().flatten().any(|f| f.2 == "cr_unlock"),
            "{name}"
        );
        // the run left no secret behind on this thread
        assert!(
            unlock::session_unlock(&Driver::<TpGate>::fns(), &identity, GatePath::Read)
                .unwrap()
                .is_none()
        );
    }
}

/// Every write entry of the session core for `image`, each a dry run with the secret `secret`.
fn write_cores(
    d: &Path,
    live: bool,
    image: &[u8],
    secret: Option<&str>,
) -> Vec<super::step::Core<'static, Report>> {
    use super::step;
    let o = options(d, live);
    let cores = vec![
        step::write::<TpGate>(&o, image.to_vec()),
        step::write_variant::<TpGate>(&o, false, image.to_vec()),
        step::write_packets::<TpGate>(&o, image.to_vec()),
        step::write_packets_variant::<TpGate>(&o, false, image.to_vec()),
        step::write_variant_interruptible::<TpGate>(&o, false, image.to_vec()),
        step::write_packets_variant_interruptible::<TpGate>(&o, false, image.to_vec()),
        step::write_gatt_variant::<TpGate>(&o, false, image.to_vec()),
        step::write_gatt_variant_interruptible::<TpGate>(&o, false, image.to_vec()),
    ];
    cores
        .into_iter()
        .map(|c| match secret {
            Some(s) => c.with_secret(SecretValue::new(s)),
            None => c,
        })
        .collect()
}

/// Every read entry of the session core for `identity` with the secret `secret`.
fn read_cores(
    d: &Path,
    identity: &Identity,
    secret: Option<&str>,
) -> Vec<super::step::Core<'static, super::ReadImage>> {
    use super::step;
    use rigpack_proto::ReadMode;
    let o = options(d, false);
    let mode = ReadMode::Plan;
    let cores = vec![
        step::read::<TpGate>(&o, identity),
        step::read_with::<TpGate>(&o, identity, mode),
        step::read_packets::<TpGate>(&o, identity),
        step::read_packets_with::<TpGate>(&o, identity, mode),
        step::read_with_interruptible::<TpGate>(&o, identity, mode),
        step::read_packets_with_interruptible::<TpGate>(&o, identity, mode),
        step::read_gatt_with::<TpGate>(&o, identity, mode),
        step::read_gatt_with_interruptible::<TpGate>(&o, identity, mode),
    ];
    cores
        .into_iter()
        .map(|c| match secret {
            Some(s) => c.with_secret(SecretValue::new(s)),
            None => c,
        })
        .collect()
}

/// The code of a core that ends at its start, before any step.
fn ended_at_start<T>(mut core: super::step::Core<'_, T>) -> String {
    match core.start() {
        super::step::Output::End(Err(e)) => {
            let text = format!("{e} {e:?}");
            assert!(!text.contains("qwxyz") && !text.contains(GOOD), "{text}");
            e.code().to_string()
        }
        super::step::Output::End(Ok(_)) => "ok".to_string(),
        super::step::Output::Step(step) => panic!("a step before the secret check: {step:?}"),
    }
}

#[test]
fn every_read_and_write_entry_of_the_step_core_checks_the_secret_before_any_step() {
    let d = dir("core-check");
    let locked = image(LOCKED_FIRMWARE, "Away");
    for live in [false, true] {
        for core in write_cores(&d, live, &locked, None) {
            assert_eq!(ended_at_start(core), "secret-missing");
        }
        for bad in ["q", "qwxyz", "ö"] {
            for core in write_cores(&d, live, &locked, Some(bad)) {
                assert_eq!(ended_at_start(core), "secret-invalid");
            }
        }
    }
    for core in read_cores(&d, &locked_identity(), None) {
        assert_eq!(ended_at_start(core), "secret-missing");
    }
    for core in read_cores(&d, &locked_identity(), Some("qwxyz")) {
        assert_eq!(ended_at_start(core), "secret-invalid");
    }
    // an ended core stays ended
    let mut core = write_cores(&d, false, &locked, None).remove(0);
    let _ = core.start();
    assert!(matches!(core.start(), super::step::Output::End(Err(_))));
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_step_core_dry_run_of_the_locked_image_with_the_secret_plans_and_opens_nothing() {
    let d = dir("core-dry");
    let b = locked_radio();
    let core =
        super::step::write_packets::<TpGate>(&options(&d, false), image(LOCKED_FIRMWARE, "Away"))
            .with_secret(SecretValue::new(GOOD));
    let r = super::pump(
        core,
        &mut super::PacketLines(&mut b.clone()),
        &mut b.clock(),
    )
    .unwrap();
    assert!(matches!(r, Report::DryRun(_)), "{r:?}");
    assert_eq!(b.opens.get(), 0);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_live_step_core_write_unlocks_every_session_as_the_native_driver_does() {
    let run = |core: bool| {
        let b = locked_radio();
        let d = dir(&format!("core-live-{core}"));
        let img = image(LOCKED_FIRMWARE, "Away");
        let r = if core {
            let c = super::step::write_packets::<TpGate>(&options(&d, true), img)
                .with_secret(SecretValue::new(GOOD));
            super::pump(c, &mut super::PacketLines(&mut b.clone()), &mut b.clock())
        } else {
            driver(&d, true, Some(GOOD)).write_packets(img, &mut b.clone(), &mut b.clock())
        };
        fs::remove_dir_all(&d).unwrap();
        assert!(matches!(r, Ok(Report::Written(_))), "{core}: {r:?}");
        let sent: Vec<(usize, Vec<u8>, GatePath, String)> = b
            .sent
            .borrow()
            .iter()
            .map(|(l, f)| (*l, f.bytes.clone(), f.path, f.entry.clone()))
            .collect();
        let radio = b.radio.borrow();
        let counts = (radio.unlock_frames(), radio.relocks());
        (sent, counts.0, counts.1)
    };
    let (core, native) = (run(true), run(false));
    assert_eq!(core, native);
    assert!(core.1 >= 3, "{:?}", core.1);
    assert_eq!(core.1, core.2);
}

#[test]
fn a_step_core_relock_failure_ends_as_the_native_driver_does() {
    let run = |core: bool| {
        let b = PacketBench::new(
            PacketRadio::new(locked_image(), Who::Normal)
                .locked(LOCK_PHRASE)
                .refusing_relock(),
        );
        let d = dir(&format!("core-relock-{core}"));
        let r = if core {
            let c = super::step::read_packets::<TpGate>(&options(&d, false), &locked_identity())
                .with_secret(SecretValue::new(GOOD));
            super::pump(c, &mut super::PacketLines(&mut b.clone()), &mut b.clock()).map(drop)
        } else {
            read(&b, &format!("core-relock-n-{core}"), Some(GOOD))
        };
        let _ = fs::remove_dir_all(&d);
        (format!("{:?}", r.unwrap_err()), b.entries())
    };
    let (core, native) = (run(true), run(false));
    assert_eq!(core, native);
    assert!(core.0.contains("RelockFailed"), "{}", core.0);
}

#[test]
fn a_step_core_drops_a_secret_that_no_unlock_entry_covers_and_a_later_core_has_none() {
    let identity = TpGate::identity(&image("1.01", "Home")).unwrap();
    let run = |secret: Option<&str>| {
        let b = PacketBench::holding(image("1.01", "Home"));
        let d = dir("core-plain");
        let core = read_cores(&d, &identity, secret).remove(2);
        super::pump(
            core,
            &mut super::PacketLines(&mut b.clone()),
            &mut b.clock(),
        )
        .unwrap();
        fs::remove_dir_all(&d).unwrap();
        b.frames()
    };
    let (with, without) = (run(Some(GOOD)), run(None));
    assert_eq!(with, without);
    assert!(with.iter().all(|f| !f.entry.starts_with("cr_")));
    // a core that held a secret leaves none for the next core of the same thread
    let d = dir("core-later");
    let b = locked_radio();
    let first = super::step::read_packets::<TpGate>(&options(&d, false), &locked_identity())
        .with_secret(SecretValue::new(GOOD));
    super::pump(
        first,
        &mut super::PacketLines(&mut b.clone()),
        &mut b.clock(),
    )
    .unwrap();
    let later = super::step::read_packets::<TpGate>(&options(&d, false), &locked_identity());
    assert_eq!(ended_at_start(later), "secret-missing");
    // other entries drop a secret unused
    let identify = super::step::identify_packets::<TpGate>().with_secret(SecretValue::new(GOOD));
    assert!(format!("{identify:?}").contains("<none>"));
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn between_its_steps_a_step_core_leaves_no_secret_on_the_thread() {
    use super::step::Output;
    let d = dir("core-between");
    let b = locked_radio();
    let mut link = RadioLink {
        radio: PacketRadio::new(locked_image(), Who::Normal).locked(LOCK_PHRASE),
        now: 0,
        pending: Default::default(),
        event: None,
        sent: Vec::new(),
    };
    let mut core = super::step::read_packets::<TpGate>(&options(&d, false), &locked_identity())
        .with_secret(SecretValue::new(GOOD));
    let mut output = core.start();
    let mut steps = 0;
    let end = loop {
        assert!(unlock::session_unlock(
            &Driver::<TpGate>::fns(),
            &locked_identity(),
            GatePath::Read
        )
        .unwrap()
        .is_none());
        match output {
            Output::Step(super::step::Step::Folder(_)) => {
                output = core.step(super::step::Event::Folder { usable: true })
            }
            Output::Step(super::step::Step::Store { .. }) => {
                output = core.step(super::step::Event::Stored)
            }
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => break result,
        }
        steps += 1;
    };
    end.unwrap();
    assert!(steps > 3);
    assert_eq!(link.radio.unlock_frames(), 1);
    assert_eq!(link.radio.relocks(), 1);
    drop(b);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_debug_output_of_a_step_core_shows_no_secret_byte_or_length() {
    let d = dir("core-debug");
    for secret in ["zq", "zqx9"] {
        let core = read_cores(&d, &locked_identity(), Some(secret)).remove(0);
        let text = format!("{core:?}");
        assert!(text.contains("<held>"), "{text}");
        assert!(!text.contains(secret), "{text}");
        assert!(!text.chars().any(|c| c.is_ascii_digit()), "{text}");
    }
    let core = read_cores(&d, &locked_identity(), None).remove(0);
    assert!(format!("{core:?}").contains("<none>"));
    // once the run ended the secret is gone
    let mut core = write_cores(&d, false, &image(LOCKED_FIRMWARE, "Away"), Some("q")).remove(0);
    let _ = core.start();
    assert!(format!("{core:?}").contains("<none>"));
    fs::remove_dir_all(&d).unwrap();
}

/// One session of a machine that sends `frame`, on `path`, in a session core holding the good secret: the core's own
/// per-run secret path, with no run of the driver in force.
fn core_session(
    frame: Vec<u8>,
    path: GatePath,
) -> (Result<super::SessionEnd, DriverError>, RadioLink) {
    use super::flow::FlowExt;
    use super::step::{Core, Output};
    let mut link = RadioLink {
        radio: PacketRadio::new(locked_image(), Who::Normal).locked(LOCK_PHRASE),
        now: 0,
        pending: Default::default(),
        event: None,
        sent: Vec::new(),
    };
    let pack = Driver::<TpGate>::fns();
    let digest = (path == GatePath::Write).then(|| "0".repeat(64));
    let machine = Retrying {
        frame,
        fed: 1,
        repeat: false,
    };
    let flow = super::flow::open(None).then(move |()| {
        super::flow::session_on(
            pack,
            "write",
            digest,
            locked_identity(),
            super::exchange::Held::Owned(Box::new(machine)),
            super::served::Serving::Off,
        )
    });
    let mut core = Core::admitting(flow, unlock::Admission::read(&pack, &locked_identity()))
        .with_secret(SecretValue::new(GOOD));
    let mut output = core.start();
    let end = loop {
        match output {
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => break result,
        }
    };
    (end, link)
}

#[test]
fn through_the_step_core_with_a_secret_the_set_secret_frame_is_refused_on_both_paths() {
    use rigpack_pack_toypacket::proto::{
        setsecret_request, RELOCK_SYNC, SETSECRET_SYNC, UNLOCK_SYNC,
    };
    for path in [GatePath::Read, GatePath::Write] {
        let (end, link) = core_session(setsecret_request("ok", "zz"), path);
        assert!(end.is_err(), "{path:?}: {end:?}");
        assert_eq!(end.as_ref().unwrap_err().code(), "gate-refused", "{path:?}");
        // the session unlocked behind the marked gate, and the set-secret frame never left the core
        assert_eq!(sent_with(&link, UNLOCK_SYNC), 1, "{path:?}");
        assert_eq!(sent_with(&link, SETSECRET_SYNC), 0, "{path:?}");
        assert!(sent_with(&link, RELOCK_SYNC) <= 1, "{path:?}");
        let text = format!("{end:?}");
        assert!(!text.contains(GOOD) && !text.contains("6f6b"), "{text}");
    }
    // the same session's ordinary frame goes out behind the unlock
    let (end, link) = core_session(ident_frame(), GatePath::Read);
    assert_eq!(end.unwrap().outcome, Ok(rigpack_proto::Outcome::Completed));
    assert_eq!(sent_with(&link, UNLOCK_SYNC), 1);
    assert_eq!(sent_with(&link, RELOCK_SYNC), 1);
}

/// Drive `core` past its first step, then start it again: the second start does not answer the pending step and ends
/// the run with `io`; after that the core stays ended. Returns the first output's kind and the two end codes.
fn restarted<T: std::fmt::Debug>(mut core: super::step::Core<'_, T>) -> (bool, String, String) {
    use super::step::Output;
    let code = |o: Output<T>| match o {
        Output::End(Err(e)) => {
            let text = format!("{e} {e:?}");
            assert!(!text.contains(GOOD) && !text.contains("6f6b"), "{text}");
            e.code().to_string()
        }
        other => panic!("not an error end: {other:?}"),
    };
    let stepped = matches!(core.start(), Output::Step(_));
    let unanswered = code(core.start());
    let ended = code(core.start());
    assert!(format!("{core:?}").contains("<none>"));
    (stepped, unanswered, ended)
}

#[test]
fn a_step_core_with_or_without_a_secret_ends_with_io_on_an_event_that_answers_nothing() {
    let d = dir("core-unanswered");
    let locked = image(LOCKED_FIRMWARE, "Away");
    let plain = image("1.01", "Home");
    let plain_identity = TpGate::identity(&plain).unwrap();
    let expected = (true, "io".to_string(), "io".to_string());
    // a held secret and none, for the read and the write result
    let read_held = read_cores(&d, &locked_identity(), Some(GOOD)).remove(2);
    let read_none = read_cores(&d, &plain_identity, None).remove(2);
    let write_held = write_cores(&d, true, &locked, Some(GOOD)).remove(2);
    let write_none = write_cores(&d, true, &plain, None).remove(2);
    assert_eq!(restarted(read_held), expected);
    assert_eq!(restarted(read_none), expected);
    assert_eq!(restarted(write_held), expected);
    assert_eq!(restarted(write_none), expected);
    // a refused secret ends the core at its start, and it stays ended
    let mut refused = write_cores(&d, true, &locked, Some("q")).remove(2);
    assert!(
        matches!(refused.start(), super::step::Output::End(Err(e)) if e.code() == "secret-invalid")
    );
    assert!(matches!(refused.start(), super::step::Output::End(Err(e)) if e.code() == "io"));
    // the same write core with the secret runs to its end through the pump
    let b = locked_radio();
    let r = super::pump(
        write_cores(&d, false, &locked, Some(GOOD)).remove(2),
        &mut super::PacketLines(&mut b.clone()),
        &mut b.clock(),
    );
    assert!(matches!(r, Ok(Report::DryRun(_))), "{r:?}");
    fs::remove_dir_all(&d).unwrap();
}

// ------------------------------------------------------------------ the run's capture watch (ADR 0040 follow-up)

/// How many `secret` redactions a recorder makes on this thread, now, in a received frame that holds the made-up
/// secret in plain and padded form.
fn echo_redactions() -> usize {
    use crate::{Event, Kind, PacketTransport, RedactionKind, Tap, Transcript};
    let frame = [b"<".as_slice(), GOOD.as_bytes(), b"|", LOCK_PHRASE, b">"].concat();
    let fake = Transcript::new(
        Kind::Packet,
        vec![Event::Recv {
            at: 1,
            bytes: frame.clone(),
        }],
    )
    .packet_fake();
    let mut tap = Tap::record(fake);
    assert_eq!(
        tap.recv(1000, 64).unwrap(),
        frame,
        "the caller gets the real bytes"
    );
    tap.transcript(Kind::Packet)
        .redactions
        .iter()
        .filter(|r| r.kind == RedactionKind::Secret)
        .count()
}

#[test]
fn the_capture_watch_lives_exactly_as_long_as_the_run_that_admitted_the_secret() {
    assert_eq!(echo_redactions(), 0, "no run, no watch");
    // inside the run the taps redact the echo; after it ends no watch remains
    let inside = unlock::scoped(admitted(GOOD), || Ok(echo_redactions())).unwrap();
    assert!(inside >= 2, "both forms redacted inside the run: {inside}");
    assert_eq!(echo_redactions(), 0, "after a run that succeeded");
    // a run that ends with an error
    let e = unlock::scoped(admitted(GOOD), || -> Result<(), DriverError> {
        assert!(echo_redactions() > 0);
        Err(DriverError::Interrupted)
    })
    .unwrap_err();
    assert_eq!(e.code(), "interrupted");
    assert_eq!(echo_redactions(), 0, "after a run that failed");
    // a run that returns early, before its first step: the session core's run state is dropped unfinished
    let pack = Driver::<TpGate>::fns();
    let scope = unlock::Admission::read(&pack, &locked_identity())
        .admit(Some(SecretValue::new(GOOD)))
        .unwrap();
    assert!(scope.is_some());
    assert!(
        echo_redactions() > 0,
        "the core's watch starts at admission"
    );
    drop(scope);
    assert_eq!(echo_redactions(), 0, "after a run state dropped unfinished");
    // a run that panics
    let panicked = std::panic::catch_unwind(|| {
        let _ = unlock::scoped(admitted(GOOD), || -> Result<(), DriverError> {
            panic!("made-up failure")
        });
    });
    assert!(panicked.is_err());
    assert_eq!(echo_redactions(), 0, "after a run that panicked");
    // a dropped secret makes no watch
    let other = TpGate::identity(&image("1.01", "Home")).unwrap();
    let dropped = unlock::admit(
        &pack,
        Some(&other),
        &[UnlockPath::Read],
        Some(SecretValue::new(GOOD)),
    )
    .unwrap();
    let none = unlock::scoped(dropped, || Ok(echo_redactions())).unwrap();
    assert_eq!(
        none, 0,
        "a secret that no unlock entry covers is not watched"
    );
}

#[test]
fn a_read_of_a_radio_that_echoes_the_phrase_succeeds_and_its_transcript_holds_no_form_of_it() {
    use rigpack_pack_toypacket::fake_radio::Echo;
    for echo in [Echo::Plain, Echo::Padded] {
        let d = dir(&format!("echo-{echo:?}"));
        let b = PacketBench::new(
            PacketRadio::new(locked_image(), Who::Normal)
                .locked(LOCK_PHRASE)
                .echoing(echo),
        );
        let report = driver(&d, false, Some(GOOD)).read_packets(
            &locked_identity(),
            &mut b.clone(),
            &mut b.clock(),
        );
        fs::remove_dir_all(&d).unwrap();
        assert!(report.is_ok(), "{echo:?}: {:?}", report.err());
        assert_eq!(b.radio.borrow().unlock_frames(), 1, "{echo:?}");
    }
}

// ------------------------------------------------------------------ a bound an accepted answer narrows (R10.22)

/// A session machine that sends its scripted batches one per event (an answer or a timeout) and reports `report`
/// as the bound an accepted answer announced after its first event.
struct Announcing {
    batches: std::collections::VecDeque<Vec<rigpack_proto::Action>>,
    report: Option<(&'static str, u64)>,
    pending: Option<(&'static str, u64)>,
}

impl Announcing {
    fn new(batches: Vec<Vec<rigpack_proto::Action>>, report: (&'static str, u64)) -> Announcing {
        Announcing {
            batches: batches.into(),
            report: Some(report),
            pending: None,
        }
    }

    fn next(&mut self) -> Vec<rigpack_proto::Action> {
        self.pending = self.report.take();
        self.batches.pop_front().unwrap_or_else(|| {
            vec![rigpack_proto::Action::Done(
                rigpack_proto::Outcome::Completed,
            )]
        })
    }
}

impl rigpack_proto::Machine for Announcing {
    fn start(&mut self, _: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        self.batches.pop_front().unwrap_or_default()
    }

    fn feed(&mut self, _: &[u8], _: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        self.next()
    }

    fn tick(&mut self, _: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        self.next()
    }

    fn disconnected(&mut self) -> Vec<rigpack_proto::Action> {
        Vec::new()
    }

    fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
        self.pending.take()
    }
}

/// A block read of the toypacket protocol.
fn block_read(address: u16, length: u16) -> Vec<u8> {
    use rigpack_pack_toypacket::proto::{cmd, message, mode};
    message(cmd::READ, mode::NORMAL, address, length, &[])
}

/// A batch that sends `frames` and waits for an answer.
fn sends(frames: &[Vec<u8>]) -> Vec<rigpack_proto::Action> {
    frames
        .iter()
        .map(|f| rigpack_proto::Action::Send(f.clone()))
        .chain([rigpack_proto::Action::Wait(1_000_000)])
        .collect()
}

/// One session of `machine` on the locked radio: on the read path, with the good secret when `secret` is set (it then
/// unlocks), or on the write path with `digest` (no unlock covers it).
fn bound_session(
    machine: Announcing,
    digest: Option<String>,
    secret: bool,
) -> (Result<super::SessionEnd, DriverError>, RadioLink) {
    bound_session_of(Driver::<TpGate>::fns(), machine, digest, secret)
}

/// [`bound_session`] with the pack functions `pack`.
fn bound_session_of(
    pack: super::PackFns,
    machine: Announcing,
    digest: Option<String>,
    secret: bool,
) -> (Result<super::SessionEnd, DriverError>, RadioLink) {
    use super::step::{Core, Output};
    let mut link = RadioLink {
        radio: PacketRadio::new(locked_image(), Who::Normal).locked(LOCK_PHRASE),
        now: 0,
        pending: Default::default(),
        event: None,
        sent: Vec::new(),
    };
    let admitted = admitted(GOOD).filter(|_| secret);
    let end = unlock::scoped(admitted, || {
        let mut core = Core::new(super::flow::session_on(
            pack,
            "read",
            digest,
            locked_identity(),
            super::exchange::Held::Owned(Box::new(machine)),
            super::served::Serving::Off,
        ));
        let mut output = core.start();
        loop {
            match output {
                Output::Step(step) => output = core.step(link.answer(step)),
                Output::End(result) => return result,
            }
        }
    });
    (end, link)
}

fn on_image_length(e: &DriverError) -> bool {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    matches!(
        e,
        DriverError::GateRefused {
            path: rigpack_proto::GatePath::Read,
            refusal: rigpack_proto::Refusal::BoundExceeded { bound, .. },
        } if bound == IMAGE_LENGTH
    )
}

#[test]
fn an_unlocking_read_session_that_narrows_refuses_a_read_past_the_bound_and_still_relocks() {
    use rigpack_pack_toypacket::proto::{IMAGE_LENGTH, RELOCK_SYNC, UNLOCK_SYNC};
    let batches = vec![
        sends(&[block_read(0, 32)]),
        sends(&[block_read(32, 32)]),
        sends(&[block_read(64, 32)]),
    ];
    let (end, link) = bound_session(Announcing::new(batches, (IMAGE_LENGTH, 64)), None, true);
    let e = end.unwrap_err();
    assert!(on_image_length(&e), "{e:?}");
    // the read up to the narrowed bound went out, the one past it did not
    assert!(link.sent.contains(&block_read(32, 32)));
    assert!(!link.sent.contains(&block_read(64, 32)));
    // the gate rebuilt with the secret marker still admits the session's re-lock frame, once
    assert_eq!(sent_with(&link, UNLOCK_SYNC), 1);
    assert_eq!(sent_with(&link, RELOCK_SYNC), 1);
    assert_eq!(link.radio.relocks(), 1);
}

#[test]
fn a_narrowing_gates_the_whole_batch_it_arrives_with_and_a_larger_value_changes_nothing() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    let batch = [block_read(32, 16), block_read(48, 16), block_read(56, 16)];
    let batches = vec![sends(&[block_read(0, 32)]), sends(&batch)];
    let (end, link) = bound_session(
        Announcing::new(batches.clone(), (IMAGE_LENGTH, 64)),
        None,
        false,
    );
    assert!(on_image_length(&end.unwrap_err()));
    // the last frame ends past 64: no frame of that batch is sent
    assert!(batch.iter().all(|f| !link.sent.contains(f)));
    // a value above the static bound changes nothing: the same batch goes out in full
    let (end, link) = bound_session(
        Announcing::new(batches, (IMAGE_LENGTH, 100_000)),
        None,
        false,
    );
    assert_eq!(end.unwrap().outcome, Ok(rigpack_proto::Outcome::Completed));
    assert!(batch.iter().all(|f| link.sent.contains(f)));
}

#[test]
fn a_write_path_session_ignores_the_bound_its_machine_reports() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    let batches = vec![sends(&[block_read(0, 32)]), sends(&[block_read(64, 32)])];
    let machine = Announcing::new(batches, (IMAGE_LENGTH, 64));
    let (end, link) = bound_session(machine, Some("0".repeat(64)), false);
    assert_eq!(end.unwrap().outcome, Ok(rigpack_proto::Outcome::Completed));
    assert!(link.sent.contains(&block_read(64, 32)));
}

/// A read gate that wraps the pack's gate and keeps none of its inputs, as a test wrapper does: it has no narrowed
/// form of its own.
struct Plain(super::GateFn);

impl super::exchange::PathGate for Plain {
    fn actions(
        &self,
        actions: Vec<rigpack_proto::Action>,
    ) -> Result<Vec<rigpack_proto::GatedAction>, rigpack_proto::Refusal> {
        self.0.actions(actions)
    }

    fn vendor(
        &self,
        request: &rigpack_proto::VendorRequest,
    ) -> Result<rigpack_proto::GatedVendorRequest, rigpack_proto::Refusal> {
        self.0.vendor(request)
    }
}

fn plain_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<super::GateFn, rigpack_proto::ProtoError> {
    (Driver::<TpGate>::fns().gate)(path, identity, narrowed)
        .map(|g| Box::new(Plain(g)) as super::GateFn)
}

/// The pack's gate wrapped in [`Plain`], which cannot be built narrowed.
fn unnarrowable_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<super::GateFn, rigpack_proto::ProtoError> {
    if !narrowed.is_empty() {
        return Err(rigpack_proto::ProtoError::Spec {
            step: "gate".into(),
            message: "made-up refusal of a narrowed gate".into(),
        });
    }
    plain_gate(path, identity, narrowed)
}

#[test]
fn a_gate_without_its_inputs_narrows_through_the_packs_plain_read_gate() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    let batches = vec![
        sends(&[block_read(0, 32)]),
        sends(&[block_read(32, 32)]),
        sends(&[block_read(64, 32)]),
    ];
    let pack = super::PackFns {
        gate: plain_gate,
        ..Driver::<TpGate>::fns()
    };
    let (end, link) = bound_session_of(
        pack,
        Announcing::new(batches, (IMAGE_LENGTH, 64)),
        None,
        false,
    );
    let e = end.unwrap_err();
    assert!(on_image_length(&e), "{e:?}");
    assert!(link.sent.contains(&block_read(32, 32)));
    assert!(!link.sent.contains(&block_read(64, 32)));
}

#[test]
fn a_narrowed_gate_the_pack_cannot_build_ends_the_session_before_the_next_batch() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    let batches = vec![sends(&[block_read(0, 32)]), sends(&[block_read(32, 32)])];
    let pack = super::PackFns {
        gate: unnarrowable_gate,
        ..Driver::<TpGate>::fns()
    };
    let (end, link) = bound_session_of(
        pack,
        Announcing::new(batches, (IMAGE_LENGTH, 64)),
        None,
        false,
    );
    let e = end.unwrap_err();
    assert!(matches!(e, DriverError::Pack(_)), "{e:?}");
    assert!(link.sent.contains(&block_read(0, 32)));
    assert!(!link.sent.contains(&block_read(32, 32)));
}

/// A write frame of the toypacket protocol: every read-path gate refuses it.
fn write_frame() -> Vec<u8> {
    use rigpack_pack_toypacket::proto::{cmd, message, mode};
    message(cmd::WRITE, mode::NORMAL, 0, 16, &[0; 16])
}

#[test]
fn a_frame_a_read_session_refuses_before_a_reported_bound_stays_refused_after_it() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    // the plain read session and the marked (unlocking) read session
    for secret in [false, true] {
        let batches = vec![sends(&[block_read(0, 16)]), sends(&[write_frame()])];
        let (end, link) = bound_session(Announcing::new(batches, (IMAGE_LENGTH, 64)), None, secret);
        let e = end.unwrap_err();
        assert!(
            matches!(
                e,
                DriverError::GateRefused {
                    path: GatePath::Read,
                    refusal: rigpack_proto::Refusal::NotAdmitted { .. },
                }
            ),
            "{secret}: {e:?}"
        );
        assert!(link.sent.contains(&block_read(0, 16)), "{secret}");
        assert!(!link.sent.contains(&write_frame()), "{secret}");
    }
}

// ------------------------------------------------------------------ identify and the probes keep their gate (R10.22)

/// Run `core` on `link` to its end.
fn drive<T>(mut core: super::step::Core<'_, T>, link: &mut RadioLink) -> Result<T, DriverError> {
    use super::step::Output;
    let mut output = core.start();
    loop {
        match output {
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => return result,
        }
    }
}

fn plain_link() -> RadioLink {
    RadioLink {
        radio: PacketRadio::new(locked_image(), Who::Normal),
        now: 0,
        pending: Default::default(),
        event: None,
        sent: Vec::new(),
    }
}

thread_local! {
    /// The bound the made-up identify machine of [`announcing_identify`] reports after its first answer.
    static IDENTIFY_REPORT: std::cell::Cell<Option<(&'static str, u64)>> =
        const { std::cell::Cell::new(None) };
}

/// A made-up identify machine: the ident frame, then a block read, with the report of [`IDENTIFY_REPORT`].
fn announcing_identify() -> Result<Box<dyn rigpack_proto::Machine>, rigpack_proto::ProtoError> {
    let batches = vec![sends(&[ident_frame()]), sends(&[block_read(0, 32)])];
    Ok(Box::new(Announcing {
        batches: batches.into(),
        report: IDENTIFY_REPORT.get(),
        pending: None,
    }))
}

/// An identify run of [`announcing_identify`] with `report`.
fn identify_with(
    report: Option<(&'static str, u64)>,
) -> (Result<Identity, DriverError>, RadioLink) {
    IDENTIFY_REPORT.set(report);
    let pack = super::PackFns {
        identify: announcing_identify,
        ..Driver::<TpGate>::fns()
    };
    let mut link = plain_link();
    let end = drive(
        super::step::Core::new(super::flow::identify(pack, None)),
        &mut link,
    );
    (end, link)
}

#[test]
fn identify_keeps_the_empty_session_gate_when_its_machine_reports_a_bound() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    // without a report and with one below the static bound: the empty session refuses the block read, unsent
    for report in [None, Some((IMAGE_LENGTH, 64))] {
        let (end, link) = identify_with(report);
        let e = end.unwrap_err();
        assert!(
            matches!(
                e,
                DriverError::GateRefused {
                    path: GatePath::Read,
                    ..
                }
            ),
            "{report:?}: {e:?}"
        );
        assert!(link.sent.contains(&ident_frame()), "{report:?}");
        assert!(!link.sent.contains(&block_read(0, 32)), "{report:?}");
    }
    // the pack's read gate under the reported bound admits that block read: a rebuild into it would widen the gate
    let pack = Driver::<TpGate>::fns();
    for identity in [super::flow::nobody(), locked_identity()] {
        let gate = (pack.gate)(GatePath::Read, &identity, &[(IMAGE_LENGTH, 64)]).unwrap();
        let admitted = gate.actions(vec![rigpack_proto::Action::Send(block_read(0, 32))]);
        assert!(admitted.is_ok(), "{admitted:?}");
    }
}

#[test]
fn the_empty_session_gate_rebuilds_as_the_empty_session_gate() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    let pack = Driver::<TpGate>::fns();
    let empty = (pack.probe_gate)().unwrap();
    let rebuilt = empty
        .narrowed(&[(IMAGE_LENGTH, 64)], None)
        .expect("the empty-session gate knows its inputs")
        .unwrap();
    for frame in [ident_frame(), block_read(0, 32), write_frame()] {
        let send = || vec![rigpack_proto::Action::Send(frame.clone())];
        assert_eq!(
            empty.actions(send()).is_ok(),
            rebuilt.actions(send()).is_ok(),
            "{frame:02x?}"
        );
    }
}

/// A gate that keeps none of its inputs and admits every frame the pack's read gate of [`locked_identity`] admits.
struct Wide(super::GateFn);

impl super::exchange::PathGate for Wide {
    fn actions(
        &self,
        actions: Vec<rigpack_proto::Action>,
    ) -> Result<Vec<rigpack_proto::GatedAction>, rigpack_proto::Refusal> {
        self.0.actions(actions)
    }

    fn vendor(
        &self,
        request: &rigpack_proto::VendorRequest,
    ) -> Result<rigpack_proto::GatedVendorRequest, rigpack_proto::Refusal> {
        self.0.vendor(request)
    }
}

/// One session of `machine` on a plain radio behind `gate`, as a probe of the rate search when `probe` is set.
fn session_behind(
    machine: Announcing,
    gate: super::GateFn,
    probe: bool,
) -> (Result<super::SessionEnd, DriverError>, RadioLink) {
    let mut link = plain_link();
    let flow = super::flow::exchange(
        Driver::<TpGate>::fns(),
        "probe",
        GatePath::Read,
        String::new(),
        locked_identity(),
        super::exchange::Held::Owned(Box::new(machine)),
        gate,
        probe,
        None,
    );
    let end = drive(super::step::Core::new(flow), &mut link);
    (end, link)
}

#[test]
fn a_probe_of_the_rate_search_ignores_the_bound_its_machine_reports() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    let batches = || vec![sends(&[ident_frame()]), sends(&[block_read(64, 32)])];
    let gate = || (Driver::<TpGate>::fns().gate)(GatePath::Read, &locked_identity(), &[]).unwrap();
    // a probe: the report changes nothing, the read past 64 goes out as without it
    for report in [(IMAGE_LENGTH, 100_000), (IMAGE_LENGTH, 64)] {
        let (end, link) = session_behind(Announcing::new(batches(), report), gate(), true);
        assert_eq!(
            end.unwrap().outcome,
            Ok(rigpack_proto::Outcome::Completed),
            "{report:?}"
        );
        assert!(link.sent.contains(&block_read(64, 32)), "{report:?}");
    }
    // the same session that is no probe narrows: the probe rule alone keeps the probe's gate as built
    let (end, link) = session_behind(
        Announcing::new(batches(), (IMAGE_LENGTH, 64)),
        gate(),
        false,
    );
    assert!(on_image_length(&end.unwrap_err()));
    assert!(!link.sent.contains(&block_read(64, 32)));
}

#[test]
fn a_gate_without_its_inputs_never_gets_wider_than_it_was() {
    use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
    // the empty-session gate wrapped so that it keeps none of its inputs: the rebuild admits only what it admits too
    let batches = vec![sends(&[ident_frame()]), sends(&[block_read(0, 32)])];
    let gate = Box::new(Wide((Driver::<TpGate>::fns().probe_gate)().unwrap())) as super::GateFn;
    let (end, link) = session_behind(Announcing::new(batches, (IMAGE_LENGTH, 64)), gate, false);
    let e = end.unwrap_err();
    assert!(
        matches!(
            e,
            DriverError::GateRefused {
                path: GatePath::Read,
                ..
            }
        ),
        "{e:?}"
    );
    assert!(link.sent.contains(&ident_frame()));
    assert!(!link.sent.contains(&block_read(0, 32)));
}

// ------------------------------------------------------------------ an uncertain enter outcome (R10.23)

/// A read-path session machine whose start sends its enter frame (the ident frame here) and reports its mode entering;
/// it takes the answer as one that fails its check and stays entering.
struct Entering {
    started: bool,
}

impl rigpack_proto::Machine for Entering {
    fn start(&mut self, now: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        self.started = true;
        vec![
            rigpack_proto::Action::Send(ident_frame()),
            rigpack_proto::Action::Wait(now + 200),
        ]
    }

    fn feed(&mut self, _: &[u8], _: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        vec![rigpack_proto::Action::Failed(rigpack_proto::Failure {
            reason: rigpack_proto::Reason::Checksum,
            step: "enter".to_string(),
            address: None,
            key: None,
        })]
    }

    fn tick(&mut self, now: rigpack_proto::Millis) -> Vec<rigpack_proto::Action> {
        self.feed(&[], now)
    }

    fn disconnected(&mut self) -> Vec<rigpack_proto::Action> {
        Vec::new()
    }

    fn mode(&self) -> rigpack_proto::Mode {
        match self.started {
            true => rigpack_proto::Mode::Entering,
            false => rigpack_proto::Mode::NotEntered,
        }
    }

    fn leave_frame(&self) -> Option<rigpack_proto::LeaveFrame> {
        use rigpack_pack_toypacket::proto::{cmd, message, mode};
        Some(rigpack_proto::LeaveFrame {
            frame: message(cmd::LEAVE, mode::NORMAL, 0, 0, &[]),
            step: "leave".to_string(),
            timeout_ms: 100,
        })
    }
}

#[test]
fn an_uncertain_enter_outcome_relocks_once_and_then_sends_one_leave_frame() {
    use rigpack_pack_toypacket::proto::{cmd, message, mode, RELOCK_SYNC, UNLOCK_SYNC};
    let (end, link) = unlocked_session(Box::new(Entering { started: false }), None);
    let end = end.unwrap();
    assert_eq!(
        end.outcome.unwrap_err().reason,
        rigpack_proto::Reason::Checksum
    );
    assert!(end.leave.is_some(), "{:?}", end.leave);
    // the unlock, the enter frame, the re-lock, then the leave frame: each once, in this order
    let leave = message(cmd::LEAVE, mode::NORMAL, 0, 0, &[]);
    assert_eq!(link.sent.len(), 4, "{:?}", link.sent);
    assert_eq!(link.sent[0].first(), Some(&UNLOCK_SYNC));
    assert_eq!(link.sent[1], ident_frame());
    assert_eq!(link.sent[2].first(), Some(&RELOCK_SYNC));
    assert_eq!(link.sent[3], leave);
    assert_eq!(link.radio.unlock_frames(), 1);
    assert_eq!(link.radio.relocks(), 1);
}
