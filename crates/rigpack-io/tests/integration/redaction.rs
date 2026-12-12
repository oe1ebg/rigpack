//! The unlock secret is written nowhere (SPEC G3, R10; ADR 0040 WP-A3, capability row P62): a read, a dry-run write and
//! a live write against the made-up locked toypacket radio, each with a made-up secret, feed every output of the run: a
//! recorded transcript, a debug capture, a wire log, the report or plan JSON, the event list, the backup folder and the
//! Debug output of the driver. Then the transcript is exported to a capture file and imported again. No output holds the
//! secret in any form, and every output still shows that the unlock frame was sent.

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::rc::Rc;

use rigpack_io::report::{error_json, report_json};
use rigpack_io::{
    Clock, Driver, DriverOptions, DynPacket, Event, EventLog, IoError, Kind, PacketOpener,
    PacketTransport, Recorder, Redaction, RedactionKind, Tap, Transcript,
};
use rigpack_pack_toypacket::driver::identity;
use rigpack_pack_toypacket::fake_radio::{Echo, FakeRadio, Reply, Who};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{GatedFrame, Millis, SecretValue};

use super::root;

struct Quiet;

impl Clock for Quiet {
    fn sleep(&mut self, _ms: Millis) {}
}

/// The packets of the made-up locked radio as a packet transport.
struct RadioLink {
    radio: Rc<RefCell<FakeRadio>>,
    pending: Option<Vec<u8>>,
    gone: bool,
    now: Millis,
}

impl PacketTransport for RadioLink {
    fn send(&mut self, frame: GatedFrame) -> Result<(), IoError> {
        if self.gone {
            return Err(IoError::Disconnected);
        }
        match self.radio.borrow_mut().handle(&frame.into_send()) {
            Reply::Packet(p) => self.pending = Some(p),
            Reply::Silence => {}
            Reply::Gone => self.gone = true,
        }
        Ok(())
    }

    fn recv(&mut self, timeout: Millis, _max_len: usize) -> Result<Vec<u8>, IoError> {
        if self.gone {
            return Err(IoError::Disconnected);
        }
        match self.pending.take() {
            Some(p) => Ok(p),
            None => {
                self.now += timeout;
                Err(IoError::Timeout)
            }
        }
    }

    fn now(&self) -> Millis {
        self.now
    }

    fn apply(&mut self, _control: rigpack_io::Control) -> Result<(), IoError> {
        Ok(())
    }

    fn reset(&mut self) -> Result<(), IoError> {
        Ok(())
    }
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A recorder that the test keeps a handle on after the driver took the transport.
type Tapped = Rc<RefCell<Recorder<DynPacket>>>;

struct Rec(Tapped);

impl PacketTransport for Rec {
    fn send(&mut self, frame: GatedFrame) -> Result<(), IoError> {
        self.0.borrow_mut().send(frame)
    }
    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>, IoError> {
        self.0.borrow_mut().recv(timeout, max_len)
    }
    fn now(&self) -> Millis {
        self.0.borrow().now()
    }
    fn apply(&mut self, control: rigpack_io::Control) -> Result<(), IoError> {
        self.0.borrow_mut().apply(control)
    }
    fn reset(&mut self) -> Result<(), IoError> {
        self.0.borrow_mut().reset()
    }
}

/// Every transport of the run is recorded, captured and logged.
struct Watched {
    radio: Rc<RefCell<FakeRadio>>,
    taps: Rc<RefCell<Vec<Tapped>>>,
    capture: Shared,
    log: EventLog<Shared>,
    opens: usize,
}

impl PacketOpener for Watched {
    fn open(&mut self) -> Result<Box<dyn PacketTransport>, IoError> {
        self.opens += 1;
        let link = RadioLink {
            radio: Rc::clone(&self.radio),
            pending: None,
            gone: false,
            now: 0,
        };
        let wired: Box<dyn PacketTransport> = Box::new(Tap::wire(
            DynPacket(Box::new(link)),
            &self.log,
            Kind::Packet,
        )?);
        let captured: Box<dyn PacketTransport> =
            Box::new(Tap::capture(DynPacket(wired), self.capture.clone()));
        let tap = Rc::new(RefCell::new(Tap::record(DynPacket(captured))));
        self.taps.borrow_mut().push(Rc::clone(&tap));
        Ok(Box::new(Rec(tap)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Run {
    Read,
    Plan,
    Live,
}

struct Out {
    json: String,
    transcript: Transcript,
    capture: String,
    wire: Vec<u8>,
    files: Vec<Vec<u8>>,
    driver_debug: String,
    held_after: String,
}

fn image() -> Vec<u8> {
    fs::read(root().join("toypacket/unlock/radio_locked.tpimg")).unwrap()
}

/// The field of the unlock frame for `secret`: four bytes padded with spaces.
fn padded(secret: &str) -> Vec<u8> {
    let mut v = secret.as_bytes().to_vec();
    v.resize(4, b' ');
    v
}

static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn run(secret: &str, what: Run) -> Out {
    run_with(secret, what, None)
}

/// A run against a locked radio that echoes the phrase in its unlock answer in the form `echo`, when there is one.
fn run_with(secret: &str, what: Run, echo: Option<Echo>) -> Out {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-redaction-it-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let locked = FakeRadio::new(image(), Who::Normal).locked(&padded(secret));
    let radio = Rc::new(RefCell::new(match echo {
        Some(echo) => locked.echoing(echo),
        None => locked,
    }));
    let capture = Shared::default();
    let wire = Shared::default();
    let mut opener = Watched {
        radio,
        taps: Rc::new(RefCell::new(Vec::new())),
        capture: capture.clone(),
        log: EventLog::create(wire.clone(), None).unwrap(),
        opens: 0,
    };
    let driver = Driver::<TpGate>::new(DriverOptions {
        live: what == Run::Live,
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .with_secret(SecretValue::new(secret));
    let driver_debug = format!("{driver:?}");
    let identity = identity(&image()).unwrap();
    let json = match what {
        Run::Read => driver
            .read_packets(&identity, &mut opener, &mut Quiet)
            .map(|r| rigpack_io::report::read_json(&r, &driver.take_events())),
        Run::Plan | Run::Live => driver
            .write_packets(image(), &mut opener, &mut Quiet)
            .map(|r| report_json(&r, &driver.take_events())),
    };
    let json = match json {
        Ok(v) => v.to_string(),
        Err(e) => panic!("{what:?}: {} {}", e, error_json(&e)),
    };
    let held_after = format!("{driver:?}");
    let mut transcript = Transcript::new(Kind::Packet, Vec::new());
    for tap in opener.taps.borrow().iter() {
        let t = tap.borrow().transcript(Kind::Packet);
        let base = transcript.events.len();
        transcript.events.extend(t.events);
        transcript
            .redactions
            .extend(t.redactions.into_iter().map(|r| Redaction {
                event: r.event + base,
                ..r
            }));
    }
    // the taps flush what they hold back at the end of the run
    drop(opener);
    let files = fs::read_dir(&dir)
        .unwrap()
        .map(|e| fs::read(e.unwrap().path()).unwrap())
        .collect();
    fs::remove_dir_all(&dir).unwrap();
    let capture = String::from_utf8(capture.0.borrow().clone()).unwrap();
    let wire = wire.0.borrow().clone();
    Out {
        json,
        transcript,
        capture,
        wire,
        files,
        driver_debug,
        held_after,
    }
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Every form of the secret an output could hold.
fn forms(secret: &str) -> Vec<Vec<u8>> {
    let hex: String = secret.bytes().map(|b| format!("{b:02x}")).collect();
    let field_hex: String = padded(secret).iter().map(|b| format!("{b:02x}")).collect();
    vec![
        secret.as_bytes().to_vec(),
        padded(secret),
        hex.to_uppercase().into_bytes(),
        hex.into_bytes(),
        field_hex.to_uppercase().into_bytes(),
        field_hex.into_bytes(),
        base64(secret.as_bytes()).into_bytes(),
    ]
}

fn holds(haystack: &[u8], forms: &[Vec<u8>]) -> bool {
    forms
        .iter()
        .any(|f| !f.is_empty() && haystack.windows(f.len()).any(|w| w == &f[..]))
}

const SECRETS: [&str; 2] = ["kx9", "Zq7m"];
const FRAME: [u8; 6] = [0xb1, 0x2a, 0x2a, 0x2a, 0x2a, 0x2a];

#[test]
fn no_output_of_a_read_a_dry_run_or_a_live_write_holds_the_secret_and_each_shows_the_unlock_frame()
{
    for what in [Run::Read, Run::Plan, Run::Live] {
        for secret in SECRETS {
            let o = run(secret, what);
            let f = forms(secret);
            let ctx = format!("{what:?} {secret}");
            // the secret is in no output ...
            assert!(!holds(o.json.as_bytes(), &f), "{ctx}: report");
            assert!(!holds(o.capture.as_bytes(), &f), "{ctx}: capture");
            assert!(!holds(&o.wire, &f), "{ctx}: wire log");
            assert!(
                !holds(o.transcript.to_json_string().as_bytes(), &f),
                "{ctx}: transcript"
            );
            assert!(
                !holds(o.driver_debug.as_bytes(), &f) && !holds(o.held_after.as_bytes(), &f),
                "{ctx}: debug"
            );
            for file in &o.files {
                assert!(!holds(file, &f), "{ctx}: backup folder");
            }
            // ... and every output shows that the unlock frame went out (a dry run opens no line: it only plans)
            if what == Run::Plan {
                assert!(
                    o.transcript.events.is_empty() && o.wire.len() < 200,
                    "{ctx}"
                );
                continue;
            }
            assert_eq!(
                o.transcript.events.first(),
                Some(&Event::Send(FRAME.to_vec())),
                "{ctx}"
            );
            assert_eq!(
                o.transcript
                    .redactions
                    .iter()
                    .filter(|r| r.kind == RedactionKind::Secret && r.key == "tp_phrase")
                    .count()
                    % 2,
                0,
                "{ctx}"
            );
            assert!(o.capture.contains("entry=cr_unlock"), "{ctx}");
            assert!(o.capture.contains("b12a2a2a2a2a path="), "{ctx}");
            let logged = rigpack_io_import(&o.wire);
            assert_eq!(
                logged.events.first(),
                Some(&Event::Send(FRAME.to_vec())),
                "{ctx}"
            );
            // the driver shows only that a secret is held, and holds none after the run
            assert!(
                o.driver_debug.contains("<held>"),
                "{ctx}: {}",
                o.driver_debug
            );
            assert!(o.held_after.contains("<none>"), "{ctx}: {}", o.held_after);
        }
    }
}

fn rigpack_io_import(wire: &[u8]) -> Transcript {
    // a wire log is a pcapng file, as a capture export is
    rigpack_io::pcapng::import(wire).unwrap().transcript
}

#[test]
fn the_reports_of_two_runs_with_different_secrets_are_equal() {
    for what in [Run::Read, Run::Plan, Run::Live] {
        let (a, b) = (run(SECRETS[0], what), run(SECRETS[1], what));
        let strip = |s: &str| -> serde_json::Value {
            let mut v: serde_json::Value = serde_json::from_str(s).unwrap();
            scrub(&mut v);
            v
        };
        assert_eq!(strip(&a.json), strip(&b.json), "{what:?}");
        assert_eq!(a.transcript, b.transcript, "{what:?}");
        assert_eq!(a.capture, b.capture, "{what:?}");
        assert_eq!(a.wire, b.wire, "{what:?}");
    }
}

/// Without the time and the backup file name fields.
fn scrub(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            m.retain(|k, _| {
                !(k.contains("time")
                    || k.contains("backup")
                    || k.contains("sidecar")
                    || k.contains("stored_payload")
                    || k == "path"
                    || k == "file")
            });
            m.values_mut().for_each(scrub);
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(scrub),
        _ => {}
    }
}

#[test]
fn a_capture_export_and_import_keep_the_secret_redactions_and_no_secret() {
    let o = run(SECRETS[1], Run::Read);
    assert!(o
        .transcript
        .redactions
        .iter()
        .any(|r| r.kind == RedactionKind::Secret));
    let bytes = rigpack_io::pcapng::export(&o.transcript);
    assert!(!holds(&bytes, &forms(SECRETS[1])));
    let back = rigpack_io_import(&bytes);
    assert_eq!(back, o.transcript);
}

#[test]
fn a_second_run_on_the_same_driver_without_a_secret_ends_with_secret_missing_before_any_frame() {
    let radio = Rc::new(RefCell::new(
        FakeRadio::new(image(), Who::Normal).locked(&padded(SECRETS[0])),
    ));
    let mut opener = Watched {
        radio: Rc::clone(&radio),
        taps: Rc::new(RefCell::new(Vec::new())),
        capture: Shared::default(),
        log: EventLog::create(Shared::default(), None).unwrap(),
        opens: 0,
    };
    let dir =
        std::env::temp_dir().join(format!("rigpack-redaction-it-{}-twice", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let driver = Driver::<TpGate>::new(DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .with_secret(SecretValue::new(SECRETS[0]));
    let id = identity(&image()).unwrap();
    driver.read_packets(&id, &mut opener, &mut Quiet).unwrap();
    let frames = radio.borrow().unlock_frames();
    assert_eq!(frames, 1);
    let e = driver
        .read_packets(&id, &mut opener, &mut Quiet)
        .unwrap_err();
    assert_eq!(e.code(), "secret-missing");
    assert_eq!(radio.borrow().unlock_frames(), frames, "no frame was sent");
    let text = format!("{e} {e:?} {}", error_json(&e));
    assert!(!holds(text.as_bytes(), &forms(SECRETS[0])), "{text}");
    fs::remove_dir_all(&dir).unwrap();
}

const ECHOES: [Echo; 2] = [Echo::Plain, Echo::Padded];

#[test]
fn a_radio_that_echoes_the_phrase_leaves_it_in_no_output_of_a_read_or_a_live_write() {
    for what in [Run::Read, Run::Live] {
        for echo in ECHOES {
            for secret in SECRETS {
                let o = run_with(secret, what, Some(echo));
                let f = forms(secret);
                let ctx = format!("{what:?} {echo:?} {secret}");
                assert!(!holds(o.json.as_bytes(), &f), "{ctx}: report");
                assert!(!holds(o.capture.as_bytes(), &f), "{ctx}: capture");
                assert!(!holds(&o.wire, &f), "{ctx}: wire log");
                assert!(
                    !holds(o.transcript.to_json_string().as_bytes(), &f),
                    "{ctx}: transcript"
                );
                assert!(!holds(o.driver_debug.as_bytes(), &f), "{ctx}: debug");
                for file in &o.files {
                    assert!(!holds(file, &f), "{ctx}: backup folder");
                }
                // the transcript names a secret redaction on a received event, and so does the wire log
                let on_received = |t: &Transcript| {
                    t.redactions.iter().any(|r| {
                        r.kind == RedactionKind::Secret
                            && r.key == "tp_phrase"
                            && matches!(t.events[r.event], Event::Recv { .. })
                    })
                };
                assert!(on_received(&o.transcript), "{ctx}: transcript redaction");
                assert!(
                    on_received(&rigpack_io_import(&o.wire)),
                    "{ctx}: wire redaction"
                );
                // the capture export keeps them and holds no form of the secret
                let bytes = rigpack_io::pcapng::export(&o.transcript);
                assert!(!holds(&bytes, &f), "{ctx}: export");
                assert_eq!(rigpack_io_import(&bytes), o.transcript, "{ctx}: import");
            }
        }
    }
}

#[test]
fn the_reports_of_two_echo_runs_with_different_secrets_are_equal() {
    for what in [Run::Read, Run::Live] {
        for echo in ECHOES {
            let (a, b) = (
                run_with(SECRETS[0], what, Some(echo)),
                run_with(SECRETS[1], what, Some(echo)),
            );
            let strip = |s: &str| -> serde_json::Value {
                let mut v: serde_json::Value = serde_json::from_str(s).unwrap();
                scrub(&mut v);
                v
            };
            assert_eq!(strip(&a.json), strip(&b.json), "{what:?} {echo:?}");
        }
    }
}

#[test]
fn a_radio_that_does_not_echo_leaves_the_received_events_as_they_came() {
    let o = run(SECRETS[1], Run::Read);
    assert!(o
        .transcript
        .redactions
        .iter()
        .filter(|r| r.kind == RedactionKind::Secret)
        .all(|r| matches!(o.transcript.events[r.event], Event::Send(_))));
}
