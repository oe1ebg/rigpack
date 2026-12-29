//! Unit tier of the radio part of the binding's plain-data core (data-free, native). Backup folders are built at run
//! time from the platform's temp directory, or are relative placeholders.

use std::path::PathBuf;
use std::sync::OnceLock;

use rigpack_codec::{Kit, Pack};
use rigpack_io::{Control, DriverError, IoError};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::gate::TpGate;
use rigpack_pack_toypacket::{TpBleGate, TOYPACKET, TOYPACKET_BLE};
use rigpack_proto::{GatePack, Parity, TransportSettings};
use serde_json::{json, Value};

use super::*;

static RADIOS: [RadioEntry; 2] = [
    RadioEntry::of::<TcGate>(rigpack_pack_toyclone::driver::expected_identity),
    RadioEntry::of::<TpGate>(rigpack_pack_toypacket::driver::expected_identity),
];
static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);
static ONE: [RadioEntry; 1] = [RadioEntry::of::<TcGate>(
    rigpack_pack_toyclone::driver::expected_identity,
)];

fn base() -> PathBuf {
    std::env::temp_dir()
}

fn registered() -> OnceLock<Registry> {
    let cell = OnceLock::new();
    register_in(&cell, "unit-product", &RADIOS).unwrap();
    cell
}

fn kind(v: &Value) -> &str {
    v["kind"].as_str().unwrap()
}

#[test]
fn registration_is_once_and_idempotent() {
    let cell = OnceLock::new();
    assert!(radios_in(&cell, &KIT).is_err());
    register_in(&cell, "unit-product", &RADIOS).unwrap();
    register_in(&cell, "unit-product", &RADIOS).unwrap();
    assert!(register_in(&cell, "other-product", &RADIOS).is_err());
    assert!(register_in(&cell, "unit-product", &ONE).is_err());
    let r = radios_in(&cell, &KIT).unwrap();
    assert_eq!(r["product"], "unit-product");
    assert_eq!(r["radios"].as_array().unwrap().len(), 2);
}

#[test]
fn entries_carry_the_pack_id_and_the_link_of_the_protocol() {
    let r = radios_in(&registered(), &KIT).unwrap();
    let list = r["radios"].as_array().unwrap();
    assert_eq!(list[0]["id"], RADIOS[0].id());
    assert_eq!(list[0]["id"], TcGate::ID);
    assert_eq!(list[1]["id"], TpGate::ID);
    assert_eq!(list[0]["link"]["kind"], "stream");
    assert!(list[0]["link"]["serial"]["rate"].as_u64().unwrap() > 0);
    assert!(list[0]["link"]["serial"]["parity"].is_string());
    assert_eq!(list[1]["link"]["kind"], "packet");
    let usb = &list[1]["link"]["usb"];
    assert!(usb["match"]["vendorId"].is_u64());
    assert!(usb["endpointIn"].is_u64());
    assert!(usb["resetOnStart"].is_boolean());
}

#[test]
fn a_packet_link_carries_the_ble_declaration_of_its_pack() {
    let r = radios_in(&registered(), &KIT).unwrap();
    let list = r["radios"].as_array().unwrap();
    assert!(list[0]["link"].get("ble").is_none());
    let declared: Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
    let declared = rigpack_proto::Protocol::from_value(&declared).unwrap();
    let ble = declared.ble().unwrap();
    assert_eq!(
        list[1]["link"]["ble"],
        json!({
            "service": ble.service,
            "writeCharacteristic": ble.write_characteristic,
            "replyCharacteristic": ble.reply_characteristic,
            "writeKind": "withoutResponse",
            "replyKind": "notify",
            "minMtu": ble.min_mtu,
        })
    );
    assert_eq!(list[1]["link"]["kind"], "packet");
    assert!(list[1]["link"]["usb"]["match"]["productId"].is_u64());
}

#[test]
fn the_default_folder_comes_from_the_shared_resolver() {
    let cell = registered();
    // synthetic values of the simulated platform, compared as strings
    let home = "/srv/unit-user";
    let got = default_backup_dir_in(&cell, "linux", Some(home), None, None).unwrap();
    assert_eq!(got, "/srv/unit-user/.local/share/unit-product/backups");
    let xdg = "/srv/xdg-a";
    let got = default_backup_dir_in(&cell, "linux", Some(home), Some(xdg), None).unwrap();
    assert_eq!(got, "/srv/xdg-a/unit-product/backups");
    let got = default_backup_dir_in(&cell, "darwin", Some(home), None, None).unwrap();
    assert_eq!(
        got,
        "/srv/unit-user/Library/Application Support/unit-product/backups"
    );
    let drive = format!("{}:\\unit\\roaming", 'C');
    let got = default_backup_dir_in(&cell, "win32", None, None, Some(&drive)).unwrap();
    assert_eq!(got, format!("{drive}\\unit-product\\backups"));
    // a Windows platform name judges the value as a Windows path, whatever the host is
    let unc = format!("{0}{0}host{0}share", '\\');
    let got = default_backup_dir_in(&cell, "win32", None, None, Some(&unc)).unwrap();
    assert_eq!(got, format!("{unc}\\unit-product\\backups"));
    assert!(default_backup_dir_in(&cell, "linux", None, None, None).is_err());
    assert!(default_backup_dir_in(&OnceLock::new(), "linux", Some(home), None, None).is_err());
}

#[test]
fn an_unknown_radio_or_model_is_a_request_error() {
    let cell = registered();
    assert!(RadioSession::identify_in(&cell, "no-such-radio").is_err());
    assert!(RadioSession::read_in(&cell, "no-such-radio", "m", None).is_err());
    assert!(RadioSession::read_in(&cell, TcGate::ID, "no-such-model", None).is_err());
    assert!(RadioSession::identify_in(&OnceLock::new(), TcGate::ID).is_err());
}

#[test]
fn an_identify_starts_with_a_plain_step() {
    let cell = registered();
    for id in [TcGate::ID, TpGate::ID] {
        let mut s = RadioSession::identify_in(&cell, id).unwrap();
        let first = s.start();
        assert!(first.value.is_object());
        assert!(STEP_KINDS.contains(&kind(&first.value)), "{}", first.value);
    }
}

#[test]
fn a_read_without_a_folder_ends_with_a_core_error() {
    let cell = registered();
    let mut s = RadioSession::read_in(&cell, TcGate::ID, "TC1A", None).unwrap();
    let first = s.start();
    assert_eq!(kind(&first.value), "end");
    assert_eq!(first.value["ok"], false);
    assert_eq!(first.value["error"]["code"], "backup-dir-missing");
}

#[test]
fn a_read_with_a_folder_asks_for_it_first() {
    let cell = registered();
    let dir = base().join("neutral-backups");
    let mut s = RadioSession::read_in(&cell, TcGate::ID, "TC1A", dir.to_str()).unwrap();
    let first = s.start();
    assert_eq!(kind(&first.value), "folder");
    assert_eq!(first.value["path"], dir.display().to_string());
    // an unusable folder ends the session before any open
    let end = s
        .step(&json!({"kind": "folder", "usable": false}), None)
        .unwrap();
    assert_eq!(end.value["ok"], false);
    assert_eq!(end.value["error"]["code"], "backup-dir-missing");
}

#[test]
fn an_empty_folder_name_is_no_folder() {
    let cell = registered();
    let mut s = RadioSession::read_in(&cell, TcGate::ID, "TC1A", Some("")).unwrap();
    assert_eq!(s.start().value["error"]["code"], "backup-dir-missing");
}

#[test]
fn a_wrong_event_ends_with_io_and_the_session_stays_ended() {
    let cell = registered();
    let mut s = RadioSession::identify_in(&cell, TcGate::ID).unwrap();
    let first = s.start();
    assert_ne!(kind(&first.value), "end");
    let end = s.step(&json!({"kind": "applied"}), None).unwrap();
    assert_eq!(kind(&end.value), "end");
    assert_eq!(end.value["ok"], false);
    assert_eq!(end.value["error"]["code"], "io");
    // after the end, a further step returns an end with an error
    let again = s.step(&json!({"kind": "opened"}), None).unwrap();
    assert_eq!(again.value["ok"], false);
    assert_eq!(again.value["error"]["code"], "io");
    assert_eq!(s.start().value["ok"], false);
}

#[test]
fn a_malformed_event_is_a_request_error() {
    let cell = registered();
    let mut s = RadioSession::identify_in(&cell, TcGate::ID).unwrap();
    s.start();
    assert!(s.step(&json!({"nokind": 1}), None).is_err());
    assert!(s.step(&json!({"kind": "tick"}), None).is_err());
}

#[test]
fn events_of_every_kind_convert() {
    let ok = |v: Value, b: Option<Vec<u8>>| event_of(&v, b).unwrap();
    assert!(matches!(
        ok(json!({"kind": "folder", "usable": true}), None),
        Event::Folder { usable: true }
    ));
    assert!(matches!(ok(json!({"kind": "opened"}), None), Event::Opened));
    assert!(matches!(ok(json!({"kind": "slept"}), None), Event::Slept));
    assert!(matches!(
        ok(json!({"kind": "tick", "now": 5}), None),
        Event::Tick { now: 5 }
    ));
    assert!(matches!(
        ok(json!({"kind": "sent", "now": 6}), None),
        Event::Sent { now: 6 }
    ));
    match ok(json!({"kind": "received", "now": 7}), Some(vec![1, 2])) {
        Event::Received { bytes, now } => assert_eq!((bytes, now), (vec![1, 2], 7)),
        _ => panic!("received"),
    }
    match ok(
        json!({"kind": "requests", "requests": [
            {"direction": "in", "request": 1, "value": 2, "index": 3, "length": 4},
            {"direction": "out", "request": 1, "value": 2, "index": 3, "data": [9, 8]}]}),
        None,
    ) {
        Event::Requests(r) => assert_eq!(r.len(), 2),
        _ => panic!("requests"),
    }
    assert!(matches!(
        ok(json!({"kind": "applied"}), None),
        Event::Applied
    ));
    assert!(matches!(ok(json!({"kind": "stored"}), None), Event::Stored));
    assert!(matches!(
        ok(json!({"kind": "storeFailed", "reason": "different"}), None),
        Event::StoreFailed(StoreFailure::Different)
    ));
    assert!(matches!(
        ok(
            json!({"kind": "storeFailed", "reason": "io", "message": "m"}),
            None
        ),
        Event::StoreFailed(StoreFailure::Io(_))
    ));
    assert!(matches!(
        ok(json!({"kind": "storeFailed", "reason": "io"}), None),
        Event::StoreFailed(StoreFailure::Io(_))
    ));
    assert!(matches!(ok(json!({"kind": "noted"}), None), Event::Noted));
    assert!(matches!(
        ok(json!({"kind": "disconnected"}), None),
        Event::Disconnected
    ));
    for (reason, check) in [
        ("timeout", 0),
        ("disconnected", 1),
        ("unsupported", 2),
        ("other", 3),
    ] {
        let e = match ok(
            json!({"kind": "failed", "reason": reason, "message": "m"}),
            None,
        ) {
            Event::Failed(e) => e,
            _ => panic!("failed"),
        };
        let hit = matches!(
            (check, &e),
            (0, IoError::Timeout)
                | (1, IoError::Disconnected)
                | (2, IoError::Unsupported(_))
                | (3, IoError::Io { .. })
        );
        assert!(hit, "{reason}: {e:?}");
    }
    assert!(matches!(
        ok(json!({"kind": "failed"}), None),
        Event::Failed(IoError::Io { .. })
    ));
}

#[test]
fn malformed_events_are_request_errors() {
    let bad = |v: Value, b: Option<Vec<u8>>| assert!(event_of(&v, b).is_err(), "{v}");
    bad(json!({}), None);
    bad(json!({"kind": "nope"}), None);
    bad(json!({"kind": "folder"}), None);
    bad(json!({"kind": "sent"}), None);
    bad(json!({"kind": "received", "now": 1}), None);
    bad(json!({"kind": "requests"}), None);
    bad(
        json!({"kind": "requests", "requests": [{"direction": "x"}]}),
        None,
    );
    bad(
        json!({"kind": "requests", "requests": [{"direction": "x", "request": 1, "value": 1, "index": 1}]}),
        None,
    );
    bad(
        json!({"kind": "requests", "requests": [{"direction": "in", "request": 1, "value": 1, "index": 1}]}),
        None,
    );
    bad(
        json!({"kind": "requests", "requests": [{"direction": "out", "request": 1, "value": 1, "index": 1}]}),
        None,
    );
    bad(
        json!({"kind": "requests", "requests": [{"direction": "out", "request": 1, "value": 1, "index": 1, "data": [300]}]}),
        None,
    );
    bad(json!({"kind": "storeFailed", "reason": "weird"}), None);
}

#[test]
fn controls_round_trip() {
    let line = Control::Line(TransportSettings {
        rate: 9600,
        data_bits: 8,
        parity: Parity::Even,
        stop_bits: 1,
        inter_frame_ms: 0,
    });
    for c in [
        line,
        Control::Line(TransportSettings {
            rate: 1,
            data_bits: 7,
            parity: Parity::Odd,
            stop_bits: 2,
            inter_frame_ms: 0,
        }),
        Control::Line(TransportSettings {
            rate: 1,
            data_bits: 7,
            parity: Parity::None,
            stop_bits: 2,
            inter_frame_ms: 0,
        }),
        Control::ModemLines {
            dtr: true,
            rts: false,
        },
        Control::Timeout(40),
        Control::Reset,
        Control::Purge,
    ] {
        let j = control_json(&c);
        assert_eq!(control_json(&control_of(&j).unwrap()), j);
    }
    assert_eq!(control_json(&Control::Purge), json!({"kind": "purge"}));
    assert_eq!(
        control_of(&json!({"kind": "purge"})).unwrap(),
        Control::Purge
    );
    assert!(control_of(&json!({"kind": "x"})).is_err());
    assert!(control_of(&json!({"kind": "timeout"})).is_err());
    assert!(control_of(
        &json!({"kind": "line", "rate": 1, "dataBits": 8, "parity": "x", "stopBits": 1})
    )
    .is_err());
}

#[test]
fn every_driver_error_has_a_plain_end() {
    let e = end_error(&DriverError::Io(IoError::Timeout), &[]);
    assert_eq!(e.value["kind"], "end");
    assert_eq!(e.value["ok"], false);
    assert_eq!(e.value["error"]["code"], "io");
    assert!(e.value["error"]["message"].is_string());
    assert!(e.bytes.is_none());
}

#[test]
fn step_kinds_are_listed_once() {
    let mut k = STEP_KINDS.to_vec();
    k.sort_unstable();
    k.dedup();
    assert_eq!(k.len(), 11);
}

/// An entry of the first radio with another protocol text (a field copy; the fields are private to the module).
fn with_protocol(protocol: &'static str) -> &'static [RadioEntry] {
    let e = &RADIOS[0];
    Box::leak(Box::new([RadioEntry {
        id: e.id,
        expected: e.expected,
        protocol,
        identify: e.identify,
        identify_packets: e.identify_packets,
        identify_gatt: e.identify_gatt,
        read: e.read,
        read_packets: e.read_packets,
        read_gatt: e.read_gatt,
        write: e.write,
        write_packets: e.write_packets,
        write_gatt: e.write_gatt,
        describe: e.describe,
        event_defs: e.event_defs,
    }]))
}

#[test]
fn an_entry_with_a_broken_protocol_is_an_internal_error() {
    for text in ["not json", "[]", "{}"] {
        let cell = OnceLock::new();
        register_in(&cell, "unit-product", with_protocol(text)).unwrap();
        assert!(radios_in(&cell, &KIT).is_err(), "{text}");
        assert!(
            RadioSession::identify_in(&cell, TcGate::ID).is_err(),
            "{text}"
        );
    }
}

#[test]
fn entries_made_at_run_time_start_their_sessions() {
    let entry = RadioEntry::of::<TpGate>(rigpack_pack_toypacket::driver::expected_identity);
    assert_eq!(entry.id(), TpGate::ID);
    let cell = OnceLock::new();
    register_in(&cell, "unit-product", Box::leak(Box::new([entry]))).unwrap();
    let dir = base().join("neutral-backups");
    let mut s = RadioSession::read_in(&cell, TpGate::ID, "TP1A", dir.to_str()).unwrap();
    assert_eq!(kind(&s.start().value), "folder");
    let mut s = RadioSession::identify_in(&cell, TpGate::ID).unwrap();
    assert!(STEP_KINDS.contains(&kind(&s.start().value)));
}

#[test]
fn the_global_functions_fail_while_nothing_is_registered() {
    // the unit tier never registers the global cell: these report the missing registration
    assert!(radios().is_err());
    assert!(default_backup_dir("linux", Some("x"), None, None).is_err());
    assert!(RadioSession::identify("a").is_err());
    assert!(RadioSession::read("a", "b", None).is_err());
    assert!(RadioSession::write("a", vec![], false, None, false).is_err());
}

/// The image of a conformance fixture of the first (stream) and the second (packet) radio.
fn image_of(id: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let file = if id == TcGate::ID {
        "toyclone/files/image_a_edit.tcimg"
    } else {
        "toypacket/proto/radio_edit.tpimg"
    };
    std::fs::read(root.join(file)).unwrap()
}

#[test]
fn a_write_without_the_boolean_true_is_a_dry_run_that_opens_nothing() {
    let cell = registered();
    // the wasm export maps every non-true value to false before it gets here; a dry run is what false gives
    for id in [TcGate::ID, TpGate::ID] {
        let mut s = RadioSession::write_in(&cell, id, image_of(id), false, None, false).unwrap();
        let first = s.start();
        assert_eq!(kind(&first.value), "end", "{}", first.value);
        assert_eq!(first.value["ok"], true);
        assert_eq!(first.value["result"]["kind"], "dry-run");
        assert!(first.bytes.is_none());
        // the session has ended
        assert_eq!(s.start().value["ok"], false);
    }
}

#[test]
fn a_live_write_without_a_folder_ends_before_anything_opens() {
    let cell = registered();
    for id in [TcGate::ID, TpGate::ID] {
        for dir in [None, Some("")] {
            let mut s = RadioSession::write_in(&cell, id, image_of(id), true, dir, false).unwrap();
            let first = s.start();
            assert_eq!(kind(&first.value), "end", "{}", first.value);
            assert_eq!(first.value["ok"], false);
            assert_eq!(first.value["error"]["code"], "backup-dir-missing");
            assert_eq!(first.value["exit"], 1);
        }
    }
}

#[test]
fn a_live_write_with_a_folder_asks_for_it_first_and_an_unusable_one_ends_it() {
    let cell = registered();
    let dir = base().join("neutral-backups");
    for id in [TcGate::ID, TpGate::ID] {
        let mut s =
            RadioSession::write_in(&cell, id, image_of(id), true, dir.to_str(), true).unwrap();
        let first = s.start();
        assert_eq!(kind(&first.value), "folder");
        let end = s
            .step(&json!({"kind": "folder", "usable": false}), None)
            .unwrap();
        assert_eq!(end.value["error"]["code"], "backup-dir-missing");
    }
}

/// SPEC R10.11: a host whose probe file is refused answers the folder step with `usable: false`. A live write and a
/// read of both packs then end with `backup-dir-missing`, and the session asks for no open and no send.
#[test]
fn a_refused_probe_ends_a_live_write_and_a_read_with_zero_opens_and_zero_frames() {
    let cell = registered();
    let dir = base().join("neutral-backups");
    for id in [TcGate::ID, TpGate::ID] {
        let model = if id == TcGate::ID { "TC1A" } else { "TP1A" };
        let runs = [
            RadioSession::write_in(&cell, id, image_of(id), true, dir.to_str(), false).unwrap(),
            RadioSession::read_in(&cell, id, model, dir.to_str()).unwrap(),
        ];
        for mut s in runs {
            let (mut folders, mut opens, mut sends) = (0, 0, 0);
            let mut out = s.start();
            let end = loop {
                let answer = match kind(&out.value) {
                    "end" => break out.value,
                    "folder" => {
                        folders += 1;
                        json!({"kind": "folder", "usable": false})
                    }
                    "progress" => json!({"kind": "noted"}),
                    "open" => {
                        opens += 1;
                        json!({"kind": "opened"})
                    }
                    "send" => {
                        sends += 1;
                        json!({"kind": "sent", "now": 0})
                    }
                    other => panic!("{other}: {}", out.value),
                };
                out = s.step(&answer, None).unwrap();
            };
            assert_eq!(end["ok"], false, "{end}");
            assert_eq!(end["error"]["code"], "backup-dir-missing", "{end}");
            assert_eq!((folders, opens, sends), (1, 0, 0), "{id}");
        }
    }
}

#[test]
fn the_expected_plan_reaches_a_live_write_and_a_dry_run_ignores_it() {
    let cell = registered();
    let dir = base().join("neutral-backups");
    let other = "0".repeat(64);
    let start = |id: &str, live: bool, expected: Option<&str>| {
        RadioSession::write_in_confirming(
            &cell,
            id,
            image_of(id),
            live,
            dir.to_str(),
            false,
            false,
            false,
            false,
            false,
            Default::default(),
            Some(rigpack_proto::Snapshot::fixed()),
            expected.map(str::to_owned),
        )
        .unwrap()
    };
    for id in [TcGate::ID, TpGate::ID] {
        // the folder step comes first in both runs; a dry run only names the folder
        let dry = |expected: Option<&str>| {
            let mut s = start(id, false, expected);
            let mut out = s.start();
            if kind(&out.value) == "folder" {
                out = s
                    .step(&json!({"kind": "folder", "usable": true}), None)
                    .unwrap();
            }
            out.value
        };
        let plan = dry(None);
        assert_eq!(plan["result"]["plan_digest"].as_str().unwrap().len(), 64);
        assert_eq!(dry(Some(&other)), plan);
        let mut s = start(id, true, Some(&other));
        assert_eq!(kind(&s.start().value), "folder");
        let end = s
            .step(&json!({"kind": "folder", "usable": true}), None)
            .unwrap();
        // the run ends at once: no open, receive or store step came before
        assert_eq!(end.value["error"]["code"], "plan-differs", "{}", end.value);
    }
}

#[test]
fn a_write_of_an_unknown_radio_is_a_request_error_and_the_id_is_the_entrys() {
    let cell = registered();
    assert!(RadioSession::write_in(&cell, "no-such-radio", vec![1], false, None, false).is_err());
    assert!(
        RadioSession::write_in(&OnceLock::new(), TcGate::ID, vec![], false, None, false).is_err()
    );
    // only the registered id selects a pack; the entry's id is the pack's id
    assert_eq!(RADIOS[0].id(), TcGate::ID);
    assert_eq!(RADIOS[1].id(), TpGate::ID);
}

#[test]
fn a_write_with_a_broken_protocol_is_an_internal_error() {
    let cell = OnceLock::new();
    register_in(&cell, "unit-product", with_protocol("not json")).unwrap();
    assert!(RadioSession::write_in(&cell, TcGate::ID, vec![], false, None, false).is_err());
}

#[test]
fn a_failed_end_carries_the_shared_exit_code() {
    for code_err in [
        DriverError::Io(IoError::Timeout),
        DriverError::Io(IoError::Disconnected),
    ] {
        let e = end_error(&code_err, &[]);
        let code = e.value["error"]["code"].as_str().unwrap();
        assert_eq!(e.value["exit"], rigpack_io::report::exit_of_code(code));
    }
}

#[test]
fn plain_steps_have_their_plain_form() {
    let v = |s: Step| step_out(s);
    let out = v(Step::Sleep(5));
    assert_eq!(out.value, json!({"kind": "sleep", "ms": 5}));
    assert_eq!(v(Step::Clock).value, json!({"kind": "clock"}));
    assert_eq!(
        v(Step::Receive { deadline: 9 }).value,
        json!({"kind": "receive", "deadline": 9})
    );
    let m = v(Step::Map(Control::Reset));
    assert_eq!(m.value["control"]["kind"], "reset");
    let path = base().join("neutral-file");
    let st = v(Step::Store {
        path: path.clone(),
        bytes: vec![1, 2],
    });
    assert_eq!(st.value["kind"], "store");
    assert_eq!(st.bytes, Some(("bytes", vec![1, 2])));
    let p = v(Step::Progress(rigpack_io::driver::step::Progress {
        session: "read",
        step: "block".into(),
        done: 1,
        total: 2,
    }));
    assert_eq!(p.value["total"], 2);
    assert_eq!(p.value["session"], "read");
}

#[test]
fn a_descriptor_has_the_pack_name_and_the_models_that_read_accepts() {
    let r = radios_in(&registered(), &KIT).unwrap();
    let list = r["radios"].as_array().unwrap();
    assert_eq!(list[0]["name"], TOYCLONE.display_name());
    assert_eq!(list[1]["name"], TOYPACKET.display_name());
    for (radio, pack) in list.iter().zip([&TOYCLONE as &dyn Pack, &TOYPACKET]) {
        let models = radio["models"].as_array().unwrap();
        let spec: Vec<&str> = pack
            .spec()
            .info
            .models
            .iter()
            .map(|m| m.code.as_str())
            .collect();
        assert!(!models.is_empty());
        assert_eq!(
            models
                .iter()
                .map(|m| m["code"].as_str().unwrap())
                .collect::<Vec<_>>(),
            spec
        );
        for m in models {
            assert!(m["name"].as_str().is_some_and(|n| !n.is_empty()));
            let id = radio["id"].as_str().unwrap();
            let code = m["code"].as_str().unwrap();
            let read = RadioSession::read_in(&registered(), id, code, None);
            assert!(read.is_ok(), "{id} {code}: {:?}", read.err());
        }
    }
}

#[test]
fn a_radio_without_a_pack_in_the_kit_is_an_internal_error() {
    static ONLY_PACKET: Kit = Kit::new(&[&TOYPACKET]);
    let e = radios_in(&registered(), &ONLY_PACKET).unwrap_err();
    assert_eq!(e.kind, "internal");
}

#[test]
fn a_registered_entry_gives_the_describe_verdicts_and_others_none() {
    let cell = registered();
    let frame = [0x54, 0x43, 0x3f, 0x0d, 0x0a];
    let (read, write) = explain_in(&cell, TcGate::ID, &frame).unwrap().unwrap();
    assert_eq!(read["rule"], "rd_ident");
    assert_eq!(write["verdict"], "admitted");
    assert!(explain_in(&cell, "other", &frame).is_none());
    assert!(explain_in(&OnceLock::new(), TcGate::ID, &frame).is_none());
    assert!(explain_registered(TcGate::ID, &frame).is_none());
}

#[test]
fn an_unknown_read_mode_is_a_request_error_before_the_registry_is_asked() {
    let e = match RadioSession::read_mode("a", "b", None, Some("other")) {
        Err(e) => e,
        Ok(_) => panic!("an unknown mode must be refused"),
    };
    assert_eq!(e.kind, "request");
    assert!(e.message.contains("read mode"), "{}", e.message);
    // a known mode (or none) reaches the registry, which the unit tier never registers
    for mode in [
        None,
        Some("plan"),
        Some("radio-started"),
        Some("grown"),
        Some("prepared"),
        Some("prepared-announced"),
    ] {
        let e = match RadioSession::read_mode("a", "b", None, mode) {
            Err(e) => e,
            Ok(_) => panic!("{mode:?}"),
        };
        assert!(!e.message.contains("read mode"), "{mode:?}: {}", e.message);
    }
}

#[test]
fn the_interrupted_event_converts_and_answers_only_a_progress_step() {
    assert!(matches!(
        event_of(&json!({"kind": "interrupted"}), None).unwrap(),
        Event::Interrupted
    ));
    // a step that is not a progress step: the core's rule for an event that does not answer it ends the run with io
    let cell = registered();
    let dir = base().join("neutral-backups");
    let mut s = RadioSession::read_in(&cell, TpGate::ID, "TP1A", dir.to_str()).unwrap();
    assert_eq!(kind(&s.start().value), "folder");
    let end = s.step(&json!({"kind": "interrupted"}), None).unwrap();
    assert_eq!(kind(&end.value), "end");
    assert_eq!(end.value["ok"], false);
    assert_eq!(end.value["error"]["code"], "io");
}

#[test]
fn the_identify_core_is_the_interruptible_one_and_answers_interrupted_like_read_and_write() {
    let cell = registered();
    // the identify core is the interruptible one: the event answers a progress step only, and at the open step (not a
    // progress step) the core's rule for an event that does not answer it ends the run with io
    let mut s = RadioSession::identify_in(&cell, TpGate::ID).unwrap();
    assert_ne!(kind(&s.start().value), "end");
    let end = s.step(&json!({"kind": "interrupted"}), None).unwrap();
    assert_eq!(kind(&end.value), "end");
    assert_eq!(end.value["ok"], false);
    assert_eq!(end.value["error"]["code"], "io");
}

#[test]
fn a_failed_end_carries_the_events_of_the_run() {
    let error = DriverError::Io(IoError::Timeout);
    let none = end_error(&error, &[]);
    assert_eq!(none.value["error"]["events"], json!([]));
    let event = rigpack_io::RadioEvent {
        session: "read".to_string(),
        id: "noted".to_string(),
        at_ms: 5,
        frame: vec![0x01, 0xAB],
        warning: None,
    };
    let one = end_error(&error, std::slice::from_ref(&event));
    assert_eq!(
        one.value["error"]["events"],
        json!([{"session": "read", "id": "noted", "at_ms": 5, "hex": "01ab"}])
    );
    assert_eq!(one.value["error"]["code"], none.value["error"]["code"]);
    assert_eq!(one.value["exit"], none.value["exit"]);
}

// ------------------------------------------------------------------------------------- a Bluetooth-only radio

static BLE_RADIOS: [RadioEntry; 3] = [
    RadioEntry::of::<TcGate>(rigpack_pack_toyclone::driver::expected_identity),
    RadioEntry::of::<TpGate>(rigpack_pack_toypacket::driver::expected_identity),
    RadioEntry::of::<TpBleGate>(rigpack_pack_toypacket::driver::expected_identity),
];
static BLE_KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET, &TOYPACKET_BLE]);

fn with_ble_only() -> OnceLock<Registry> {
    let cell = OnceLock::new();
    register_in(&cell, "unit-product", &BLE_RADIOS).unwrap();
    cell
}

/// The first `open` step of a session, after the folder and progress steps before it.
fn first_open(mut s: RadioSession) -> Value {
    let mut out = s.start();
    loop {
        let answer = match kind(&out.value) {
            "open" => return out.value,
            "folder" => json!({"kind": "folder", "usable": true}),
            "progress" => json!({"kind": "noted"}),
            _ => panic!("{}", out.value),
        };
        out = s.step(&answer, None).unwrap();
    }
}

/// The first `open` step of an identify, a read and a live write of `radio`.
fn opens(cell: &OnceLock<Registry>, radio: &str) -> [Value; 3] {
    let dir = base().join("neutral-backups");
    let image = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/toypacket/proto/radio_normal.tpimg"),
    )
    .unwrap();
    let write = RadioSession::write_in_confirming(
        cell,
        radio,
        image,
        true,
        dir.to_str(),
        false,
        false,
        false,
        false,
        false,
        Default::default(),
        Some(rigpack_proto::Snapshot::fixed()),
        None,
    )
    .unwrap();
    [
        first_open(RadioSession::identify_in(cell, radio).unwrap()),
        first_open(RadioSession::read_in(cell, radio, "TP1A", dir.to_str()).unwrap()),
        first_open(write),
    ]
}

#[test]
fn a_bluetooth_only_radio_has_a_packet_link_with_ble_and_no_usb() {
    let r = radios_in(&with_ble_only(), &BLE_KIT).unwrap();
    let list = r["radios"].as_array().unwrap();
    assert_eq!(list[2]["id"], TpBleGate::ID);
    assert_eq!(list[2]["link"]["kind"], "packet");
    assert!(list[2]["link"].get("usb").is_none());
    assert_eq!(list[2]["link"]["ble"], list[1]["link"]["ble"]);
    assert_eq!(list[2]["models"], list[1]["models"]);
    let before = radios_in(&registered(), &KIT).unwrap();
    assert_eq!(list[..2], before["radios"].as_array().unwrap()[..]);
}

#[test]
fn a_bluetooth_only_radio_opens_with_the_gatt_receive_size() {
    let cell = with_ble_only();
    for open in opens(&cell, TpBleGate::ID) {
        assert_eq!(open["receive"], 514, "{open}");
    }
    // a packet link with usb keeps the receive size of its USB settings
    for open in opens(&cell, TpGate::ID) {
        assert_eq!(open["receive"], 256, "{open}");
    }
}

#[test]
fn a_pack_that_declares_no_link_is_an_internal_error() {
    let mut protocol: Value = serde_json::from_str(TpBleGate::PROTOCOL).unwrap();
    protocol.as_object_mut().unwrap().remove("ble");
    let entry = RadioEntry {
        protocol: Box::leak(protocol.to_string().into_boxed_str()),
        ..RadioEntry::of::<TpBleGate>(rigpack_pack_toypacket::driver::expected_identity)
    };
    let e = entry.link().err().expect("no link");
    assert_eq!(e.kind, "internal");
}

// ------------------------------------------------------------------------------ decoded event bodies (ADR 0040 WP-E3)

/// The events of toypacket with a made-up body on `link_alert`: a `tp.list` record after the command word.
fn declared_events() -> Vec<rigpack_proto::EventDef> {
    let spec = rigpack_pack_toypacket::tp_spec();
    let mut v = spec.dictionary("protocol.json").unwrap().clone();
    v["schema_version"] = json!("1.2.0");
    let alert = v["events"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["id"] == "link_alert")
        .unwrap();
    alert["body"] = json!({"record": "tp.list", "offset": 5, "bit_order": "msb0"});
    rigpack_proto::Protocol::from_value_in(&v, spec)
        .unwrap()
        .events()
        .to_vec()
}

fn alert_frame(payload_len: usize, status: u8) -> Vec<u8> {
    let mut payload = vec![0u8; payload_len];
    payload[0] = 0x7f;
    payload[1] = 0x01;
    if let Some(b) = payload.get_mut(2 + 20) {
        *b = status;
    }
    rigpack_pack_toypacket::proto::packet(&payload)
}

/// A registry whose toypacket entry belongs to a pack type that declares the body (the field of the entry, as the
/// pack type's `event_defs` would give it).
fn registered_with_body(with_body: bool) -> OnceLock<Registry> {
    let mut entry = RadioEntry::of::<TpGate>(rigpack_pack_toypacket::driver::expected_identity);
    if with_body {
        entry.event_defs = declared_events;
    }
    let cell = OnceLock::new();
    register_in(&cell, "unit-product", Box::leak(Box::new([entry]))).unwrap();
    cell
}

/// Pump an identify of toypacket to its end over the pack's fake radio; the first answer arrives behind `event`, and
/// the answers after `answers` answers are lost when `fail_after` is set.
fn identify_end(with_body: bool, event: Vec<u8>, fail_after: Option<usize>) -> Value {
    use rigpack_pack_toypacket::fake_radio::{FakeRadio, Reply, Who};
    let image = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/toypacket/proto/radio_normal.tpimg"),
    )
    .unwrap();
    let mut radio = FakeRadio::new(image, Who::Normal);
    let cell = registered_with_body(with_body);
    let mut s = RadioSession::identify_in(&cell, TpGate::ID).unwrap();
    let mut out = s.start();
    let (mut now, mut answers, mut pending) = (0u64, 0usize, None::<Vec<u8>>);
    for _ in 0..200 {
        let (answer, bytes) = match kind(&out.value) {
            "end" => return out.value,
            "open" => (json!({"kind": "opened"}), None),
            "folder" => (json!({"kind": "folder", "usable": true}), None),
            "progress" => (json!({"kind": "noted"}), None),
            "sleep" => (json!({"kind": "slept"}), None),
            "clock" => (json!({"kind": "tick", "now": now}), None),
            "map" | "control" => (json!({"kind": "applied"}), None),
            "send" => {
                let sent = out.bytes.take().unwrap().1;
                pending = match radio.handle(&sent) {
                    Reply::Packet(p) => {
                        answers += 1;
                        let lost = fail_after.is_some_and(|n| answers > n);
                        let p = if answers == 1 {
                            [event.clone(), p].concat()
                        } else {
                            p
                        };
                        (!lost).then_some(p)
                    }
                    _ => None,
                };
                now += 2;
                (json!({"kind": "sent", "now": now}), None)
            }
            "receive" => match pending.take() {
                Some(p) => {
                    now += 3;
                    (json!({"kind": "received", "now": now}), Some(p))
                }
                None => {
                    now = out.value["deadline"].as_u64().unwrap() + 1;
                    (json!({"kind": "failed", "reason": "timeout"}), None)
                }
            },
            other => panic!("{other}: {}", out.value),
        };
        out = s.step(&answer, bytes).unwrap();
    }
    panic!("the session did not end");
}

fn valid(def: &str, v: &Value) {
    rigpack_spec::schema::validate_def("machine_results.schema.json", def, v, def).unwrap();
}

#[test]
fn an_end_value_and_an_end_error_list_the_decoded_event_body() {
    // status 0x02: msb0 bit 166 is the in_use flag
    let end = identify_end(true, alert_frame(23, 0x02), None);
    assert_eq!(end["ok"], true, "{end}");
    valid("identify", &end["result"]);
    let decoded = end["result"]["events"][0]["decoded"].as_array().unwrap();
    let in_use = decoded.iter().find(|d| d["field"] == "tp.list.in_use");
    assert_eq!(in_use.unwrap()["value"], json!(true));
    // without a body the end value is the one of today
    let plain = identify_end(false, alert_frame(23, 0x02), None);
    assert!(plain["result"]["events"][0].get("decoded").is_none());
    let mut stripped = end.clone();
    stripped["result"]["events"][0]
        .as_object_mut()
        .unwrap()
        .remove("decoded");
    assert_eq!(stripped, plain);
    // a failed run: the events before the failure carry their decoded entries
    let failed = identify_end(true, alert_frame(23, 0x01), Some(1));
    assert_eq!(failed["ok"], false, "{failed}");
    valid("driver_error", &failed["error"]);
    assert_eq!(
        failed["error"]["events"][0]["decoded"][0]["field"],
        "tp.list.priority_is_first"
    );
    let plain_failed = identify_end(false, alert_frame(23, 0x01), Some(1));
    assert_eq!(failed["exit"], plain_failed["exit"]);
    assert_eq!(failed["error"]["code"], plain_failed["error"]["code"]);
    // a frame too short for the body has no decoded member
    let short = identify_end(true, alert_frame(10, 0x02), None);
    assert!(short["result"]["events"][0].get("decoded").is_none());
}

#[test]
fn no_wasm_export_accepts_event_definitions() {
    // the exports sit in the glue sources; none of them names an event definition or the pack method
    for text in [
        include_str!("lib.rs"),
        include_str!("fake.rs"),
        include_str!("seed.rs"),
        include_str!("../../../products/testkit/wasm/src/lib.rs"),
    ] {
        assert!(!text.contains("EventDef") && !text.contains("event_defs"));
    }
}

/// The locked toy image (made-up firmware LK-1.0): its unlock slot takes two to four ASCII characters.
fn locked_image() -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    std::fs::read(root.join("toypacket/unlock/radio_locked.tpimg")).unwrap()
}

/// The end of a dry run of the locked image with `secret` (ADR 0040 WP-A4): the first output of the session.
fn locked_dry_run(cell: &OnceLock<Registry>, secret: Option<&str>) -> Out {
    let s = RadioSession::write_in(cell, TpGate::ID, locked_image(), false, None, false).unwrap();
    let mut s = match secret {
        Some(text) => s.with_secret(text),
        None => s,
    };
    s.start()
}

#[test]
fn a_dry_run_of_the_locked_image_needs_the_run_secret_and_checks_it() {
    let cell = registered();
    let missing = locked_dry_run(&cell, None);
    assert_eq!(missing.value["ok"], false, "{}", missing.value);
    assert_eq!(missing.value["error"]["code"], "secret-missing");
    assert!(missing.bytes.is_none());
    for wrong in ["q", "q7z9x"] {
        let end = locked_dry_run(&cell, Some(wrong));
        assert_eq!(
            end.value["error"]["code"], "secret-invalid",
            "{}",
            end.value
        );
        assert!(!end.value.to_string().contains(wrong));
    }
    let ok = locked_dry_run(&cell, Some("q7z9"));
    assert_eq!(ok.value["ok"], true, "{}", ok.value);
    assert_eq!(ok.value["result"]["kind"], "dry-run");
    let text = ok.value.to_string();
    assert!(!text.contains("q7z9") && !text.to_lowercase().contains("71377a39"));
    // a later session has none unless one is given again
    let again = locked_dry_run(&cell, None);
    assert_eq!(again.value["error"]["code"], "secret-missing");
}

#[test]
fn a_secret_for_an_image_that_needs_none_is_dropped() {
    let cell = registered();
    let s = RadioSession::write_in(&cell, TpGate::ID, image_of(TpGate::ID), false, None, false)
        .unwrap();
    let end = s.with_secret("q7z9").start();
    assert_eq!(end.value["ok"], true, "{}", end.value);
    assert_eq!(end.value["result"]["kind"], "dry-run");
}

#[test]
fn an_identify_takes_no_secret_and_a_read_session_holds_it_without_showing_it() {
    let cell = registered();
    let mut s = RadioSession::identify_in(&cell, TpGate::ID)
        .unwrap()
        .with_secret("q7z9");
    assert!(!format!("{:?}", s.start().value).contains("q7z9"));
    let mut s = RadioSession::read_in(&cell, TpGate::ID, "TP1A", Some("bk"))
        .unwrap()
        .with_secret("q7z9");
    assert!(!s.start().value.to_string().contains("q7z9"));
}
