//! The session core driven by hand (SPEC G3, R10; ADR 0028): no transport, no file, no clock. A test-side hand answers
//! every step from the toyclone fake radio and records the steps in order.

use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::gate::TpGate;
use rigpack_proto::{DriverPack, GatePack, GatePath, Millis};

use super::step::{self, Core, Event, Output, Step};
use crate::tests::bench::{edited, held};
use crate::{Control, DriverError, DriverOptions, IoError};

/// The test-side answers: the fake radio, a virtual clock, the folder answer and the steps in order.
pub(super) struct Hand {
    pub(super) radio: FakeRadio,
    now: Millis,
    pending: Option<Vec<u8>>,
    folder: bool,
    pub(super) log: Vec<String>,
    pub(super) stored: Vec<(PathBuf, Vec<u8>)>,
}

impl Hand {
    pub(super) fn new() -> Hand {
        Hand {
            radio: FakeRadio::new(held()),
            now: 0,
            pending: None,
            folder: true,
            log: Vec::new(),
            stored: Vec::new(),
        }
    }

    pub(super) fn answer(&mut self, step: Step) -> Event {
        match step {
            Step::Folder(_) => {
                self.log.push("folder".into());
                Event::Folder {
                    usable: self.folder,
                }
            }
            Step::Open { .. } => {
                self.log.push("open".into());
                Event::Opened
            }
            Step::Sleep(ms) => {
                self.log.push(format!("sleep {ms}"));
                self.now += ms;
                Event::Slept
            }
            Step::Clock => {
                self.log.push("clock".into());
                Event::Tick { now: self.now }
            }
            Step::Send { frame, not_before } => {
                let path = match frame.path() {
                    GatePath::Read => "read",
                    GatePath::Write => "write",
                };
                self.log.push(format!("send {path} {}", frame.entry()));
                self.now = self.now.max(not_before);
                self.pending = self.radio.answer(frame.bytes());
                Event::Sent { now: self.now }
            }
            Step::Receive { deadline } => {
                self.log.push("receive".into());
                match self.pending.take() {
                    Some(bytes) => Event::Received {
                        bytes,
                        now: self.now,
                    },
                    None => {
                        self.now = self.now.max(deadline);
                        Event::Failed(IoError::Timeout)
                    }
                }
            }
            Step::Map(_) => {
                self.log.push("map".into());
                Event::Requests(Vec::new())
            }
            Step::Control(control) => {
                self.log.push("control".into());
                if let Control::Line(settings) = control.into_control() {
                    self.radio.set_line_rate(settings.rate);
                }
                Event::Applied
            }
            Step::Vendor(request) => {
                self.log.push(format!("vendor {}", request.entry()));
                Event::Applied
            }
            Step::Store { path, bytes } => {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let kind = name.rsplit('.').next().unwrap().to_string();
                self.log.push(format!("store {kind}"));
                self.stored.push((path, bytes));
                Event::Stored
            }
            Step::Progress(p) => {
                self.log.push(format!("progress {}", p.session));
                Event::Noted
            }
        }
    }

    /// Drive `core` to its end.
    pub(super) fn drive<T>(&mut self, core: &mut Core<'_, T>) -> Result<T, DriverError> {
        let mut output = core.start();
        loop {
            match output {
                Output::End(result) => return result,
                Output::Step(step) => output = core.step(self.answer(step)),
            }
        }
    }
}

fn tc1a() -> rigpack_proto::Identity {
    TcGate::identity(&held()).unwrap()
}

pub(super) fn live(dir: &Path) -> DriverOptions {
    DriverOptions {
        live: true,
        backup_dir: Some(dir.to_path_buf()),
        ..DriverOptions::default()
    }
}

/// The labels of a read session of the toyclone image after `open`, with its progress named `name`.
fn read_session(name: &str) -> Vec<String> {
    let mut v: Vec<String> = ["clock", "map", "control", "send read rd_ident", "receive"]
        .map(String::from)
        .to_vec();
    for _ in 0..7 {
        v.extend([
            "send read rd_block".to_string(),
            "receive".to_string(),
            format!("progress {name}"),
        ]);
    }
    v
}

/// The labels of a live-get or live-set session of one key after `open`.
fn live_session(send: &str, name: &str) -> Vec<String> {
    ["clock", "map", "control", send, "receive"]
        .map(String::from)
        .into_iter()
        .chain([format!("progress {name}")])
        .collect()
}

fn labels(parts: &[&[String]]) -> Vec<String> {
    parts.concat()
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn an_identify_driven_by_hand_emits_its_steps_in_order() {
    let mut h = Hand::new();
    let id = h.drive(&mut step::identify::<TcGate>()).unwrap();
    assert_eq!(id.model, "TC1A");
    assert_eq!(
        h.log,
        [
            "open",
            "clock",
            "map",
            "control",
            "send read rd_ident",
            "receive"
        ]
    );
    assert!(h.stored.is_empty());
}

#[test]
fn a_read_driven_by_hand_emits_its_steps_in_order_and_stores_the_backup_files() {
    let mut h = Hand::new();
    let dir = Path::new("/nowhere/at/all");
    let r = h
        .drive(&mut step::read::<TcGate>(&live(dir), &tc1a()))
        .unwrap();
    assert_eq!(
        h.log,
        labels(&[
            &s(&["folder", "open"]),
            &read_session("read"),
            &s(&["store img", "store json"]),
        ])
    );
    let sha = rigpack_codec::format::walker::sha256_hex(&held());
    assert_eq!(r.image, held());
    assert_eq!(r.sha256, sha);
    assert_eq!(r.backup, dir.join(format!("{}-{sha}.img", TcGate::ID)));
    assert_eq!(h.stored[0], (r.backup.clone(), held()));
    assert_eq!(h.stored[1].0, r.sidecar);
    let meta: serde_json::Value = serde_json::from_slice(&h.stored[1].1).unwrap();
    assert_eq!(meta["sha256"], serde_json::json!(sha));
    assert_eq!(meta["size"], serde_json::json!(held().len()));
}

#[test]
fn a_live_set_driven_by_hand_stores_the_backup_and_the_record_before_any_write_path_frame() {
    let mut h = Hand::new();
    let pairs = [("volume", serde_json::json!(7))];
    let dir = Path::new("/nowhere");
    let r = h
        .drive(&mut step::live_set::<TcGate>(&live(dir), &tc1a(), &pairs))
        .unwrap();
    assert!(matches!(r, super::LiveReport::Set(_)));
    assert_eq!(
        h.log,
        labels(&[
            &s(&["folder", "open"]),
            &read_session("backup"),
            &s(&["store img", "store json", "open"]),
            &live_session("send read rd_live_get", "live-get"),
            &s(&["store json", "open"]),
            &live_session("send write wr_volume", "live-set"),
            &s(&["open"]),
            &live_session("send read rd_live_get", "live-read-back"),
        ])
    );
    assert_eq!(h.radio.live_value("volume"), Some("7"));
}

#[test]
fn the_other_entries_run_on_the_core_too() {
    // a dry run asks for nothing but the folder
    let mut h = Hand::new();
    let options = DriverOptions {
        backup_dir: Some(PathBuf::from("/f")),
        ..DriverOptions::default()
    };
    let r = h
        .drive(&mut step::write::<TcGate>(&options, held()))
        .unwrap();
    assert!(matches!(r, super::Report::DryRun(_)));
    assert_eq!(h.log, ["folder"]);
    let mut h = Hand::new();
    // the packet write takes the receive size first, then checks the image (a toyclone image is unknown here)
    let e = h
        .drive(&mut step::write_packets::<TpGate>(&options, held()))
        .unwrap_err();
    assert_eq!(e.code(), "image-unknown", "{e}");
    assert!(h.log.is_empty());
    // the packet entries of a pack with usb settings: the receive size goes with every open
    let mut h = Hand::new();
    assert_eq!(
        h.drive(&mut step::identify_packets::<TcGate>())
            .unwrap()
            .model,
        "TC1A"
    );
    let r = h
        .drive(&mut step::read_packets::<TcGate>(&options, &tc1a()))
        .unwrap();
    assert_eq!(r.image, held());
    let mut core = step::identify_packets::<TcGate>();
    assert!(matches!(core.start(), Output::Step(Step::Open { receive: Some(n) }) if n > 0));
    // a live get and the rate search
    let mut h = Hand::new();
    let got = h
        .drive(&mut step::live_get::<TcGate>(&tc1a(), &["squelch"]))
        .unwrap();
    assert_eq!(
        got.values,
        vec![("squelch".to_string(), serde_json::json!(2))]
    );
    let mut h = Hand::new();
    let found = h.drive(&mut step::search_rate::<TcGate>()).unwrap();
    assert_eq!((found.rate, found.candidate, found.attempt), (19200, 1, 1));
    assert_eq!(h.log[..3], ["open", "map", "control"]);
}

#[test]
fn an_event_that_does_not_answer_the_pending_step_ends_the_run_with_io() {
    // before the first output, and after it
    let mut core = step::identify::<TcGate>();
    assert!(matches!(
        core.step(Event::Opened),
        Output::End(Err(DriverError::Io(_)))
    ));
    let mut core = step::identify::<TcGate>();
    assert!(matches!(core.start(), Output::Step(Step::Open { .. })));
    assert!(matches!(core.start(), Output::End(Err(DriverError::Io(_)))));
    // after its end the core emits nothing more
    for event in [Event::Opened, Event::Noted] {
        match core.step(event) {
            Output::End(Err(e)) => assert_eq!(e.code(), "io"),
            other => panic!("{other:?}"),
        }
    }
}

/// Drive `core` by hand until `at` matches a step, answer that step with `wrong`, and return the end.
fn wrong_at<T: std::fmt::Debug>(
    mut core: Core<'_, T>,
    hand: &mut Hand,
    at: fn(&Step) -> bool,
    wrong: Event,
) -> DriverError {
    let mut output = core.start();
    loop {
        match output {
            Output::Step(step) if at(&step) => break,
            Output::Step(step) => output = core.step(hand.answer(step)),
            Output::End(end) => panic!("ended before the step: {end:?}"),
        }
    }
    let e = match core.step(wrong) {
        Output::End(Err(e)) => e,
        other => panic!("{other:?}"),
    };
    assert!(matches!(
        core.step(Event::Noted),
        Output::End(Err(DriverError::Io(_)))
    ));
    e
}

#[test]
fn every_step_refuses_an_answer_of_another_step() {
    let dir = Path::new("/f");
    let backup = Some(dir.to_path_buf());
    let all = DriverOptions {
        live: true,
        backup_dir: backup,
        reconnect_attempts: 2,
        reconnect_delay_ms: 5,
        all_blocks: true,
        sources: None,
        allow_unverified: false,
        clone: false,
        allow_secret_change: false,
        operator_values: Default::default(),
        expected_plan: None,
    };
    let cases: Vec<(&str, DriverError)> = vec![
        (
            "folder",
            wrong_at(
                step::read::<TcGate>(&all, &tc1a()),
                &mut Hand::new(),
                |s| matches!(s, Step::Folder(_)),
                Event::Opened,
            ),
        ),
        (
            "open",
            wrong_at(
                step::identify::<TcGate>(),
                &mut Hand::new(),
                |s| matches!(s, Step::Open { .. }),
                Event::Slept,
            ),
        ),
        (
            "clock",
            wrong_at(
                step::identify::<TcGate>(),
                &mut Hand::new(),
                |s| matches!(s, Step::Clock),
                Event::Opened,
            ),
        ),
        (
            "store",
            wrong_at(
                step::read::<TcGate>(&all, &tc1a()),
                &mut Hand::new(),
                |s| matches!(s, Step::Store { .. }),
                Event::Applied,
            ),
        ),
        (
            "map",
            wrong_at(
                step::search_rate::<TcGate>(),
                &mut Hand::new(),
                |s| matches!(s, Step::Map(_)),
                Event::Stored,
            ),
        ),
        (
            "control",
            wrong_at(
                step::search_rate::<TcGate>(),
                &mut Hand::new(),
                |s| matches!(s, Step::Control(_)),
                Event::Stored,
            ),
        ),
        (
            "sleep",
            wrong_at(
                step::write::<TcGate>(&all, held()),
                &mut Hand::new(),
                |s| matches!(s, Step::Sleep(_)),
                Event::Opened,
            ),
        ),
    ];
    for (name, e) in cases {
        assert_eq!(e.code(), "io", "{name}: {e}");
        assert!(e.to_string().contains("does not answer"), "{name}: {e}");
    }
    // the reconnect attempt: an answer that is neither an open nor a failure
    let mut h = Hand::new();
    let mut core = step::write::<TcGate>(&all, held());
    let mut output = core.start();
    let mut slept = false;
    let e = loop {
        match output {
            Output::Step(Step::Sleep(ms)) => {
                slept = true;
                output = core.step(h.answer(Step::Sleep(ms)));
            }
            Output::Step(Step::Open { .. }) if slept => match core.step(Event::Slept) {
                Output::End(Err(e)) => break e,
                other => panic!("{other:?}"),
            },
            Output::Step(step) => output = core.step(h.answer(step)),
            Output::End(end) => panic!("{end:?}"),
        }
    };
    assert_eq!(e.code(), "io", "{e}");
}

#[test]
fn a_disconnect_event_counts_as_a_failed_link() {
    let mut core = step::identify::<TcGate>();
    assert!(matches!(core.start(), Output::Step(Step::Open { .. })));
    match core.step(Event::Disconnected) {
        Output::End(Err(DriverError::Io(IoError::Disconnected))) => {}
        other => panic!("{other:?}"),
    }
}

/// Drive a live write by hand until its first store; return the core, the hand and the store step.
fn until_store(options: &DriverOptions, nth: usize) -> (Core<'static, super::Report>, Hand) {
    let mut h = Hand::new();
    let mut core = step::write::<TcGate>(options, edited());
    let mut output = core.start();
    let mut seen = 0;
    loop {
        match output {
            Output::Step(Step::Store { .. }) if seen == nth => return (core, h),
            Output::Step(step) => {
                seen += usize::from(matches!(step, Step::Store { .. }));
                output = core.step(h.answer(step));
            }
            Output::End(end) => panic!("{end:?}"),
        }
    }
}

#[test]
fn no_write_path_frame_comes_before_both_backup_files_are_confirmed() {
    let options = live(Path::new("/f"));
    for nth in [0, 1] {
        // withheld: up to the pending store, every frame was on the read path
        let (_, h) = until_store(&options, nth);
        assert!(h.log.iter().any(|l| l.starts_with("send read")));
        assert!(
            !h.log.iter().any(|l| l.starts_with("send write")),
            "{:?}",
            h.log
        );
        // a store failure instead: the run ends with the backup code, and nothing more is emitted
        for (failure, code) in [
            (
                super::step::StoreFailure::Different,
                "backup-exists-different",
            ),
            (
                super::step::StoreFailure::Io(std::io::Error::other("full")),
                "backup-io",
            ),
        ] {
            let (mut core, _) = until_store(&options, nth);
            match core.step(Event::StoreFailed(failure)) {
                Output::End(Err(e)) => assert_eq!(e.code(), code, "{e}"),
                other => panic!("{other:?}"),
            }
            assert!(matches!(core.step(Event::Stored), Output::End(Err(_))));
        }
    }
    // confirmed: the write-path frames follow the second store
    let (mut core, mut h) = until_store(&options, 1);
    let stores = h.log.len();
    let mut output = core.step(Event::Stored);
    let r = loop {
        match output {
            Output::Step(step) => output = core.step(h.answer(step)),
            Output::End(end) => break end,
        }
    };
    assert!(matches!(r, Ok(super::Report::Written(_))), "{r:?}");
    let first_write = h
        .log
        .iter()
        .position(|l| l.starts_with("send write"))
        .unwrap();
    assert!(first_write > stores);
}

#[test]
fn an_unusable_backup_folder_ends_the_run_before_any_open() {
    let options = live(Path::new("/f"));
    let pairs = [("volume", serde_json::json!(7))];
    let mut h = Hand::new();
    h.folder = false;
    let errors = [
        h.drive(&mut step::write::<TcGate>(&options, edited()))
            .unwrap_err(),
        h.drive(&mut step::read::<TcGate>(&options, &tc1a()))
            .unwrap_err(),
        h.drive(&mut step::live_set::<TcGate>(&options, &tc1a(), &pairs))
            .unwrap_err(),
    ];
    for e in errors {
        assert_eq!(e.code(), "backup-dir-missing", "{e}");
    }
    assert_eq!(h.log, ["folder", "folder", "folder"]);
}

/// A machine that answers with the batches of its script, in order, and a disconnect with `on_disconnect`.
struct Scripted {
    batches: std::collections::VecDeque<Vec<rigpack_proto::Action>>,
    on_disconnect: Vec<rigpack_proto::Action>,
}

impl Scripted {
    fn new(
        batches: Vec<Vec<rigpack_proto::Action>>,
        on_disconnect: Vec<rigpack_proto::Action>,
    ) -> Scripted {
        Scripted {
            batches: batches.into(),
            on_disconnect,
        }
    }

    fn next(&mut self) -> Vec<rigpack_proto::Action> {
        self.batches.pop_front().unwrap_or_default()
    }
}

impl rigpack_proto::Machine for Scripted {
    fn start(&mut self, _: Millis) -> Vec<rigpack_proto::Action> {
        self.next()
    }
    fn feed(&mut self, _: &[u8], _: Millis) -> Vec<rigpack_proto::Action> {
        self.next()
    }
    fn tick(&mut self, _: Millis) -> Vec<rigpack_proto::Action> {
        self.next()
    }
    fn disconnected(&mut self) -> Vec<rigpack_proto::Action> {
        self.on_disconnect.clone()
    }
}

/// The toyclone line settings at its declared rate, or at `rate`.
fn line(rate: Option<u32>) -> rigpack_proto::TransportSettings {
    let declared = super::rules::protocol_of(TcGate::PROTOCOL)
        .unwrap()
        .transport
        .unwrap();
    rigpack_proto::TransportSettings {
        rate: rate.unwrap_or(declared.rate),
        ..declared
    }
}

const ASK: &[u8] = b"TC?\r\n";

/// The outputs of a read-path session of `machine`, answered by hand with `answer`, to its end.
fn session_outputs(
    machine: &mut Scripted,
    path: super::SessionPath<'_>,
    mut answer: impl FnMut(&Step) -> Event,
) -> (Vec<String>, Result<super::SessionEnd, DriverError>) {
    let mut core = step::session::<TcGate>("test", path, &tc1a(), machine);
    let mut log = Vec::new();
    let mut output = core.start();
    loop {
        match output {
            Output::Step(step) => {
                log.push(
                    format!("{step:?}")
                        .split([' ', '(', '{'])
                        .next()
                        .unwrap()
                        .to_string(),
                );
                output = core.step(answer(&step));
            }
            Output::End(end) => return (log, end),
        }
    }
}

fn tick(_: &Step) -> Event {
    Event::Tick { now: 0 }
}

#[test]
fn a_refused_frame_vendor_request_or_rate_ends_the_session_before_anything_of_its_batch() {
    use rigpack_proto::Action::{Configure, Send, Wait};
    // a refused frame after an admitted one: neither is emitted
    let mut m = Scripted::new(
        vec![vec![Send(ASK.to_vec()), Send(b"ZZ\r\n".to_vec()), Wait(5)]],
        vec![],
    );
    let (log, end) = session_outputs(&mut m, super::SessionPath::Read, tick);
    assert_eq!(end.unwrap_err().code(), "gate-refused");
    assert_eq!(log, ["Clock"]);
    // an undeclared rate: nothing of the batch, not even the frame before it
    let mut m = Scripted::new(
        vec![vec![
            Send(ASK.to_vec()),
            Configure(line(Some(12345))),
            Wait(5),
        ]],
        vec![],
    );
    let (log, end) = session_outputs(&mut m, super::SessionPath::Read, tick);
    assert_eq!(end.unwrap_err().code(), "configure-rate");
    assert_eq!(log, ["Clock"]);
    // a vendor request of the line setting that the gate refuses: nothing of the batch is emitted
    let mut m = Scripted::new(
        vec![vec![Configure(line(None)), Send(ASK.to_vec()), Wait(5)]],
        vec![],
    );
    let (log, end) = session_outputs(&mut m, super::SessionPath::Read, |step| match step {
        Step::Map(_) => {
            Event::Requests(vec![rigpack_proto::VendorRequest::out(0xee, 1, 2, vec![3])])
        }
        _ => Event::Tick { now: 0 },
    });
    assert_eq!(end.unwrap_err().code(), "gate-refused");
    assert_eq!(log, ["Clock", "Map"]);
}

#[test]
fn after_a_disconnect_no_frame_follows_and_the_codes_stay() {
    use rigpack_proto::Action::{Send, Wait};
    let failure = rigpack_proto::Failure {
        reason: rigpack_proto::Reason::Disconnected,
        step: "s".into(),
        address: None,
        key: None,
    };
    let batch = || {
        vec![
            vec![Send(ASK.to_vec()), Wait(5)],
            vec![Send(ASK.to_vec()), Wait(9)],
        ]
    };
    let on_send = |step: &Step| match step {
        Step::Clock => Event::Tick { now: 0 },
        _ => Event::Disconnected,
    };
    // the read path: a machine that answers with its failure, and one that answers with frames
    let mut m = Scripted::new(
        batch(),
        vec![rigpack_proto::Action::Failed(failure.clone())],
    );
    let (log, end) = session_outputs(&mut m, super::SessionPath::Read, on_send);
    assert_eq!(end.unwrap_err().code(), "machine-failed");
    assert_eq!(log, ["Clock", "Send"]);
    let mut m = Scripted::new(batch(), vec![Send(ASK.to_vec()), Wait(1)]);
    let (log, end) = session_outputs(&mut m, super::SessionPath::Read, on_send);
    assert_eq!(end.unwrap_err().code(), "send-after-disconnect");
    assert_eq!(log, ["Clock", "Send"]);
    // the write path, with a backup the core saved (answered by hand, no file)
    let mut h = Hand::new();
    let saved = h
        .drive(&mut Core::new(super::flow::save(
            Path::new("/f"),
            TcGate::ID,
            &tc1a(),
            &held(),
        )))
        .unwrap();
    assert_eq!(h.log, ["store img", "store json"]);
    let mut m = Scripted::new(batch(), vec![Send(ASK.to_vec()), Wait(1)]);
    let (log, end) = session_outputs(
        &mut m,
        super::SessionPath::Write(&saved),
        |step| match step {
            Step::Receive { .. } => Event::Disconnected,
            Step::Send { .. } => Event::Sent { now: 1 },
            _ => Event::Tick { now: 0 },
        },
    );
    assert_eq!(end.unwrap_err().code(), "write-disconnected");
    assert_eq!(log, ["Clock", "Send", "Receive"]);
}

#[test]
fn the_core_files_use_no_file_thread_wall_clock_or_transport() {
    let core = [
        ("step.rs", include_str!("step.rs")),
        ("flow.rs", include_str!("flow.rs")),
        ("exchange.rs", include_str!("exchange.rs")),
        ("rules.rs", include_str!("rules.rs")),
        ("readback.rs", include_str!("readback.rs")),
    ];
    let words = [
        "std::fs",
        "std::thread",
        "std::time",
        "StreamTransport",
        "PacketTransport",
        "Opener",
        "SessionLink",
    ];
    for (file, text) in core {
        for word in words {
            assert!(!text.contains(word), "{file} names {word}");
        }
    }
}

#[test]
fn a_failed_mapping_of_a_candidate_line_ends_the_rate_search_with_io() {
    let mut h = Hand::new();
    let mut core = step::search_rate::<TcGate>();
    let mut output = core.start();
    let e = loop {
        match output {
            Output::Step(Step::Map(_)) => {
                match core.step(Event::Failed(IoError::Unsupported("map".into()))) {
                    Output::End(Err(e)) => break e,
                    other => panic!("{other:?}"),
                }
            }
            Output::Step(step) => output = core.step(h.answer(step)),
            Output::End(end) => panic!("{end:?}"),
        }
    };
    assert_eq!(e.code(), "io", "{e}");
    assert_eq!(h.log, ["open"]);
}

#[test]
fn the_reconnect_pump_hands_back_the_link_it_opened() {
    let bench = crate::tests::bench::Bench::new(FakeRadio::new(held()));
    let mut opener = bench.clone();
    let mut clock = bench.clock();
    let (link, attempt) = super::session::reconnect(&mut opener, &mut clock, 3, 100).unwrap();
    assert_eq!(attempt, 1);
    assert_eq!(bench.opens().len(), 1);
    drop(link);
}

/// A gate that hands every action back unchanged, as `Other`; its vendor decisions are the toyclone gate's.
struct AsOther(super::GateFn);

impl super::exchange::PathGate for AsOther {
    fn actions(
        &self,
        actions: Vec<rigpack_proto::Action>,
    ) -> Result<Vec<rigpack_proto::GatedAction>, rigpack_proto::Refusal> {
        Ok(actions
            .into_iter()
            .map(rigpack_proto::GatedAction::Other)
            .collect())
    }

    fn vendor(
        &self,
        request: &rigpack_proto::VendorRequest,
    ) -> Result<rigpack_proto::GatedVendorRequest, rigpack_proto::Refusal> {
        self.0.vendor(request)
    }
}

#[test]
fn an_action_that_is_not_a_gated_frame_is_never_sent() {
    use rigpack_proto::Action::{Done, Send, Wait};
    let pack = super::Driver::<TcGate>::fns();
    let real = (pack.gate)(GatePath::Read, &tc1a(), &[]).unwrap();
    let request = rigpack_proto::VendorRequest::out(0xee, 1, 2, vec![3]);
    let gate = AsOther(real);
    assert!(super::exchange::PathGate::vendor(&gate, &request).is_err());
    let mut m = Scripted::new(
        vec![
            vec![Send(ASK.to_vec()), Wait(5)],
            vec![Done(rigpack_proto::Outcome::Completed)],
        ],
        vec![],
    );
    let exchange = super::exchange::Exchange::new(super::exchange::Setup {
        pack,
        name: "test",
        path: GatePath::Read,
        digest: String::new(),
        identity: tc1a(),
        machine: super::exchange::Held::Lent(&mut m),
        gate: Box::new(gate),
        rates: Vec::new(),
        probe: false,
        served: None,
        subscribe: false,
        unlock: None,
    });
    let mut core = Core::new(Box::new(exchange));
    let mut log = Vec::new();
    let mut output = core.start();
    let end = loop {
        match output {
            Output::Step(step) => {
                log.push(format!("{step:?}"));
                output = core.step(match step {
                    Step::Clock => Event::Tick { now: 0 },
                    _ => Event::Received {
                        bytes: vec![1],
                        now: 1,
                    },
                });
            }
            Output::End(end) => break end.unwrap(),
        }
    };
    assert_eq!(log, ["Clock", "Receive { deadline: 5 }"]);
    assert_eq!(end.frames, 0);
}

// ------------------------------------------------------------------ the interruptible cores (ADR 0033 WP14)

/// Drive `core` to its end, answering the `nth` progress step (from 1) with `interrupted` and every other step as
/// [`Hand::answer`] does. `nth == 0` never interrupts.
fn drive_interrupting<T>(
    h: &mut Hand,
    core: &mut Core<'_, T>,
    nth: usize,
) -> Result<T, DriverError> {
    let mut seen = 0;
    let mut output = core.start();
    loop {
        match output {
            Output::End(result) => return result,
            Output::Step(Step::Progress(p)) => {
                seen += 1;
                h.log.push(format!("progress {}", p.session));
                output = core.step(match seen == nth {
                    true => Event::Interrupted,
                    false => Event::Noted,
                });
            }
            Output::Step(step) => output = core.step(h.answer(step)),
        }
    }
}

fn read_cores(options: &DriverOptions) -> Vec<(Core<'static, super::ReadImage>, bool)> {
    use rigpack_proto::ReadMode::Plan;
    vec![
        (step::read_with::<TcGate>(options, &tc1a(), Plan), false),
        (
            step::read_with_interruptible::<TcGate>(options, &tc1a(), Plan),
            true,
        ),
        (
            step::read_packets_with::<TcGate>(options, &tc1a(), Plan),
            false,
        ),
        (
            step::read_packets_with_interruptible::<TcGate>(options, &tc1a(), Plan),
            true,
        ),
    ]
}

fn write_cores(options: &DriverOptions) -> Vec<(Core<'static, super::Report>, bool)> {
    vec![
        (
            step::write_variant::<TcGate>(options, false, edited()),
            false,
        ),
        (
            step::write_variant_interruptible::<TcGate>(options, false, edited()),
            true,
        ),
        (
            step::write_packets_variant::<TcGate>(options, false, edited()),
            false,
        ),
        (
            step::write_packets_variant_interruptible::<TcGate>(options, false, edited()),
            true,
        ),
    ]
}

#[test]
fn the_interruptible_cores_run_as_their_plain_twins_when_nothing_interrupts() {
    let options = live(Path::new("/nowhere"));
    let mut reads = Vec::new();
    for (mut core, _) in read_cores(&options) {
        let mut h = Hand::new();
        let r = h.drive(&mut core).unwrap();
        reads.push((h.log, h.stored, r.image, r.sha256));
    }
    assert_eq!(reads[0], reads[1]);
    assert_eq!(reads[2], reads[3]);
    assert_eq!(reads[0].2, held());
    let mut writes = Vec::new();
    for (mut core, _) in write_cores(&options) {
        let mut h = Hand::new();
        let r = h.drive(&mut core).unwrap();
        assert!(matches!(r, super::Report::Written(_)), "{r:?}");
        writes.push((h.log, h.stored, h.radio.image().to_vec()));
    }
    // the interruptible write asks the handle once more after its compare: one more progress step, no frame
    for (plain, interruptible) in [(0, 1), (2, 3)] {
        let mut want = writes[plain].clone();
        want.0.push("progress read-back".to_string());
        assert_eq!(writes[interruptible], want);
    }
    assert_eq!(writes[0].2, edited());
    assert!(writes[0].0.iter().any(|l| l.starts_with("send write")));
}

#[test]
fn an_interrupted_answer_ends_an_interruptible_core_and_a_plain_core_reads_it_as_noted() {
    let options = live(Path::new("/nowhere"));
    // a read: the interruptible core ends at its first progress step and stores nothing
    for (mut core, interruptible) in read_cores(&options) {
        let mut h = Hand::new();
        let r = drive_interrupting(&mut h, &mut core, 1);
        match interruptible {
            true => {
                let e = r.unwrap_err();
                assert!(matches!(e, DriverError::Interrupted), "{e:?}");
                assert_eq!((e.code(), e.leave()), ("interrupted", None));
                assert_eq!(h.log.last().unwrap(), "progress read");
                assert!(h.stored.is_empty());
            }
            false => {
                assert_eq!(r.unwrap().image, held());
                assert_eq!(h.stored.len(), 2);
            }
        }
    }
    // a write: interrupted at the first progress step of the write session, after the backup was stored; the
    // write-path frames of that batch stop and no read-back runs
    let backup_progress = read_session("backup")
        .iter()
        .filter(|l| l.starts_with("progress"))
        .count();
    for (mut core, interruptible) in write_cores(&options) {
        let mut h = Hand::new();
        let r = drive_interrupting(&mut h, &mut core, backup_progress + 1);
        match interruptible {
            true => {
                let e = r.unwrap_err();
                assert!(matches!(e, DriverError::Interrupted), "{e:?}");
                assert_eq!(e.leave(), None);
                let at = h.log.iter().position(|l| l == "store json").unwrap();
                let first_write = h
                    .log
                    .iter()
                    .position(|l| l.starts_with("send write"))
                    .unwrap();
                assert!(at < first_write);
                assert!(h.log.last().unwrap().starts_with("progress"));
                assert!(!h.log.iter().any(|l| l == "progress read-back"));
                assert_ne!(h.radio.image(), &edited()[..]);
            }
            false => {
                assert!(matches!(r.unwrap(), super::Report::Written(_)));
                assert_eq!(h.radio.image(), &edited()[..]);
            }
        }
    }
}

/// Drive `core` to its end, answering every progress step from the `nth` (from 1) on with `interrupted`: the handle
/// stays raised, as a caller's does. `nth == 0` never interrupts.
fn drive_raised_from<T>(
    h: &mut Hand,
    core: &mut Core<'_, T>,
    nth: usize,
) -> Result<T, DriverError> {
    let mut seen = 0;
    let mut output = core.start();
    loop {
        match output {
            Output::End(result) => return result,
            Output::Step(Step::Progress(p)) => {
                seen += 1;
                h.log.push(format!("progress {}", p.session));
                output = core.step(match nth > 0 && seen >= nth {
                    true => Event::Interrupted,
                    false => Event::Noted,
                });
            }
            Output::Step(step) => output = core.step(h.answer(step)),
        }
    }
}

/// The progress steps of an interruptible write core that nothing interrupts, and the index (from 1) of the last one of
/// its write session: the first progress point after its last write frame.
fn after_last_write(options: &DriverOptions, n: usize) -> (usize, usize) {
    let mut h = Hand::new();
    let mut core = write_cores(options).swap_remove(n).0;
    h.drive(&mut core).unwrap();
    let progress: Vec<usize> = h
        .log
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("progress"))
        .map(|(i, _)| i)
        .collect();
    let last_write = h
        .log
        .iter()
        .rposition(|l| l.starts_with("send write"))
        .unwrap();
    let first_after = progress.iter().position(|&i| i > last_write).unwrap() + 1;
    (progress.len(), first_after)
}

#[test]
fn an_interruptible_write_reads_back_a_sent_write_before_it_ends_with_interrupted() {
    let options = live(Path::new("/nowhere"));
    for n in [1, 3] {
        let (total, first_after) = after_last_write(&options, n);
        // raised from the first progress point after the last write frame, or from the last progress of the write
        // session (after its last block's answer, before its end frame): the read-back runs in full and is compared
        for from in [first_after - 1, first_after] {
            let mut h = Hand::new();
            let mut core = write_cores(&options).swap_remove(n).0;
            let e = drive_raised_from(&mut h, &mut core, from).unwrap_err();
            assert!(matches!(e, DriverError::Interrupted), "{e:?}");
            assert_eq!(e.leave(), None);
            assert_eq!(h.radio.image(), &edited()[..]);
            let opens = h.log.iter().filter(|l| *l == "open").count();
            assert_eq!(opens, 3, "backup, write, read-back");
            let read_back = h.log.iter().rposition(|l| l == "open").unwrap();
            assert_eq!(
                h.log[read_back + 1..]
                    .iter()
                    .filter(|l| l.starts_with("send"))
                    .count(),
                8
            );
            assert_eq!(h.log.last().unwrap(), "progress read-back");
            assert_eq!(
                h.log.iter().filter(|l| l.starts_with("progress")).count(),
                total
            );
        }
        // raised before the last block's answer: no read-back runs and the radio installs nothing
        let mut h = Hand::new();
        let mut core = write_cores(&options).swap_remove(n).0;
        let e = drive_raised_from(&mut h, &mut core, first_after - 2).unwrap_err();
        assert!(matches!(e, DriverError::Interrupted), "{e:?}");
        assert_eq!(h.log.iter().filter(|l| *l == "open").count(), 2);
        assert_ne!(h.radio.image(), &edited()[..]);
    }
}

#[test]
fn a_failed_compare_keeps_its_code_when_the_handle_is_raised_after_the_last_write_frame() {
    let options = live(Path::new("/nowhere"));
    let (_, first_after) = after_last_write(&options, 1);
    let mut h = Hand::new();
    h.radio = FakeRadio::new(held()).corrupt_after_write(300);
    let mut core = write_cores(&options).swap_remove(1).0;
    let e = drive_raised_from(&mut h, &mut core, first_after).unwrap_err();
    assert_eq!(e.code(), "readback-mismatch", "{e}");
    assert_eq!(h.log.iter().filter(|l| *l == "open").count(), 3);
}

#[test]
fn the_interruptible_identify_cores_end_with_interrupted_and_return_no_identity() {
    let mut plain = Hand::new();
    let want = plain.drive(&mut step::identify::<TcGate>()).unwrap();
    // never raised: the same identity and the same steps, with the one interrupt point after the session
    let mut h = Hand::new();
    let got = h
        .drive(&mut step::identify_interruptible::<TcGate>())
        .unwrap();
    assert_eq!(got, want);
    let mut steps = plain.log.clone();
    steps.push("progress identify".to_string());
    assert_eq!(h.log, steps);
    // raised: the same frames, then `interrupted` and no identity
    let mut h = Hand::new();
    let e =
        drive_raised_from(&mut h, &mut step::identify_interruptible::<TcGate>(), 1).unwrap_err();
    assert!(matches!(e, DriverError::Interrupted), "{e:?}");
    assert_eq!(h.log, steps);
    // a plain identify reads a raised handle as noted
    let mut h = Hand::new();
    assert_eq!(
        drive_raised_from(&mut h, &mut step::identify::<TcGate>(), 1).unwrap(),
        want
    );
    // the packet cores: the same steps, with the one interrupt point after the session
    let mut plain = Hand::new();
    let want = plain
        .drive(&mut step::identify_packets::<TcGate>())
        .unwrap();
    let mut h = Hand::new();
    let e = drive_raised_from(
        &mut h,
        &mut step::identify_packets_interruptible::<TcGate>(),
        1,
    )
    .unwrap_err();
    assert!(matches!(e, DriverError::Interrupted), "{e:?}");
    let mut steps = plain.log.clone();
    steps.push("progress identify".to_string());
    assert_eq!(h.log, steps);
    let mut h = Hand::new();
    assert_eq!(
        h.drive(&mut step::identify_packets_interruptible::<TcGate>())
            .unwrap(),
        want
    );
}

#[test]
fn the_interrupt_point_after_a_session_takes_only_a_progress_answer() {
    let mut h = Hand::new();
    let mut core = step::identify_interruptible::<TcGate>();
    let mut output = core.start();
    let result = loop {
        output = match output {
            Output::End(result) => break result,
            Output::Step(Step::Progress(_)) => core.step(Event::Slept),
            Output::Step(step) => core.step(h.answer(step)),
        };
    };
    assert_eq!(result.unwrap_err().code(), "io");
}
