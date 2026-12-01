//! The stored payload and plan of a live write (SPEC G3, R10; ADR 0033 WP19, capability P49), against the toyclone
//! fake radio: the session core driven by hand for the order and the store answers, the bench and a temporary folder
//! for the files on disk.

use std::fs;
use std::path::{Path, PathBuf};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use serde_json::Value;

use super::restore_tests::{backup_c, bench, declared_pack, done_of, items};
use super::step::{self, Event, Output, Step, StoreFailure};
use super::step_tests::{live, Hand};
use super::{restore, Report, StoredPayload};
use crate::tests::bench::{edited, held, Bench};
use crate::{Driver, DriverError, DriverOptions};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-payload-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

fn write(b: &Bench, options: DriverOptions, image: Vec<u8>) -> Result<Report, DriverError> {
    let mut opener = b.clone();
    Driver::<TcGate>::new(options).write(image, &mut opener, &mut b.clock())
}

fn stored_of(r: &Report) -> &StoredPayload {
    match r {
        Report::Written(w) => &w.stored_payload,
        Report::Unchanged(u) => &u.stored_payload,
        other => panic!("{other:?}"),
    }
}

fn plan_of(s: &StoredPayload) -> Value {
    serde_json::from_slice(&fs::read(&s.plan).unwrap()).unwrap()
}

/// The files of `s` hold what the record says.
fn check_files(s: &StoredPayload, payload: &[u8]) {
    let on_disk = fs::read(&s.payload).unwrap();
    assert_eq!(on_disk, payload);
    assert_eq!(
        (s.sha256.as_str(), s.size),
        (sha256_hex(payload).as_str(), payload.len())
    );
    assert_eq!(s.plan_sha256, sha256_hex(&fs::read(&s.plan).unwrap()));
    let plan = plan_of(s);
    assert_eq!(plan["payload"]["sha256"], s.sha256.as_str());
    assert_eq!(plan["payload"]["size"], payload.len());
    let file = s.payload.file_name().unwrap().to_str().unwrap();
    assert_eq!(plan["payload"]["file"], file);
    assert_eq!(file, format!("toyclone-payload-{}.bin", s.sha256));
    assert_eq!(
        s.plan.file_name().unwrap().to_str().unwrap(),
        format!("toyclone-plan-{}.json", s.plan_sha256)
    );
}

#[test]
fn the_payload_and_the_plan_are_stored_after_the_backup_and_before_any_write_frame() {
    let dir = PathBuf::from("/f");
    let mut h = Hand::new();
    let mut core = step::write::<TcGate>(&live(&dir), edited());
    let r = h.drive(&mut core).unwrap();
    let Report::Written(w) = &r else {
        panic!("{r:?}")
    };
    // the backup image and sidecar, then the payload and the plan, then the next line and the first write frame
    let stores: Vec<usize> = (0..h.log.len())
        .filter(|&i| h.log[i].starts_with("store "))
        .collect();
    let labels: Vec<&str> = stores.iter().map(|&i| h.log[i].as_str()).collect();
    assert_eq!(
        labels,
        ["store img", "store json", "store bin", "store json"]
    );
    let after = |label: &str| h.log.iter().position(|l| l.starts_with(label)).unwrap();
    assert!(stores[3] < after("send write"));
    let opens: Vec<usize> = (0..h.log.len()).filter(|&i| h.log[i] == "open").collect();
    assert!(opens[0] < stores[0] && stores[3] < opens[1], "{:?}", h.log);
    // the stored payload is the image the write session sent: the radio's memory after the write
    let (payload, plan) = (&h.stored[2], &h.stored[3]);
    assert_eq!(payload.0, w.stored_payload.payload);
    assert_eq!(plan.0, w.stored_payload.plan);
    assert_eq!(payload.1, h.radio.image());
    assert_eq!(payload.1, edited());
    assert_eq!(w.stored_payload.sha256, sha256_hex(&payload.1));
    assert_eq!(w.stored_payload.plan_sha256, sha256_hex(&plan.1));
    assert!(payload.0.starts_with(&dir) && plan.0.starts_with(&dir));
    let doc: Value = serde_json::from_slice(&plan.1).unwrap();
    assert_eq!(doc["backup_sha256"], w.sha256.as_str());
    assert_eq!(doc["pack"], "toyclone");
    assert_eq!(doc["identity"]["model"], "TC1A");
    assert_eq!(doc["blocks"].as_array().unwrap().len(), w.blocks_written);
    assert_eq!(doc["all_blocks"], false);
    // no name of the payload store equals a backup name
    let all: Vec<&PathBuf> = h.stored.iter().map(|(p, _)| p).collect();
    for (i, a) in all.iter().enumerate() {
        assert!(all[i + 1..].iter().all(|b| b != a), "{all:?}");
    }
}

#[test]
fn an_equal_existing_payload_is_kept_and_a_different_one_is_never_overwritten() {
    let dir = temp("equal");
    let first = write(&Bench::new(FakeRadio::new(held())), live(&dir), edited()).unwrap();
    let s = stored_of(&first).clone();
    check_files(&s, &edited());
    let kept: Vec<(String, Vec<u8>)> = names(&dir)
        .into_iter()
        .map(|n| (n.clone(), fs::read(dir.join(n)).unwrap()))
        .collect();
    assert_eq!(kept.len(), 4);
    // the same run again into the same folder: every file is kept as it was, and the record is the same
    let again = write(&Bench::new(FakeRadio::new(held())), live(&dir), edited()).unwrap();
    assert_eq!(stored_of(&again), &s);
    for (n, bytes) in &kept {
        assert_eq!(&fs::read(dir.join(n)).unwrap(), bytes, "{n}");
    }
    assert_eq!(names(&dir).len(), 4);
    // a different file under the payload's or the plan's name: refused, left as it was, no write-path frame
    for target in [&s.payload, &s.plan] {
        let other = temp("different");
        let planted = other.join(target.file_name().unwrap());
        fs::write(&planted, b"other").unwrap();
        let b = Bench::new(FakeRadio::new(held()));
        let e = write(&b, live(&other), edited()).unwrap_err();
        assert!(
            matches!(&e, DriverError::PayloadExistsDifferent { path } if *path == planted),
            "{e:?}"
        );
        assert_eq!(e.code(), "payload-exists-different");
        assert_eq!(fs::read(&planted).unwrap(), b"other");
        assert_eq!(b.write_frames(), 0);
        assert_eq!(b.opens().len(), 1, "only the backup line");
        assert_eq!(b.radio.borrow().image(), held().as_slice());
        fs::remove_dir_all(&other).unwrap();
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_store_failure_ends_the_run_with_payload_io_before_any_write_frame() {
    let options = live(Path::new("/f"));
    for nth in [2, 3] {
        // a store failure names its file; an event that does not answer the store is `io`
        for (code, answer) in [
            (
                "payload-io",
                Event::StoreFailed(StoreFailure::Io(std::io::Error::other("full"))),
            ),
            (
                "payload-exists-different",
                Event::StoreFailed(StoreFailure::Different),
            ),
            ("io", Event::Slept),
        ] {
            let mut h = Hand::new();
            let mut core = step::write::<TcGate>(&options, edited());
            let mut output = core.start();
            let mut seen = 0;
            let mut answer = Some(answer);
            let e = loop {
                match output {
                    Output::Step(Step::Store { path, .. }) if seen == nth => {
                        h.log.push(format!("refused {}", path.display()));
                        output = core.step(answer.take().unwrap());
                    }
                    Output::Step(step) => {
                        seen += usize::from(matches!(step, Step::Store { .. }));
                        output = core.step(h.answer(step));
                    }
                    Output::End(end) => break end.unwrap_err(),
                }
            };
            assert_eq!(e.code(), code, "{e}");
            let named = match nth {
                2 => "toyclone-payload-",
                _ => "toyclone-plan-",
            };
            match &e {
                DriverError::PayloadIo { path, .. }
                | DriverError::PayloadExistsDifferent { path } => {
                    assert!(path.to_str().unwrap().contains(named), "{path:?}");
                    assert!(e.to_string().contains(path.to_str().unwrap()));
                }
                other => assert!(matches!(other, DriverError::Io(_)), "{other:?}"),
            }
            assert!(h.log.last().unwrap().starts_with("refused "), "{:?}", h.log);
            assert!(!h.log.iter().any(|l| l.starts_with("send write")));
            assert_eq!(h.log.iter().filter(|l| *l == "open").count(), 1);
        }
    }
}

#[test]
fn a_dry_run_stores_nothing() {
    let dir = temp("dry");
    let b = Bench::new(FakeRadio::new(held()));
    let options = DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    };
    assert!(matches!(
        write(&b, options.clone(), edited()),
        Ok(Report::DryRun(_))
    ));
    assert!(b.opens().is_empty());
    let mut flag = b.radio.borrow().interrupt_flag();
    let r = restore::run(
        &declared_pack(),
        &options,
        false,
        &backup_c(),
        &items(),
        &mut b.clone(),
        &mut b.clock(),
        &mut flag,
    );
    assert!(r.is_ok(), "{r:?}");
    assert!(names(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_unchanged_stop_names_the_stored_files() {
    let dir = temp("unchanged");
    let b = Bench::new(FakeRadio::new(held()));
    let r = write(&b, live(&dir), held()).unwrap();
    let Report::Unchanged(u) = &r else {
        panic!("{r:?}")
    };
    check_files(&u.stored_payload, &held());
    let plan = plan_of(&u.stored_payload);
    assert_eq!(plan["blocks"], serde_json::json!([]));
    assert_eq!(plan["backup_sha256"], u.sha256.as_str());
    assert_eq!(names(&dir).len(), 4);
    assert_eq!(b.write_frames(), 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_restore_write_step_stores_its_payload_and_plan() {
    let dir = temp("restore");
    let b = bench(|r| r);
    let options = live(&dir);
    let mut flag = b.radio.borrow().interrupt_flag();
    let r = restore::run(
        &declared_pack(),
        &options,
        false,
        &backup_c(),
        &items(),
        &mut b.clone(),
        &mut b.clock(),
        &mut flag,
    )
    .unwrap();
    let d = done_of(r);
    let Report::Written(w) = &d.write else {
        panic!("{:?}", d.write)
    };
    check_files(&w.stored_payload, &backup_c());
    let plan = plan_of(&w.stored_payload);
    assert_eq!(plan["blocks"].as_array().unwrap().len(), w.blocks_written);
    assert_eq!(plan["secret_guard"]["checked"], false);
    assert!(names(&dir)
        .iter()
        .any(|n| n.starts_with("toyclone-payload-")));
    fs::remove_dir_all(&dir).unwrap();
}
