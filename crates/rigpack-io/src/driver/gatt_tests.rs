//! The GATT entries of the driver (SPEC G3, R9, R10; ADR 0037) against the toypacket `ble_driver` transcripts, played
//! by fake GATT peers that offer what toypacket declares. Data-free: the transcripts are the made-up toy protocol.

use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{BleSettings, GatePack, GatePath, Millis, Protocol};
use serde_json::Value;

use super::rules::{gatt_settings, packet_size};
use super::{gatt, Driver};
use crate::ble::{declared_layout, GattPeerOpener, GATT_MAX_RECEIVE};
use crate::{Clock, DriverError, DriverOptions, Report, Transcript};

struct NoWait;

impl Clock for NoWait {
    fn sleep(&mut self, _ms: Millis) {}
}

fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance")
}

/// The transcript documents of a `ble_driver` scenario, in file order.
fn docs(scenario: &str) -> Vec<Value> {
    let dir = conformance().join("toypacket/ble_driver").join(scenario);
    let mut names: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| serde_json::from_slice(&fs::read(p).unwrap()).unwrap())
        .collect()
}

fn ble() -> BleSettings {
    gatt_settings(TpGate::PROTOCOL).unwrap()
}

fn peers(docs: &[Value], mtu: u16) -> GattPeerOpener {
    let transcripts = docs
        .iter()
        .map(|d| Transcript::from_json(d).unwrap())
        .collect();
    GattPeerOpener::new(transcripts, declared_layout(&ble()), mtu)
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rigpack-gatt-unit-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(live: bool, backup_dir: Option<PathBuf>) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir,
        reconnect_attempts: 3,
        reconnect_delay_ms: 10,
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    }
}

fn image(doc: &Value) -> Vec<u8> {
    fs::read(conformance().join(doc["driver"]["image"].as_str().unwrap())).unwrap()
}

/// The hex of the values written to each opened peer, joined, and whether all carried `path`.
fn written(opener: &GattPeerOpener) -> Vec<(String, Vec<GatePath>)> {
    opener
        .links()
        .iter()
        .map(|l| {
            let peer = l.borrow();
            let hex = peer
                .written()
                .iter()
                .flat_map(|f| f.bytes.iter().map(|b| format!("{b:02x}")))
                .collect();
            (hex, peer.written().iter().map(|f| f.path).collect())
        })
        .collect()
}

fn sends(doc: &Value) -> String {
    doc["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["send"].as_str())
        .collect()
}

#[test]
fn the_settings_are_the_packs_own_and_the_receive_size_is_fixed() {
    let protocol: Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
    let declared = Protocol::from_value(&protocol)
        .unwrap()
        .ble()
        .unwrap()
        .clone();
    assert_eq!(ble(), declared);
    assert_eq!(GATT_MAX_RECEIVE, 514);
    // the USB receive size of the same pack plays no part in a GATT run
    assert_ne!(packet_size(TpGate::PROTOCOL).unwrap(), GATT_MAX_RECEIVE);
    let e = gatt_settings(TcGate::PROTOCOL).unwrap_err();
    assert_eq!(e.code(), "pack");
    assert!(e.to_string().contains("ble"), "{e}");
}

#[test]
fn identify_runs_one_read_path_session_on_one_link() {
    let docs = docs("identify");
    let mut opener = peers(&docs, 23);
    let got = Driver::<TpGate>::new(DriverOptions::default())
        .identify_gatt(&mut opener, &mut NoWait)
        .unwrap();
    let want = &docs[0]["driver"]["identity"];
    assert_eq!(got.model, want["model"].as_str().unwrap());
    assert_eq!(got.firmware, want["firmware"].as_str().unwrap());
    assert_eq!(got.size as u64, want["size"].as_u64().unwrap());
    assert_eq!(opener.attempts(), 1);
    let w = written(&opener);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].0, sends(&docs[0]));
    assert!(w[0].1.iter().all(|p| *p == GatePath::Read));
}

#[test]
fn read_saves_a_backup_equal_to_the_image() {
    let docs = docs("read");
    let want = image(&docs[0]);
    let model = String::from_utf8(want[4..8].to_vec()).unwrap();
    let identity = rigpack_pack_toypacket::driver::expected_identity(&model).unwrap();
    let dir = temp("read");
    let mut opener = peers(&docs, 23);
    let got = Driver::<TpGate>::new(options(false, Some(dir.clone())))
        .read_gatt(&identity, &mut opener, &mut NoWait)
        .unwrap();
    assert_eq!(got.image, want);
    assert_eq!(fs::read(&got.backup).unwrap(), want);
    assert_eq!(written(&opener)[0].0, sends(&docs[0]));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_live_write_backs_up_writes_and_reads_back_on_new_links() {
    let docs = docs("success");
    let dir = temp("success");
    let mut opener = peers(&docs, 23);
    let report = Driver::<TpGate>::new(options(true, Some(dir.clone())))
        .write_gatt(image(&docs[0]), &mut opener, &mut NoWait)
        .unwrap();
    assert!(matches!(report, Report::Written(_)), "{report:?}");
    let w = written(&opener);
    assert_eq!(w.len(), 3);
    let paths = [GatePath::Read, GatePath::Write, GatePath::Read];
    for ((hex, used), (doc, path)) in w.iter().zip(docs.iter().zip(paths)) {
        assert_eq!(*hex, sends(doc));
        assert!(used.iter().all(|p| *p == path));
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_dry_run_and_a_missing_backup_folder_open_nothing() {
    let docs = docs("success");
    let mut opener = peers(&docs, 23);
    let dry = Driver::<TpGate>::new(options(false, None))
        .write_gatt(image(&docs[0]), &mut opener, &mut NoWait)
        .unwrap();
    assert!(matches!(dry, Report::DryRun(_)), "{dry:?}");
    let e = Driver::<TpGate>::new(options(true, None))
        .write_gatt(image(&docs[0]), &mut opener, &mut NoWait)
        .unwrap_err();
    assert_eq!(e.code(), "backup-dir-missing");
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_pack_without_ble_is_refused_before_any_open_in_every_entry() {
    let mut opener = peers(&docs("identify"), 23);
    let pack = Driver::<TcGate>::fns();
    let identity = rigpack_pack_toyclone::driver::expected_identity("TC1A").unwrap();
    let errors: [DriverError; 3] = [
        gatt::identify(&pack, &mut opener, &mut NoWait).unwrap_err(),
        gatt::read(
            &pack,
            &options(false, None),
            &identity,
            &mut opener,
            &mut NoWait,
        )
        .unwrap_err(),
        gatt::write(
            &pack,
            &options(false, None),
            false,
            Vec::new(),
            &mut opener,
            &mut NoWait,
        )
        .unwrap_err(),
    ];
    for e in errors {
        assert_eq!(e.code(), "pack", "{e}");
    }
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_peer_below_the_declared_mtu_gets_no_value_and_the_message_names_both() {
    let mut opener = peers(&docs("identify"), 22);
    let e = Driver::<TpGate>::new(DriverOptions::default())
        .identify_gatt(&mut opener, &mut NoWait)
        .unwrap_err()
        .to_string();
    assert!(e.contains("22") && e.contains("23"), "{e}");
    assert!(written(&opener).iter().all(|(hex, _)| hex.is_empty()));
}

#[test]
fn a_pack_id_that_is_not_a_key_is_refused_before_any_open() {
    let mut opener = peers(&docs("identify"), 23);
    let pack = super::PackFns {
        id: "Not A Key",
        ..Driver::<TpGate>::fns()
    };
    let e = gatt::identify(&pack, &mut opener, &mut NoWait).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(e.to_string().contains("Not A Key"), "{e}");
    assert_eq!(opener.attempts(), 0);
}

// ------------------------------------------------------------------ the GATT step cores (SPEC R10)

mod cores {
    use std::cell::Cell;
    use std::path::Path;
    use std::rc::Rc;

    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_pack_toypacket::fake_radio::{FakeRadio as PacketRadio, Who};
    use rigpack_pack_toypacket::{TpBleGate, TpGate};
    use rigpack_proto::{DriverPack, GatePack, Identity, ReadMode};
    use serde_json::json;

    use super::super::session::{pump_interruptible, PacketLines};
    use super::super::step::{self, Core, Event, Output, Step};
    use super::temp;
    use crate::ble::GATT_MAX_RECEIVE;
    use crate::tests::bench::PacketBench;
    use crate::{DriverOptions, Interrupt, SentFrame};

    /// A made-up TP-1 image of the plan's size, with the settings label `label`.
    fn image(label: &str) -> Vec<u8> {
        let doc = json!({
            "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": "1.01"},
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
            "settings": {"pin": 7316, "volume": 11, "language": "de", "label": label},
        });
        rigpack_pack_toypacket::image::encode(&rigpack_pack_toypacket::tp_codec(), &doc).unwrap()
    }

    fn held() -> Vec<u8> {
        image("Base")
    }

    fn edited() -> Vec<u8> {
        image("Edit")
    }

    fn tp1a() -> Identity {
        TpGate::identity(&held()).unwrap()
    }

    fn live(dir: &Path) -> DriverOptions {
        DriverOptions {
            live: true,
            backup_dir: Some(dir.to_path_buf()),
            ..DriverOptions::default()
        }
    }

    /// An interrupt handle raised from the `from`-th question on (from 1); `0` is never raised.
    struct From {
        from: usize,
        asked: Rc<Cell<usize>>,
    }

    impl Interrupt for From {
        fn interrupted(&mut self) -> bool {
            self.asked.set(self.asked.get() + 1);
            self.from > 0 && self.asked.get() >= self.from
        }
    }

    /// What a run did on the bench: its result's code (or `ok`), the frames that reached the radio, the receive sizes
    /// of the receives, and the radio's image afterwards.
    #[derive(Debug, PartialEq)]
    struct Run {
        end: String,
        frames: Vec<SentFrame>,
        sizes: Vec<usize>,
        image: Vec<u8>,
    }

    fn run<T>(core: Core<'_, T>, from: usize) -> Run {
        let bench = PacketBench::new(PacketRadio::new(held(), Who::Normal));
        let mut opener = bench.clone();
        let mut interrupt = From {
            from,
            asked: Rc::default(),
        };
        let result = pump_interruptible(
            core,
            &mut PacketLines(&mut opener),
            &mut bench.clock(),
            &mut interrupt,
        );
        let end = match result {
            Ok(_) => "ok".to_string(),
            Err(e) => e.code().to_string(),
        };
        let sizes = bench.recvs.borrow().iter().map(|(_, n)| *n).collect();
        let image = bench.radio.borrow().image().to_vec();
        Run {
            end,
            frames: bench.frames(),
            sizes,
            image,
        }
    }

    /// The receive size of the first open step of `core`, answering a folder step as usable.
    fn first_open<T>(mut core: Core<'_, T>) -> Option<usize> {
        let mut output = core.start();
        loop {
            match output {
                Output::Step(Step::Folder(_)) => output = core.step(Event::Folder { usable: true }),
                Output::Step(Step::Open { receive }) => return receive,
                Output::Step(s) => panic!("no open step: {s:?}"),
                Output::End(r) => panic!("ended before an open: {:?}", r.err()),
            }
        }
    }

    /// The code of a core's end, which must come before any step.
    fn ends_at_once<T>(mut core: Core<'_, T>) -> String {
        match core.start() {
            Output::End(Err(e)) => e.code().to_string(),
            Output::End(Ok(_)) => "ok".to_string(),
            Output::Step(s) => panic!("a step came first: {s:?}"),
        }
    }

    fn usb_size() -> usize {
        super::super::rules::packet_size(TpGate::PROTOCOL).unwrap()
    }

    #[test]
    fn the_first_open_of_each_gatt_core_takes_the_fixed_receive_size() {
        let dir = temp("cores-open");
        let o = live(&dir);
        let plan = ReadMode::Plan;
        let opens = [
            first_open(step::identify_gatt::<TpBleGate>()),
            first_open(step::identify_gatt_interruptible::<TpBleGate>()),
            first_open(step::read_gatt_with::<TpBleGate>(&o, &tp1a(), plan)),
            first_open(step::read_gatt_with_interruptible::<TpBleGate>(
                &o,
                &tp1a(),
                plan,
            )),
            first_open(step::write_gatt_variant::<TpBleGate>(&o, false, edited())),
            first_open(step::write_gatt_variant_interruptible::<TpBleGate>(
                &o,
                false,
                edited(),
            )),
            // a pack with usb too: still the GATT size, not its USB size
            first_open(step::identify_gatt::<TpGate>()),
        ];
        assert_eq!(GATT_MAX_RECEIVE, 514);
        assert!(opens.iter().all(|n| *n == Some(514)), "{opens:?}");
        assert_ne!(usb_size(), 514);
        // the packet cores of the variant have no USB settings to take a size from
        let e = ends_at_once(step::identify_packets::<TpBleGate>());
        assert_eq!(e, "pack");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_pack_without_ble_ends_each_gatt_core_with_pack_before_any_step() {
        let o = live(Path::new("/nowhere"));
        let id = TcGate::identity(&crate::tests::bench::held()).unwrap();
        let plan = ReadMode::Plan;
        let image = crate::tests::bench::held;
        let codes = [
            ends_at_once(step::identify_gatt::<TcGate>()),
            ends_at_once(step::identify_gatt_interruptible::<TcGate>()),
            ends_at_once(step::read_gatt_with::<TcGate>(&o, &id, plan)),
            ends_at_once(step::read_gatt_with_interruptible::<TcGate>(&o, &id, plan)),
            ends_at_once(step::write_gatt_variant::<TcGate>(&o, false, image())),
            ends_at_once(step::write_gatt_variant_interruptible::<TcGate>(
                &o,
                false,
                image(),
            )),
        ];
        assert!(codes.iter().all(|c| c == "pack"), "{codes:?}");
    }

    #[test]
    fn a_pack_id_that_is_not_a_key_ends_a_gatt_core_with_pack_before_any_step() {
        let pack = super::super::PackFns {
            id: "Not A Key",
            ..super::super::Driver::<TpBleGate>::fns()
        };
        assert_eq!(ends_at_once(step::gatt_identify(pack)), "pack");
    }

    /// The runs of a packet core and the GATT cores of toypacket and its variant: the same frames on the same paths
    /// and the same end; the packet core receives at the USB size, the GATT cores at 514.
    fn same_frames(runs: [Run; 3]) {
        let [packet, gatt, variant] = runs;
        assert!(!packet.frames.is_empty());
        assert!(packet.sizes.iter().all(|n| *n == usb_size()));
        for other in [&gatt, &variant] {
            assert_eq!(other.end, packet.end);
            assert_eq!(other.frames, packet.frames);
            assert_eq!(other.image, packet.image);
            assert_eq!(other.sizes.len(), packet.sizes.len());
            assert!(other.sizes.iter().all(|n| *n == 514), "{:?}", other.sizes);
        }
    }

    #[test]
    fn a_gatt_core_sends_the_frames_of_the_packet_core_on_the_same_paths() {
        same_frames([
            run(step::identify_packets::<TpGate>(), 0),
            run(step::identify_gatt::<TpGate>(), 0),
            run(step::identify_gatt::<TpBleGate>(), 0),
        ]);
        let dir = temp("cores-read");
        let o = live(&dir);
        let plan = ReadMode::Plan;
        same_frames([
            run(step::read_packets_with::<TpGate>(&o, &tp1a(), plan), 0),
            run(step::read_gatt_with::<TpGate>(&o, &tp1a(), plan), 0),
            run(step::read_gatt_with::<TpBleGate>(&o, &tp1a(), plan), 0),
        ]);
        let runs = [
            run(
                step::write_packets_variant::<TpGate>(&o, false, edited()),
                0,
            ),
            run(step::write_gatt_variant::<TpGate>(&o, false, edited()), 0),
            run(
                step::write_gatt_variant::<TpBleGate>(&o, false, edited()),
                0,
            ),
        ];
        assert_eq!(runs[0].end, "ok");
        assert_eq!(runs[0].image, edited());
        assert!(runs[0]
            .frames
            .iter()
            .any(|f| f.path == rigpack_proto::GatePath::Write));
        same_frames(runs);
        // a dry run opens nothing
        let dry = run(
            step::write_gatt_variant::<TpBleGate>(&DriverOptions::default(), false, edited()),
            0,
        );
        assert_eq!(dry.end, "ok");
        assert!(dry.frames.is_empty() && dry.sizes.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_interrupted_answer_ends_a_gatt_core_as_it_ends_the_packet_core() {
        let dir = temp("cores-interrupt");
        let o = live(&dir);
        let plan = ReadMode::Plan;
        // raised at the first question, and later ones (past the last point of a short run, nothing interrupts)
        for from in [1, 2, 5] {
            same_frames([
                run(step::identify_packets_interruptible::<TpGate>(), from),
                run(step::identify_gatt_interruptible::<TpGate>(), from),
                run(step::identify_gatt_interruptible::<TpBleGate>(), from),
            ]);
            let reads = [
                run(
                    step::read_packets_with_interruptible::<TpGate>(&o, &tp1a(), plan),
                    from,
                ),
                run(
                    step::read_gatt_with_interruptible::<TpGate>(&o, &tp1a(), plan),
                    from,
                ),
                run(
                    step::read_gatt_with_interruptible::<TpBleGate>(&o, &tp1a(), plan),
                    from,
                ),
            ];
            if from == 1 {
                assert_eq!(reads[0].end, "interrupted");
            }
            same_frames(reads);
            let writes = [
                run(
                    step::write_packets_variant_interruptible::<TpGate>(&o, false, edited()),
                    from,
                ),
                run(
                    step::write_gatt_variant_interruptible::<TpGate>(&o, false, edited()),
                    from,
                ),
                run(
                    step::write_gatt_variant_interruptible::<TpBleGate>(&o, false, edited()),
                    from,
                ),
            ];
            if from == 1 {
                assert_eq!(writes[0].end, "interrupted");
            }
            same_frames(writes);
        }
        // the plain GATT core reads a raised handle as noted
        let plain = run(step::identify_gatt::<TpBleGate>(), 1);
        assert_eq!(plain.end, "ok");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_refusal_of_the_read_keeps_its_code_in_the_gatt_core() {
        // a model the pack does not know is the read's own rule, at the same point
        let mut other = tp1a();
        other.model = "TP9Z".to_string();
        let o = live(Path::new("/nowhere/at/all"));
        let plan = ReadMode::Plan;
        let a = run(step::read_packets_with::<TpGate>(&o, &other, plan), 0);
        let b = run(step::read_gatt_with::<TpBleGate>(&o, &other, plan), 0);
        assert_eq!(a.end, b.end);
        assert_ne!(a.end, "ok");
        assert_eq!(a.frames, b.frames);
    }
}
