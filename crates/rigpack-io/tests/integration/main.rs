//! Run with `cargo test -p rigpack-io --features integration`.
//!
//! Integration tier of rigpack-io (SPEC R10, R16): every toyclone sequence of `conformance/toyclone/proto/` is
//! replayed as a transcript over the stream fake (as recorded, byte by byte, in chunks) and over the packet fake,
//! through the public session loop `run_session` (`harness.rs`), which gates every batch with the toyclone gate of
//! the machine's path; write-path sequences first save their recorded backup with `save_backup`. Injected
//! errors end in their documented failure reasons, and a capture of a run parses back into a transcript. The driver
//! replays every driver scenario of `conformance/toyclone/driver/` (`driver.rs`), the packet driver replays every
//! scenario of `conformance/toypacket/driver/` (`packet_driver.rs`); a disconnect during a write or before the
//! read-back is covered by those recorded scenarios, and whatever a machine answers to it by the driver's unit tests.
//! The purge of stray input and the port reset replay the generated scenario `stray_bytes` of `conformance/toyclone/purge/` (`purge.rs`).
//! The declared timing and the bounded block-read retry replay the generated scenarios of `conformance/toyclone/timing/` (`timing.rs`).
//! The radio-started clone read replays the generated scenarios of `conformance/toyclone/radio_started/` (`radio_started.rs`), the grown read the scenarios `grown_read` and `grown_read_over_max` of `conformance/toypacket/driver/` (`grown_read.rs`).
//! Protocol generations, the minimum firmware and the variant query replay the generated scenarios of `conformance/toyclone/generation/` (`generation.rs`).
//! The request-driven write replays the scenarios of `conformance/toypacket/request_write/` (`request_write.rs`). The identity read replays the `identify` scenarios of both packs (`identify.rs`). The rate search and the rate change inside a session replay the
//! scenarios `rate_search_found`, `rate_search_none` and `rate_change` (`rate.rs`). The read entry reads every backup
//! transcript of both driver directories (`read.rs`). The pack doubles of `rate.rs` and `read.rs` are the
//! unit tier's (`src/tests/doubles.rs`, included through `#[path]`). With the `usb` feature, the USB packet transport and its
//! opener run over a fake backend (`usb.rs`), and toyclone's stream protocol runs over a fake USB bridge through the
//! packet-to-stream adapter, with its line settings sent as gated vendor requests (`usb_bridge.rs`). A held interface refuses a toypacket session, and a second IN endpoint is observed apart from the
//! protocol (`usb_observe.rs`). A composite device under a layouts product id completes a session on the row's interface and endpoints, and a device with an unknown layout is refused before any frame (`usb_layout.rs`). The device-info read replays the scenarios of `conformance/toypacket/device_info/`, with and without the request for private entries, and checks the recordings (`device_info.rs`). The leave after a failure (an error, an interrupt or a disconnect once the mode was entered, the password request, the refused enter) replays the scenarios of `conformance/toypacket/leave/` (`leave.rs`). The soft model mismatch replays the scenarios `variant_unconfirmed` and `variant_confirmed` (`variant.rs`). Live get and live set over packets replay the scenarios of `conformance/toypacket/live/` (`live_packets.rs`). The secret guard replays the scenarios `secret_refused` and `secret_allowed` (`secret.rs`). The unlock and the re-lock of the made-up locked radio replay the scenarios of `conformance/toypacket/unlock/` (`unlock.rs`). The stored payload and plan replay the scenarios `payload_stored` and `payload_second` (`payload.rs`).

#![cfg(feature = "integration")]

mod answer_bound;
mod ble;
mod ble_driver;
mod capture_import;
mod capture_pcapng;
mod compat;
#[cfg(feature = "usb")]
mod connect_step;
mod core;
mod device_info;
mod diagnostic_read;
#[path = "../../src/tests/doubles.rs"]
mod doubles;
mod driver;
mod file_session;
mod generation;
mod grown_read;
mod harness;
mod identify;
mod leave;
mod live_packets;
mod live_set;
mod model_access;
mod owned_hook;
mod packet_driver;
mod payload;
mod plan_digest;
mod prepared_read;
mod preserve;
mod purge;
mod radio_started;
mod rate;
mod read;
mod record_read;
mod redaction;
mod request_write;
mod restore;
mod restore_packets;
mod secret;
mod timing;
mod unlock;
#[cfg(feature = "usb")]
mod usb;
#[cfg(feature = "usb")]
mod usb_bridge;
#[cfg(feature = "usb")]
mod usb_layout;
#[cfg(feature = "usb")]
mod usb_observe;
mod variant;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use harness::{machine, outcome_matches, run, Mode, Run};
use rigpack_io::{
    parse_capture, Capture, Control, Delivery, Event, Injection, InjectionKind, Kind, Transcript,
};

pub(crate) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance")
}

/// The sequences named by the manifest (the manifest is the list, not the directory): name, text.
fn sequences() -> Vec<(String, String)> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let mut out: Vec<(String, String)> = manifest["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| k.starts_with("toyclone/proto/") && k.ends_with(".json"))
        .map(|k| {
            let text = fs::read_to_string(root().join(k)).unwrap();
            (k.trim_start_matches("toyclone/proto/").to_string(), text)
        })
        .collect();
    out.sort();
    out
}

fn doc(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

const MODES: [Mode; 4] = [
    Mode::Stream(Delivery::AsRecorded),
    Mode::Stream(Delivery::ByByte),
    Mode::Stream(Delivery::Chunks(7)),
    Mode::Packet,
];

#[test]
fn every_toyclone_sequence_validates_as_a_transcript() {
    let all = sequences();
    assert_eq!(all.len(), 13);
    for (name, text) in &all {
        Transcript::from_json_str(text).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

#[test]
fn every_recorded_sequence_ends_in_its_recorded_outcome_in_every_mode() {
    for (name, text) in sequences() {
        let seq = doc(&text);
        let transcript = Transcript::from_json_str(&text).unwrap();
        for mode in MODES {
            let mut m = machine(&seq);
            let r = run(m.as_mut(), &seq, &transcript, mode);
            let what = format!("{name} {mode:?}");
            assert!(outcome_matches(&seq["outcome"], &r), "{what}: {:?}", r.end);
            assert_eq!(r.unconsumed_sends, 0, "{what}: a send is left");
            assert!(r.frames > 0, "{what}: no frame was sent");
            assert_eq!(
                r.admitted, r.frames,
                "{what}: the gate admitted every frame"
            );
            if let Some(Event::Tick(t)) = transcript.events.last() {
                // the fixtures record the tick one millisecond past the machine's deadline (more after a partial
                // answer): the machine times out at its deadline, never later than the recording
                let d = *r.ticks.last().unwrap_or_else(|| panic!("{what}: no tick"));
                assert!(
                    d <= *t && *t - d <= 6,
                    "{what}: tick deadline {d}, recorded {t}"
                );
            }
        }
    }
}

#[test]
fn the_five_error_sequences_end_in_their_reasons() {
    let want = [
        ("error_timeout.json", "timeout"),
        ("error_nak.json", "nak"),
        ("error_short_answer.json", "short-answer"),
        ("error_checksum.json", "checksum"),
        ("error_disconnect.json", "disconnected"),
    ];
    let all = sequences();
    for (file, reason) in want {
        let (_, text) = all.iter().find(|(n, _)| n == file).unwrap();
        let seq = doc(text);
        assert_eq!(seq["outcome"]["failed"]["reason"], reason);
        let transcript = Transcript::from_json_str(text).unwrap();
        for mode in MODES {
            let r = run(machine(&seq).as_mut(), &seq, &transcript, mode);
            assert!(outcome_matches(&seq["outcome"], &r), "{file} {mode:?}");
        }
    }
}

fn clone_read() -> (Value, Transcript) {
    let all = sequences();
    let (_, text) = all.iter().find(|(n, _)| n == "clone_read.json").unwrap();
    (doc(text), Transcript::from_json_str(text).unwrap())
}

/// The recorded answer of the send `index`: its total length.
fn answer_len(t: &Transcript, index: usize) -> usize {
    let mut sends = 0;
    let mut len = 0;
    for e in &t.events {
        match e {
            Event::Send(_) => sends += 1,
            Event::Recv { bytes, .. } if sends == index + 1 => len += bytes.len(),
            _ => {}
        }
    }
    len
}

#[test]
fn each_injected_error_at_a_block_send_ends_in_its_reason() {
    let (seq, t) = clone_read();
    // send 0 is the ident, send 1 the block at 0, send 2 the block at 256: the recorded errors are at send 2
    for block_send in [1, 2] {
        let len = answer_len(&t, block_send);
        let nak = vec![0x15, 0x01, 0x00, 0x00, 0x00, 0x16];
        let cases = [
            (InjectionKind::Drop, "timeout"),
            (InjectionKind::Replace(nak), "nak"),
            (InjectionKind::Truncate(len / 2), "short-answer"),
            (
                InjectionKind::Xor {
                    offset: len - 1,
                    mask: 0xff,
                },
                "checksum",
            ),
            (InjectionKind::Disconnect, "disconnected"),
        ];
        for (kind, reason) in cases {
            let inj = Injection {
                send: block_send,
                kind,
            };
            let r = harness::run_injected(machine(&seq).as_mut(), &t, inj.clone());
            let f = r.failed().unwrap_or_else(|| panic!("{inj:?}: {:?}", r.end));
            assert_eq!(f.reason.code(), reason, "{inj:?}");
            assert_eq!(f.step, "read_block", "{inj:?}");
        }
    }
}

#[test]
fn a_capture_of_the_clone_read_parses_back_and_replays_to_the_same_outcome() {
    let (seq, t) = clone_read();
    let mut cap = Capture::capture(t.stream_fake(), Vec::new());
    let first = harness::run_stream(machine(&seq).as_mut(), &mut cap);
    assert!(outcome_matches(&seq["outcome"], &first));
    let text = String::from_utf8(cap.into_writer()).unwrap();
    assert!(
        text.contains(" path=read entry="),
        "the verdict is in the capture"
    );
    let parsed = parse_capture(&text, Kind::Stream).unwrap();
    // the capture also holds the line settings the machine configured
    assert!(matches!(parsed.events[0], Event::Control(Control::Line(_))));
    assert_eq!(parsed.events[1..], t.events[..]);
    let again = run(
        machine(&seq).as_mut(),
        &seq,
        &parsed,
        Mode::Stream(Delivery::AsRecorded),
    );
    assert!(outcome_matches(&seq["outcome"], &again));
    // saved and loaded, the parsed capture is still a valid transcript
    let reloaded = Transcript::from_json_str(&parsed.to_json_string()).unwrap();
    assert_eq!(reloaded, parsed);
}

#[test]
fn a_recorded_run_over_the_packet_fake_reproduces_the_transcript() {
    let (seq, t) = clone_read();
    let mut rec: rigpack_io::Recorder<_> = rigpack_io::Tap::record(t.packet_fake());
    let r = harness::run_packet(machine(&seq).as_mut(), &mut rec);
    assert!(outcome_matches(&seq["outcome"], &r));
    assert_eq!(rec.transcript(Kind::Packet).events[1..], t.events[..]);
}

#[allow(dead_code)]
fn _types(_: Run) {}
