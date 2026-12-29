//! The prepared read (SPEC G3, R10; schema 0.3.20, capability P41), against the recorded scenarios of
//! `conformance/toyclone/prepared/`: the read mode `prepared` asks the radio to prepare, waits for the answer at most
//! the declared wait (1500 ms), and takes the image size from that answer; only then are the blocks read up to that
//! size. An answer after the wait, or none, ends with `machine-failed` at the step `prepare`, and no block request is
//! sent. `Driver::read_with` replays them over the stream fake.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_io::{
    run_session, Clock, Driver, DriverError, DriverOptions, FakeOpener, FakePacketOpener,
    ReadImage, SessionPath, StreamLink, Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{protocol, TcPrepared, IMAGE_LENGTH};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    AnswerError, DriverPack, GatePath, Identity, PreparedHooks, PreparedRead, ReadMode, Reason,
    Refusal,
};

use super::driver::Counted;
use super::root;

struct Scenario {
    doc: Value,
    transcript: Transcript,
    image: Vec<u8>,
    identity: Identity,
}

fn scenario(name: &str) -> Scenario {
    let text = fs::read_to_string(
        root()
            .join("toyclone/prepared")
            .join(format!("{name}.json")),
    )
    .unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, name).unwrap();
    assert_eq!(doc["prepared"]["mode"], "prepared");
    let image = fs::read(root().join(doc["prepared"]["image"].as_str().unwrap())).unwrap();
    Scenario {
        transcript: Transcript::from_json(&doc).unwrap(),
        identity: TcGate::identity(&image).unwrap(),
        image,
        doc,
    }
}

fn folder(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("rigpack-prepared-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(dir: &Path) -> DriverOptions {
    DriverOptions {
        live: false,
        backup_dir: Some(dir.to_path_buf()),
        ..DriverOptions::default()
    }
}

fn read(s: &Scenario, dir: &Path) -> (Result<ReadImage, DriverError>, FakeOpener) {
    let mut opener = FakeOpener::new(vec![s.transcript.clone()]);
    let result = Driver::<TcGate>::new(options(dir)).read_with(
        &s.identity,
        ReadMode::Prepared,
        &mut opener,
        &mut Counted(0),
    );
    (result, opener)
}

/// The entries of the frames the stream fake of `opener` saw.
fn entries(opener: &FakeOpener) -> Vec<String> {
    opener.links()[0]
        .borrow()
        .sent()
        .iter()
        .map(|f| f.entry.clone())
        .collect()
}

#[test]
fn an_answer_inside_the_wait_gives_the_declared_size() {
    let s = scenario("success");
    let (delay, wait) = (
        s.doc["prepared"]["delay_ms"].as_u64().unwrap(),
        s.doc["prepared"]["wait_ms"].as_u64().unwrap(),
    );
    assert!(delay < wait, "the recorded answer is inside the wait");
    let dir = folder("success");
    let (result, opener) = read(&s, &dir);
    let r = result.unwrap();
    // the image is the one of the declared size, saved under the backup rules
    assert_eq!(r.image, s.image);
    assert_eq!(r.image.len(), s.identity.size);
    assert_eq!(fs::read(&r.backup).unwrap(), s.image);
    let meta: Value = serde_json::from_slice(&fs::read(&r.sidecar).unwrap()).unwrap();
    assert_eq!(meta["size"], s.image.len());
    // one session on the read path: the prepare request, then every block, replayed to the end
    assert_eq!(opener.attempts(), 1);
    let fake = opener.links()[0].borrow();
    assert!(fake.sent().iter().all(|f| f.path == GatePath::Read));
    assert_eq!(fake.unconsumed_sends(), 0);
    assert!(fake.now() >= delay, "the answer was waited for");
    drop(fake);
    let entries = entries(&opener);
    assert_eq!(entries[0], "rd_prepare");
    assert_eq!(entries.len(), 1 + s.image.len().div_ceil(256));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_prepared_read_takes_the_size_from_the_delayed_answer() {
    let s = scenario("success");
    // the answer to the prepare request, as recorded: `TCPREP=` and the size, big endian, and a line end
    let answer = s
        .transcript
        .events
        .iter()
        .find_map(|e| match e {
            rigpack_io::Event::Recv { bytes, .. } if bytes.starts_with(b"TCPREP=") => {
                Some(bytes.clone())
            }
            _ => None,
        })
        .unwrap();
    let declared = u16::from_be_bytes([answer[7], answer[8]]) as usize;
    assert_eq!(declared, 1734);
    let dir = folder("delayed");
    let (result, opener) = read(&s, &dir);
    let r = result.unwrap();
    // the size of the image read is the declared one, and the block requests cover exactly that size
    assert_eq!(r.image.len(), declared);
    assert_eq!(entries(&opener).len() - 1, declared.div_ceil(256));
    // no block request goes out before the answer: the first frame is the prepare request alone
    let fake = opener.links()[0].borrow();
    assert_eq!(fake.sent()[0].entry, "rd_prepare");
    drop(fake);
    fs::remove_dir_all(&dir).unwrap();
}

/// The recorded scenario with the size in its prepare answer replaced by `size` (big endian).
fn with_announced_size(s: &Scenario, size: u16) -> Transcript {
    let mut t = s.transcript.clone();
    let mut changed = 0;
    for e in &mut t.events {
        if let rigpack_io::Event::Recv { bytes, .. } = e {
            if bytes.starts_with(b"TCPREP=") {
                bytes[7..9].copy_from_slice(&size.to_be_bytes());
                changed += 1;
            }
        }
    }
    assert_eq!(changed, 1);
    t
}

#[test]
fn a_prepare_answer_below_the_image_size_reads_that_size_behind_the_narrowed_gate() {
    let s = scenario("success");
    let transcript = with_announced_size(&s, 1024);
    let mut machine = PreparedRead::read(protocol(), TcPrepared).unwrap();
    let mut fake = transcript.stream_fake();
    // the session itself, without the size check of the read entry (the image is shorter than the radio's size)
    let end = run_session::<TcGate>(
        "read",
        SessionPath::Read,
        &s.identity,
        &mut machine,
        &mut StreamLink::new(&mut fake),
        &mut NoClock,
    )
    .unwrap();
    match end.outcome {
        Ok(rigpack_proto::Outcome::Image(image)) => assert_eq!(image, s.image[..1024]),
        other => panic!("{other:?}"),
    }
    assert_eq!(fake.sent().len(), 1 + 1024 / 256);
}

/// The hooks of the toyclone prepared read, with every block read shifted by `SHIFT`: the first block read lies
/// past a size of `SHIFT` but inside the static image length.
struct Overreach;

const SHIFT: u32 = 1024;

impl PreparedHooks for Overreach {
    fn size_bound(&self) -> Option<&'static str> {
        TcPrepared.size_bound()
    }
    fn prepare_frame(&self) -> Vec<u8> {
        TcPrepared.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        TcPrepared.block_frame(address + SHIFT, length)
    }
    fn block_answer(
        &self,
        address: u32,
        length: usize,
        frame: &[u8],
    ) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.block_answer(address + SHIFT, length, frame)
    }
}

#[test]
fn a_block_read_past_the_announced_size_is_refused_and_never_sent() {
    let s = scenario("success");
    let transcript = with_announced_size(&s, SHIFT as u16);
    let mut machine = PreparedRead::read(protocol(), Overreach).unwrap();
    let mut fake = transcript.stream_fake();
    let result = run_session::<TcGate>(
        "read",
        SessionPath::Read,
        &s.identity,
        &mut machine,
        &mut StreamLink::new(&mut fake),
        &mut NoClock,
    );
    let e = result.unwrap_err();
    assert!(
        matches!(
            &e,
            DriverError::GateRefused { path: GatePath::Read, refusal: Refusal::BoundExceeded { bound, .. } } if bound == IMAGE_LENGTH
        ),
        "{e:?}"
    );
    // the prepare request went out; the block read did not
    let sent: Vec<String> = fake.sent().iter().map(|f| f.entry.clone()).collect();
    assert_eq!(sent, ["rd_prepare"]);
}

struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: rigpack_proto::Millis) {}
}

#[test]
fn a_late_or_missing_answer_ends_with_machine_failed_at_the_prepare_step_and_sends_no_block_request(
) {
    for name in ["late_answer", "missing_answer"] {
        let s = scenario(name);
        assert_eq!(s.doc["prepared"]["expect"], "machine-failed");
        let dir = folder(name);
        let (result, opener) = read(&s, &dir);
        match result.unwrap_err() {
            DriverError::MachineFailed { session, failure } => {
                assert_eq!(session, "read", "{name}");
                assert_eq!(failure.reason, Reason::Timeout, "{name}");
                assert_eq!(failure.step, "prepare", "{name}");
            }
            other => panic!("{name}: {other:?}"),
        }
        assert_eq!(entries(&opener), ["rd_prepare"], "{name}");
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            0,
            "{name}: nothing saved"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_pack_without_a_prepared_read_is_a_pack_error_before_any_frame() {
    let image = fs::read(root().join("toypacket/proto/radio_normal.tpimg")).unwrap();
    let identity = TpGate::identity(&image).unwrap();
    let dir = folder("no-prepared");
    // a line is opened (the receive size comes from the pack), but the pack has no machine: no frame is sent
    let recorded =
        fs::read_to_string(root().join("toypacket/driver/success/01-backup.json")).unwrap();
    let transcript = Transcript::from_json_str(&recorded).unwrap();
    let mut opener = FakePacketOpener::new(vec![transcript]);
    let e = Driver::<TpGate>::new(options(&dir))
        .read_packets_with(&identity, ReadMode::Prepared, &mut opener, &mut Counted(0))
        .unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(opener.links().iter().all(|l| l.borrow().sent().is_empty()));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir_all(&dir).unwrap();
}

// ---- the mode `prepared-announced` (R8.11): the expected size is the size that the prepare answer announces ----

fn read_announced(
    s: &Scenario,
    expected: &Identity,
    dir: &Path,
) -> (Result<ReadImage, DriverError>, FakeOpener) {
    let mut opener = FakeOpener::new(vec![s.transcript.clone()]);
    let result = Driver::<TcGate>::new(options(dir)).read_with(
        expected,
        ReadMode::PreparedAnnounced,
        &mut opener,
        &mut Counted(0),
    );
    (result, opener)
}

#[test]
fn an_announced_read_ignores_the_expected_size_and_saves_the_backup() {
    let s = scenario("success");
    let expected = Identity {
        size: 0,
        ..s.identity.clone()
    };
    let dir = folder("announced-ok");
    let (result, opener) = read_announced(&s, &expected, &dir);
    let r = result.unwrap();
    assert_eq!(r.image, s.image);
    assert_eq!(fs::read(&r.backup).unwrap(), s.image);
    // the same frames as the mode `prepared`, all on the read path
    let (_, same) = read(&s, &folder("announced-same"));
    assert_eq!(entries(&opener), entries(&same));
    assert!(opener.links()[0]
        .borrow()
        .sent()
        .iter()
        .all(|f| f.path == GatePath::Read));
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(folder("announced-same")).unwrap();
}

#[test]
fn the_prepared_mode_still_checks_the_expected_size() {
    let s = scenario("success");
    let expected = Identity {
        size: 0,
        ..s.identity.clone()
    };
    let dir = folder("prepared-size");
    let mut opener = FakeOpener::new(vec![s.transcript.clone()]);
    let e = Driver::<TcGate>::new(options(&dir))
        .read_with(&expected, ReadMode::Prepared, &mut opener, &mut Counted(0))
        .unwrap_err();
    assert_eq!(e.code(), "size-mismatch", "{e}");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_announced_read_of_another_model_is_a_model_mismatch_and_saves_nothing() {
    let s = scenario("success");
    let expected = Identity {
        model: "TC1B".to_string(),
        size: 0,
        ..s.identity.clone()
    };
    let dir = folder("announced-model");
    let (result, _) = read_announced(&s, &expected, &dir);
    assert_eq!(result.unwrap_err().code(), "model-mismatch");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_announced_read_of_a_pack_without_a_prepared_read_is_a_pack_error_before_any_frame() {
    let image = fs::read(root().join("toypacket/proto/radio_normal.tpimg")).unwrap();
    let identity = TpGate::identity(&image).unwrap();
    let dir = folder("announced-no-prepared");
    let recorded =
        fs::read_to_string(root().join("toypacket/driver/success/01-backup.json")).unwrap();
    let transcript = Transcript::from_json_str(&recorded).unwrap();
    let mut opener = FakePacketOpener::new(vec![transcript]);
    let e = Driver::<TpGate>::new(options(&dir))
        .read_packets_with(
            &identity,
            ReadMode::PreparedAnnounced,
            &mut opener,
            &mut Counted(0),
        )
        .unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(opener.links().iter().all(|l| l.borrow().sent().is_empty()));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir_all(&dir).unwrap();
}
