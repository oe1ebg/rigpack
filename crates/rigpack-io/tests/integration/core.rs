//! The session core against every recorded driver scenario (SPEC R10, R16, G3; ADR 0028).
//!
//! Every scenario of `conformance/toyclone/driver/` and `conformance/toypacket/driver/` (the identity read and the
//! `rate_*` scenarios included) is replayed twice: through the native pump (`Driver` over the fake openers), and by
//! driving the sans-IO core directly (`rigpack_io::driver::step`) with a test-side feeder that answers every step from
//! the transcripts, with no transport. In both, the frames sent are the transcript sends, in order, and the result or
//! the error JSON is the same and is the scenario's expected one. The scenarios are the ones the manifest names, and
//! the test pins their count for each pack, so a scenario that is skipped fails.
//!
//! Every rule code of the driver is proved by at least one named test. The table below is checked by
//! `every_rule_code_maps_to_a_passing_test_that_exists`: each row names a test function that exists in the named file
//! (the whole suite runs it), and every code of the driver is in the table.
//!
//! | code | file | test |
//! |------|------|------|
//! | `pack` | `src/tests/driver.rs` | `an_invalid_pack_id_is_refused_before_anything_is_opened` |
//! | `image-unknown` | `src/tests/driver.rs` | `image_only_checks_come_before_any_frame_in_dry_run_and_live` |
//! | `image-size-plan` | `src/tests/driver.rs` | `image_only_checks_come_before_any_frame_in_dry_run_and_live` |
//! | `backup-dir-missing` | `src/tests/driver.rs` | `a_live_write_needs_an_existing_backup_directory` |
//! | `machine-failed` | `src/tests/driver.rs` | `the_disconnect_rules_hold_through_the_public_loop` |
//! | `gate-refused` | `src/tests/driver.rs` | `a_refused_read_frame_ends_the_run_and_its_batch_sends_nothing` |
//! | `configure-rate` | `tests/integration/rate.rs` | `a_configure_with_an_undeclared_rate_after_an_admitted_request_ends_with_configure_rate` |
//! | `model-mismatch` | `src/tests/driver.rs` | `the_backup_identity_must_match_the_image` |
//! | `variant-confirmation-required` | `src/tests/variant.rs` | `an_unconfirmed_variant_write_names_both_models_and_the_fields_and_sends_no_write_frame` |
//! | `firmware-mismatch` | `src/tests/driver.rs` | `the_backup_identity_must_match_the_image` |
//! | `firmware-below-minimum` | `src/tests/generation.rs` | `a_firmware_below_the_minimum_is_refused_at_each_point_before_any_write_path_frame` |
//! | `size-mismatch` | `src/tests/driver.rs` | `the_backup_identity_must_match_the_image` |
//! | `backup-unknown` | `src/tests/driver.rs` | `the_backup_identity_must_match_the_image` |
//! | `backup-exists-different` | `src/tests/driver.rs` | `an_existing_backup_file_is_kept_when_equal_and_never_overwritten` |
//! | `backup-io` | `src/tests/driver.rs` | `a_backup_file_that_cannot_be_written_stops_the_run` |
//! | `policy-refused` | `src/tests/driver.rs` | `an_image_change_outside_the_writable_ranges_is_refused_before_any_write_frame` |
//! | `backup-digest` | `src/tests/driver.rs` | `a_write_machine_with_another_backup_sends_no_block_write` |
//! | `announced-bound` | `src/tests/driver.rs` | `a_second_announcement_narrows_further_and_never_widens` |
//! | `write-disconnected` | `src/tests/driver.rs` | `a_disconnect_during_the_write_ends_it_without_a_retry` |
//! | `send-after-disconnect` | `src/driver/tests.rs` | `a_read_machine_that_answers_a_disconnect_with_frames_ends_with_send_after_disconnect` |
//! | `reconnect-exhausted` | `src/tests/driver.rs` | `a_radio_that_never_comes_back_exhausts_the_reconnect` |
//! | `readback-mismatch` | `src/tests/driver.rs` | `a_corrupted_byte_fails_the_read_back_by_offset_region_and_bytes` |
//! | `probe-configure` | `tests/integration/rate.rs` | `a_probe_configure_ends_the_search_before_its_batch` |
//! | `live-keys` | `src/driver/tests.rs` | `an_empty_or_repeated_request_is_live_keys_before_anything_is_opened` |
//! | `live-readback-mismatch` | `src/driver/tests.rs` | `a_set_the_radio_did_not_apply_is_a_read_back_mismatch` |

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use rigpack_io::driver::step::{self, Core, Event as Ev, Output, Step, StoreFailure};
use rigpack_io::report::{error_json, identify_json, report_json};
use rigpack_io::{
    Driver, DriverError, DriverOptions, Event, FakeOpener, FakePacketOpener, IoError, RateFound,
    ReadImage, Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::gate::TpGate;
use rigpack_proto::{DriverPack, Identity, Millis, ReadMode};

use super::doubles::TcRateChange;
use super::driver::{pack_scenarios, Counted};
use super::root;

/// One scenario: the pack, its name, its transcripts in file order.
struct Scenario {
    pack: &'static str,
    name: String,
    files: Vec<Value>,
}

impl Scenario {
    fn meta(&self) -> &Value {
        &self.files[0]["driver"]
    }

    /// The write carries the explicit confirmation of a variant difference (the scenario's metadata records it).
    fn confirm_variant(&self) -> bool {
        self.meta()["confirm_variant"] == true
    }

    fn expect(&self) -> &str {
        self.meta()["expect"].as_str().unwrap()
    }

    fn transcripts(&self) -> Vec<Transcript> {
        self.files
            .iter()
            // a recorded write holds placeholders for its host values: a replay puts the fixed sources' back
            .map(|d| Transcript::from_json(d).unwrap().restored_fixed())
            .collect()
    }

    /// The bytes of every `send` of every transcript, in order: what the driver has to send.
    fn sends(&self) -> Vec<Vec<u8>> {
        self.transcripts()
            .iter()
            .flat_map(|t| t.events.iter())
            .filter_map(|e| match e {
                Event::Send(b) => Some(b.clone()),
                _ => None,
            })
            .collect()
    }

    fn image(&self) -> Vec<u8> {
        // a refusal opens no session: its image is the `write_image` the write is asked for
        let file = self.meta()["image"]
            .as_str()
            .or(self.meta()["write_image"].as_str())
            .unwrap();
        fs::read(root().join(file)).unwrap()
    }

    fn options(&self, dir: &Path) -> DriverOptions {
        DriverOptions {
            live: true,
            backup_dir: Some(dir.to_path_buf()),
            reconnect_attempts: 3,
            reconnect_delay_ms: 100,
            all_blocks: self.meta()["all_blocks"] == true,
            allow_unverified: self.meta()["allow_unverified"] == true,
            clone: self.meta()["clone"] == true,
            allow_secret_change: self.meta()["allow_secret_change"] == true,
            // the operator values of the scenario's own write (P52)
            operator_values: self.meta()["operator_values"]
                .as_object()
                .map(|o| {
                    o.iter()
                        .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                        .collect()
                })
                .unwrap_or_default(),
            sources: Some(rigpack_proto::Snapshot::fixed()),
            expected_plan: None,
        }
    }

    /// A fresh folder for one replay call. The name carries a process-wide counter, so no two calls in the
    /// process (tests run in parallel threads) share a folder.
    fn dir(&self, how: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rigpack-core-it-{}-{n}-{}-{}-{how}",
            std::process::id(),
            self.pack,
            self.name
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
}

/// Every scenario of both packs, in manifest order (pack, then name).
fn scenarios() -> Vec<Scenario> {
    let mut out = Vec::new();
    for pack in ["toyclone", "toypacket"] {
        for (name, files) in pack_scenarios(pack) {
            out.push(Scenario {
                pack,
                name,
                files: files.into_iter().map(|(_, d)| d).collect(),
            });
        }
    }
    out
}

/// What a replay found: the normalized outcome, the frames sent in order, the open attempts, the time waited.
#[derive(Debug, PartialEq)]
struct Run {
    outcome: Result<Value, Value>,
    frames: Vec<Vec<u8>>,
    attempts: usize,
    slept: Millis,
}

/// A result as JSON, with the scenario's folder named `<dir>`.
fn outcome<T>(
    r: &Result<T, DriverError>,
    dir: &Path,
    json_of: impl Fn(&T) -> Value,
) -> Result<Value, Value> {
    let name = dir.to_string_lossy().into_owned();
    let text = |v: Value| -> Value {
        serde_json::from_str(&v.to_string().replace(&name.replace('\\', "\\\\"), "<dir>")).unwrap()
    };
    match r {
        Ok(v) => Ok(text(json_of(v))),
        Err(e) => Err(text(error_json(e))),
    }
}

fn read_json(r: &ReadImage) -> Value {
    json!({"model": r.identity.model, "size": r.image.len(), "sha256": r.sha256})
}

fn found_json(r: &RateFound) -> Value {
    json!({"rate": r.rate, "candidate": r.candidate, "attempt": r.attempt})
}

/// The operation a scenario runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Identify,
    IdentifyPackets,
    Search,
    Write,
    WritePackets,
    RateChange,
    ReadGrown,
}

fn op_of(s: &Scenario) -> Op {
    match (s.pack, s.name.as_str()) {
        ("toyclone", "identify") => Op::Identify,
        ("toypacket", "identify") => Op::IdentifyPackets,
        ("toyclone", n) if n.starts_with("rate_search_") => Op::Search,
        ("toyclone", "rate_change") => Op::RateChange,
        ("toyclone", _) => Op::Write,
        ("toypacket", n) if n.starts_with("grown_read") => Op::ReadGrown,
        _ => Op::WritePackets,
    }
}

/// Replay through the native pump: the driver over the fake openers.
fn through_the_pump(s: &Scenario) -> Run {
    let dir = s.dir("pump");
    let options = s.options(&dir);
    let mut clock = Counted(0);
    let mut stream = FakeOpener::new(s.transcripts());
    let mut packet = FakePacketOpener::new(s.transcripts());
    let outcome = match op_of(s) {
        Op::Identify => outcome(
            &Driver::<TcGate>::new(options).identify(&mut stream, &mut clock),
            &dir,
            |i| identify_json(i, &[]),
        ),
        Op::IdentifyPackets => outcome(
            &Driver::<TpGate>::new(options).identify_packets(&mut packet, &mut clock),
            &dir,
            |i| identify_json(i, &[]),
        ),
        Op::Search => outcome(
            &Driver::<TcGate>::new(options).search_rate(&mut stream, &mut clock),
            &dir,
            found_json,
        ),
        Op::Write => outcome(
            &Driver::<TcGate>::new(options)
                .confirm_variant(s.confirm_variant())
                .write(s.image(), &mut stream, &mut clock),
            &dir,
            |r| report_json(r, &[]),
        ),
        Op::RateChange => outcome(
            &Driver::<TcRateChange>::new(options).write(s.image(), &mut stream, &mut clock),
            &dir,
            |r| report_json(r, &[]),
        ),
        Op::WritePackets => outcome(
            &Driver::<TpGate>::new(options).write_packets(s.image(), &mut packet, &mut clock),
            &dir,
            |r| report_json(r, &[]),
        ),
        Op::ReadGrown => outcome(
            &Driver::<TpGate>::new(options).read_packets_with(
                &TpGate::identity(&s.image()).unwrap(),
                ReadMode::Grown,
                &mut packet,
                &mut clock,
            ),
            &dir,
            read_json,
        ),
    };
    let mut frames: Vec<Vec<u8>> = Vec::new();
    for link in stream.links() {
        frames.extend(link.borrow().sent().iter().map(|f| f.bytes.clone()));
    }
    for link in packet.links() {
        frames.extend(link.borrow().sent().iter().map(|f| f.bytes.clone()));
    }
    // A scenario may remove its own folder (backup-dir-missing).
    let _ = fs::remove_dir_all(&dir);
    Run {
        outcome,
        frames,
        attempts: stream.attempts() + packet.attempts(),
        slept: clock.0,
    }
}

/// One scripted link of the feeder: a transcript's events and the link's own clock.
struct Line {
    events: Vec<Event>,
    pos: usize,
    now: Millis,
    disconnected: bool,
}

/// The test-side answers of the core's steps, from the transcripts alone: no transport, no clock, no file. It
/// follows the script of the fakes: sends are matched in order, an answer is due at its time, a tick is a timeout.
struct Feeder {
    queue: VecDeque<Transcript>,
    packet: bool,
    receive: Option<usize>,
    line: Option<Line>,
    stored: BTreeMap<PathBuf, Vec<u8>>,
    frames: Vec<Vec<u8>>,
    attempts: usize,
    slept: Millis,
    sends: usize,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Feeder {
    fn new(transcripts: Vec<Transcript>, packet: bool) -> Feeder {
        Feeder {
            queue: transcripts.into(),
            packet,
            receive: None,
            line: None,
            stored: BTreeMap::new(),
            frames: Vec::new(),
            attempts: 0,
            slept: 0,
            sends: 0,
        }
    }

    fn line(&mut self) -> &mut Line {
        self.line
            .as_mut()
            .expect("the core opens the link before it uses it")
    }

    fn answer(&mut self, step: Step) -> Ev {
        match step {
            Step::Folder(path) => Ev::Folder {
                usable: path.is_dir(),
            },
            Step::Open { receive } => {
                self.attempts += 1;
                self.receive = receive;
                match self
                    .queue
                    .pop_front()
                    .filter(|t| t.events.first() != Some(&Event::Disconnect))
                {
                    Some(t) => {
                        self.line = Some(Line {
                            events: t.events,
                            pos: 0,
                            now: 0,
                            disconnected: false,
                        });
                        Ev::Opened
                    }
                    None => Ev::Failed(IoError::Disconnected),
                }
            }
            Step::Sleep(ms) => {
                self.slept += ms;
                Ev::Slept
            }
            Step::Clock => Ev::Tick {
                now: self.line().now,
            },
            Step::Send { frame, not_before } => {
                let index = self.sends;
                let wait = not_before.saturating_sub(self.line().now);
                self.slept += wait;
                let line = self.line();
                if line.disconnected {
                    return Ev::Failed(IoError::Disconnected);
                }
                while matches!(
                    line.events.get(line.pos),
                    Some(Event::Tick(_) | Event::Control(_))
                ) {
                    line.pos += 1;
                }
                let expected = match line.events.get(line.pos) {
                    Some(Event::Disconnect) => {
                        line.disconnected = true;
                        return Ev::Failed(IoError::Disconnected);
                    }
                    Some(Event::Send(b)) => Some(b.clone()),
                    _ => None,
                };
                if expected.as_deref() != Some(frame.bytes()) {
                    return Ev::Failed(IoError::UnexpectedFrame {
                        index,
                        expected: expected.map(|b| hex(&b)).unwrap_or_default(),
                        got: hex(frame.bytes()),
                    });
                }
                line.pos += 1;
                let now = line.now;
                self.sends += 1;
                self.frames.push(frame.bytes().to_vec());
                Ev::Sent { now }
            }
            Step::Receive { deadline } => {
                let (packet, receive) = (self.packet, self.receive);
                let line = self.line();
                if line.disconnected {
                    return Ev::Failed(IoError::Disconnected);
                }
                loop {
                    match line.events.get(line.pos) {
                        Some(Event::Control(_)) => line.pos += 1,
                        Some(Event::Disconnect) => {
                            line.disconnected = true;
                            return Ev::Failed(IoError::Disconnected);
                        }
                        Some(Event::Recv { at, bytes }) if *at <= deadline => {
                            let (at, mut bytes) = (*at, bytes.clone());
                            line.pos += 1;
                            line.now = line.now.max(at);
                            if let (true, Some(max)) = (packet, receive) {
                                bytes.truncate(max);
                            }
                            return Ev::Received {
                                bytes,
                                now: line.now,
                            };
                        }
                        Some(Event::Tick(t)) if *t <= deadline => {
                            line.pos += 1;
                            line.now = line.now.max(deadline);
                            return Ev::Failed(IoError::Timeout);
                        }
                        _ => {
                            line.now = line.now.max(deadline);
                            return Ev::Failed(IoError::Timeout);
                        }
                    }
                }
            }
            Step::Map(_) => Ev::Requests(Vec::new()),
            Step::Control(control) => {
                let control = control.into_control();
                let line = self.line();
                if line.disconnected {
                    return Ev::Failed(IoError::Disconnected);
                }
                if matches!(line.events.get(line.pos), Some(Event::Control(c)) if *c == control) {
                    line.pos += 1;
                }
                Ev::Applied
            }
            Step::Vendor(_) => Ev::Applied,
            Step::Store { path, bytes } => match self.stored.get(&path) {
                Some(old) if *old != bytes => Ev::StoreFailed(StoreFailure::Different),
                _ => {
                    self.stored.insert(path, bytes);
                    Ev::Stored
                }
            },
            Step::Progress(_) => Ev::Noted,
        }
    }

    /// Drive `core` to its end.
    fn drive<T>(&mut self, mut core: Core<'_, T>) -> Result<T, DriverError> {
        let mut output = core.start();
        loop {
            match output {
                Output::End(result) => return result,
                Output::Step(step) => output = core.step(self.answer(step)),
            }
        }
    }
}

/// Replay by driving the core directly from the transcripts.
fn through_the_core(s: &Scenario) -> Run {
    let dir = s.dir("core");
    let options = s.options(&dir);
    let packet = matches!(
        op_of(s),
        Op::IdentifyPackets | Op::WritePackets | Op::ReadGrown
    );
    let mut feeder = Feeder::new(s.transcripts(), packet);
    let outcome = match op_of(s) {
        Op::Identify => outcome(&feeder.drive(step::identify::<TcGate>()), &dir, |i| {
            identify_json(i, &[])
        }),
        Op::IdentifyPackets => outcome(
            &feeder.drive(step::identify_packets::<TpGate>()),
            &dir,
            |i| identify_json(i, &[]),
        ),
        Op::Search => outcome(
            &feeder.drive(step::search_rate::<TcGate>()),
            &dir,
            found_json,
        ),
        Op::Write => outcome(
            &feeder.drive(step::write_variant::<TcGate>(
                &options,
                s.confirm_variant(),
                s.image(),
            )),
            &dir,
            |r| report_json(r, &[]),
        ),
        Op::RateChange => outcome(
            &feeder.drive(step::write::<TcRateChange>(&options, s.image())),
            &dir,
            |r| report_json(r, &[]),
        ),
        Op::WritePackets => outcome(
            &feeder.drive(step::write_packets::<TpGate>(&options, s.image())),
            &dir,
            |r| report_json(r, &[]),
        ),
        Op::ReadGrown => outcome(
            &feeder.drive(step::read_packets_with::<TpGate>(
                &options,
                &TpGate::identity(&s.image()).unwrap(),
                ReadMode::Grown,
            )),
            &dir,
            read_json,
        ),
    };
    // A scenario may remove its own folder (backup-dir-missing).
    let _ = fs::remove_dir_all(&dir);
    Run {
        outcome,
        frames: feeder.frames,
        attempts: feeder.attempts,
        slept: feeder.slept,
    }
}

/// The scenario's expected result: `ok`, `unchanged` or the code of the error.
fn matches_expect(s: &Scenario, run: &Run) -> bool {
    match &run.outcome {
        Ok(v) => match s.expect() {
            "ok" => v["kind"] != "unchanged" && v["kind"] != "dry-run",
            "unchanged" => v["kind"] == "unchanged",
            _ => false,
        },
        Err(v) => v["code"] == s.expect(),
    }
}

#[test]
fn the_manifest_names_every_scenario_and_the_test_replays_them_all() {
    let all = scenarios();
    let count = |pack: &str| all.iter().filter(|s| s.pack == pack).count();
    assert_eq!((count("toyclone"), count("toypacket")), (35, 18));
    let files = |pack: &str| -> usize {
        all.iter()
            .filter(|s| s.pack == pack)
            .map(|s| s.files.len())
            .sum()
    };
    assert_eq!((files("toyclone"), files("toypacket")), (87, 41));
    // the manifest is the list: its driver files are exactly the ones the scenarios hold
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let listed = manifest["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| {
            (k.starts_with("toyclone/driver/") || k.starts_with("toypacket/driver/"))
                && k.ends_with(".json")
        })
        .count();
    assert_eq!(listed, 87 + 41);
}

#[test]
fn every_scenario_replays_through_the_pump_and_through_the_core_to_the_transcript_and_the_same_result(
) {
    let mut replayed = (0, 0);
    for s in scenarios() {
        let what = format!("{}/{}", s.pack, s.name);
        let pump = through_the_pump(&s);
        let core = through_the_core(&s);
        let sends = s.sends();
        assert_eq!(pump.frames, sends, "{what}: the pump's frames");
        assert_eq!(core.frames, sends, "{what}: the core's frames");
        assert_eq!(core.outcome, pump.outcome, "{what}: the results");
        assert_eq!(core.attempts, pump.attempts, "{what}: the open attempts");
        assert_eq!(core.slept, pump.slept, "{what}: the time waited");
        // an operator value refusal comes before any line opens (P52)
        let refused = s.meta()["expect"]
            .as_str()
            .is_some_and(|e| e.starts_with("operator-value-"));
        let opened = if refused { 0 } else { s.files.len() };
        assert_eq!(pump.attempts, opened, "{what}: every line opened");
        assert!(matches_expect(&s, &pump), "{what}: {:?}", pump.outcome);
        // P32: the recorded tolerance counts come out of the pump and the core alike
        if let Some(want) = s.meta().get("tolerance") {
            for run in [&pump, &core] {
                let got = &run.outcome.as_ref().unwrap()["readback_tolerance"];
                assert_eq!(got, want, "{what}: the tolerance counts");
            }
        }
        // P33: the generated-value counts come out of the pump and the core alike
        if let Some(want) = s.meta().get("generated") {
            for run in [&pump, &core] {
                if let Ok(v) = run.outcome.as_ref() {
                    assert_eq!(&v["generated"], want, "{what}: the generated counts");
                }
            }
        }
        if s.pack == "toyclone" {
            replayed.0 += 1;
        } else {
            replayed.1 += 1;
        }
    }
    assert_eq!(replayed, (35, 18), "a skipped scenario fails the test");
}

#[test]
fn the_identity_and_the_rate_found_are_the_scenarios_own() {
    for s in scenarios() {
        let run = through_the_core(&s);
        match (s.name.as_str(), &run.outcome) {
            ("identify", Ok(v)) => {
                let want: Identity = Identity {
                    model: s.meta()["identity"]["model"].as_str().unwrap().into(),
                    firmware: s.meta()["identity"]["firmware"].as_str().unwrap().into(),
                    size: s.meta()["identity"]["size"].as_u64().unwrap() as usize,
                };
                assert_eq!(*v, identify_json(&want, &[]), "{}", s.pack);
            }
            ("rate_search_found", Ok(v)) => {
                assert_eq!(v["rate"], s.meta()["rate_found"], "{}", s.name)
            }
            ("rate_search_none", Err(v)) => assert_eq!(v["code"], "rate-not-found"),
            _ => {}
        }
    }
}

/// The rows of the table in this module's doc: (code, file, test).
fn table() -> Vec<(String, String, String)> {
    let text =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/integration/core.rs"))
            .unwrap();
    text.lines()
        .filter_map(|l| l.strip_prefix("//! | `"))
        .map(|l| {
            let cols: Vec<&str> = l.split('|').map(|c| c.trim().trim_matches('`')).collect();
            (
                cols[0].to_string(),
                cols[1].to_string(),
                cols[2].to_string(),
            )
        })
        .collect()
}

#[test]
fn every_rule_code_maps_to_a_passing_test_that_exists() {
    let rows = table();
    let codes: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(
        codes,
        [
            "pack",
            "image-unknown",
            "image-size-plan",
            "backup-dir-missing",
            "machine-failed",
            "gate-refused",
            "configure-rate",
            "model-mismatch",
            "variant-confirmation-required",
            "firmware-mismatch",
            "firmware-below-minimum",
            "size-mismatch",
            "backup-unknown",
            "backup-exists-different",
            "backup-io",
            "policy-refused",
            "backup-digest",
            "announced-bound",
            "write-disconnected",
            "send-after-disconnect",
            "reconnect-exhausted",
            "readback-mismatch",
            "probe-configure",
            "live-keys",
            "live-readback-mismatch"
        ]
    );
    // the code is a code of the driver: the error type spells it
    let errors =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/error.rs")).unwrap();
    for (code, file, test) in &rows {
        assert!(
            errors.contains(&format!("=> \"{code}\"")),
            "{code}: not a code"
        );
        let source = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file))
            .unwrap_or_else(|e| panic!("{code}: {file}: {e}"));
        assert!(
            source.contains(&format!("fn {test}()")),
            "{code}: no test {test} in {file}"
        );
    }
}
