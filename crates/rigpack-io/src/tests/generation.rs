//! The driver and the protocol generations of toyclone (schema 0.3.11, capability P29): the machines and the gate of
//! the generation of the identity, and the refusal of a firmware below the declared minimum (`firmware-below-minimum`,
//! exit code 4) at its earliest point and before any write-path frame.

use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{END_G2, IDENT_G2};
use rigpack_proto::{DriverPack, GatePath, Identity};
use serde_json::json;

use super::bench::{image, Bench, SIZE_A};
use crate::{Driver, DriverError, DriverOptions, Report};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rigpack-generation-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn live(d: &Path) -> DriverOptions {
    DriverOptions {
        live: true,
        backup_dir: Some(d.to_path_buf()),
        reconnect_attempts: 5,
        reconnect_delay_ms: 250,
        all_blocks: true,
        allow_unverified: false,
        clone: false,
        allow_secret_change: false,
        operator_values: Default::default(),
        expected_plan: None,
        sources: None,
    }
}

fn id(firmware: &str) -> Identity {
    Identity {
        model: "TC1A".into(),
        firmware: firmware.into(),
        size: SIZE_A,
    }
}

fn refused(r: Result<impl std::fmt::Debug, DriverError>, firmware: &str) {
    match r {
        Err(DriverError::FirmwareBelowMinimum {
            firmware: f,
            minimum,
        }) => {
            assert_eq!((f.as_str(), minimum.as_str()), (firmware, "0.90"));
        }
        other => panic!("expected firmware-below-minimum, got {other:?}"),
    }
}

fn untouched(b: &Bench) {
    assert!(b.events.borrow().is_empty(), "{:?}", b.events.borrow());
}

fn edited(base: &[u8]) -> Vec<u8> {
    let mut v = base.to_vec();
    v[200] = 0x5a;
    v
}

#[test]
fn the_pack_tells_its_minimum_and_the_code_exits_with_4() {
    assert_eq!(TcGate::minimum_firmware().as_deref(), Some("0.90"));
    let e = DriverError::FirmwareBelowMinimum {
        firmware: "0.50".into(),
        minimum: "0.90".into(),
    };
    assert_eq!(e.code(), "firmware-below-minimum");
    assert_eq!(crate::report::exit_of_code(e.code()), 4);
}

#[test]
fn a_firmware_below_the_minimum_is_refused_at_each_point_before_any_write_path_frame() {
    let d = dir("below");
    let low = || image("TC1A", "0.50", SIZE_A);
    // an identify whose answer names it: one read-path frame, nothing written
    let b = Bench::new(FakeRadio::new(low()).as_generation_2());
    let r =
        Driver::<TcGate>::new(DriverOptions::default()).identify(&mut b.clone(), &mut b.clock());
    refused(r, "0.50");
    assert_eq!(b.write_frames(), 0);
    assert_eq!(b.sent().len(), 1);
    // a read or a live get whose given identity names it: no line is opened
    let b = Bench::new(FakeRadio::new(low()));
    let driver = Driver::<TcGate>::new(live(&d));
    refused(
        driver.read(&id("0.50"), &mut b.clone(), &mut b.clock()),
        "0.50",
    );
    refused(
        driver.live_get(&id("0.50"), &["volume"], &mut b.clone(), &mut b.clock()),
        "0.50",
    );
    // a live set whose given identity names it, and a write whose image names it: likewise
    refused(
        driver.live_set(
            &id("0.50"),
            &[("volume", json!(3))],
            &mut b.clone(),
            &mut b.clock(),
        ),
        "0.50",
    );
    refused(
        driver.write(edited(&low()), &mut b.clone(), &mut b.clock()),
        "0.50",
    );
    untouched(&b);
    // a write whose image firmware is not known while the pack declares a minimum
    let unknown = edited(&image("TC1A", "", SIZE_A));
    refused(
        driver.write(unknown, &mut b.clone(), &mut b.clock()),
        "unknown",
    );
    untouched(&b);
    // a write whose backup identity names it: after the backup read, before any write-path frame
    let b = Bench::new(FakeRadio::new(low()));
    let r = driver.write(
        edited(&image("TC1A", "1.01", SIZE_A)),
        &mut b.clone(),
        &mut b.clock(),
    );
    refused(r, "0.50");
    assert_eq!(b.write_frames(), 0);
    assert!(!b.sent().is_empty() && b.sent().iter().all(|f| f.path == GatePath::Read));
    assert_eq!(b.opens().len(), 1);
    // a live set whose backup identity names it ends the same way
    let b = Bench::new(FakeRadio::new(low()));
    let r = driver.live_set(
        &id("1.01"),
        &[("volume", json!(3))],
        &mut b.clone(),
        &mut b.clock(),
    );
    refused(r, "0.50");
    assert_eq!(b.write_frames(), 0);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_firmware_mismatch_above_the_minimum_stays_a_firmware_mismatch() {
    let d = dir("mismatch");
    let b = Bench::new(FakeRadio::new(image("TC1A", "1.00", SIZE_A)));
    let r = Driver::<TcGate>::new(live(&d)).write(
        edited(&image("TC1A", "1.01", SIZE_A)),
        &mut b.clone(),
        &mut b.clock(),
    );
    assert!(
        matches!(r, Err(DriverError::FirmwareMismatch { .. })),
        "{r:?}"
    );
    assert_eq!(b.write_frames(), 0);
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_read_of_each_generation_sends_only_the_frames_of_its_generation() {
    let d = dir("read");
    let driver = Driver::<TcGate>::new(live(&d));
    let b = Bench::new(FakeRadio::new(image("TC1A", "1.01", SIZE_A)));
    driver
        .read(&id("1.01"), &mut b.clone(), &mut b.clock())
        .unwrap();
    let sent = b.sent();
    assert_eq!(sent[0].bytes, b"TC?\r\n");
    assert!(sent
        .iter()
        .all(|f| f.bytes != IDENT_G2 && f.path == GatePath::Read));
    let b = Bench::new(FakeRadio::new(image("TC1A", "2.10", SIZE_A)).as_generation_2());
    let read = driver
        .read(&id("2.10"), &mut b.clone(), &mut b.clock())
        .unwrap();
    assert_eq!(read.identity.firmware, "2.10");
    let sent = b.sent();
    assert_eq!(sent[0].bytes, IDENT_G2);
    assert_eq!(sent[0].entry, "rd_ident_g2");
    assert!(sent
        .iter()
        .all(|f| f.bytes != b"TC?\r\n" && f.path == GatePath::Read));
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_write_of_generation_2_runs_on_the_gate_and_the_end_frame_of_its_generation() {
    let d = dir("write");
    let held = image("TC1A", "2.10", SIZE_A);
    let b = Bench::new(FakeRadio::new(held.clone()).as_generation_2());
    let r = Driver::<TcGate>::new(live(&d)).write(edited(&held), &mut b.clone(), &mut b.clock());
    assert!(matches!(r, Ok(Report::Written(_))), "{r:?}");
    let sent = b.sent();
    let ends: Vec<_> = sent
        .iter()
        .filter(|f| f.path == GatePath::Write && f.bytes == END_G2)
        .collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0].entry, "wr_end_g2");
    assert!(!sent.iter().any(|f| f.bytes == b"TCEND\r\n"));
    // every write-set entry that admitted a frame is one of the generation (the backup read keeps to read entries)
    let writes: Vec<_> = sent.iter().filter(|f| f.entry.starts_with("wr_")).collect();
    assert!(!writes.is_empty() && writes.iter().all(|f| f.entry.ends_with("_g2")));
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn an_identify_of_generation_2_and_of_a_variant_tells_the_identity() {
    let b = Bench::new(FakeRadio::new(image("TC1A", "2.10", SIZE_A)).as_generation_2());
    let got = Driver::<TcGate>::new(DriverOptions::default())
        .identify(&mut b.clone(), &mut b.clock())
        .unwrap();
    assert_eq!(got, id("2.10"));
    let b = Bench::new(
        FakeRadio::new(image("TC1B", "2.10", 3334))
            .as_generation_2()
            .with_variant_reply(rigpack_pack_toyclone::proto::VARIANT_ERROR),
    );
    let got = Driver::<TcGate>::new(DriverOptions::default())
        .identify(&mut b.clone(), &mut b.clock())
        .unwrap();
    assert_eq!(
        (got.model.as_str(), got.firmware.as_str()),
        ("TC1C", "2.10")
    );
    assert_eq!(b.sent().len(), 2);
    assert!(b.sent().iter().all(|f| f.path == GatePath::Read));
}
