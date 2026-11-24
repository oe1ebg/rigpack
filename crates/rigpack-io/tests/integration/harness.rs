//! The toyclone sequences through the public session loop, [`rigpack_io::run_session`]: the toyclone machine of a
//! recorded sequence, the gate of its path built by the kit ([`rigpack_io::pack_gate`] inside `run_session`) and a
//! fake transport behind a [`StreamLink`] or a [`PacketLink`]. A recording link counts the frames, checks their path
//! and notes the clock of every tick. Write-path sequences first save their recorded backup with
//! [`rigpack_io::save_backup`] in a temporary directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

use rigpack_io::{
    run_session, save_backup, Clock, Control, Delivery, DriverError, Injection, IoError,
    PacketLink, PacketTransport, SessionLink, SessionPath, StreamFake, StreamLink, StreamTransport,
    Transcript,
};
use rigpack_pack_toyclone::driver::identity;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{
    clone_read, clone_read_rate, clone_write, live_get, live_set, probe,
};
use rigpack_proto::{
    Action, Failure, GatePath, GatedFrame, Identity, ImagePolicy, Machine, Millis, Outcome,
};

/// Which transport a run goes over.
#[derive(Debug, Clone, Copy)]
pub enum Mode {
    Stream(Delivery),
    Packet,
}

/// What a run ended with and what the transport saw.
pub struct Run {
    /// `Done` or `Failed` (a disconnect is the machine's failure the driver ended the session with).
    pub end: Action,
    /// The code of the error that ended the session, when a rule ended it (`gate-refused`, `backup-digest`, ...).
    pub error: Option<&'static str>,
    /// Frames the session reported sent, and frames the link saw (each one checked for the session's path).
    pub frames: usize,
    pub admitted: usize,
    /// The clock when each tick was given to the machine.
    pub ticks: Vec<Millis>,
    pub unconsumed_sends: usize,
}

impl Run {
    pub fn failed(&self) -> Option<&Failure> {
        match &self.end {
            Action::Failed(f) => Some(f),
            _ => None,
        }
    }
}

/// A link that records what the session did on it: the frames (each of the session's path) and the tick times.
struct Recording<'a> {
    inner: &'a mut dyn SessionLink,
    path: GatePath,
    frames: usize,
    ticks: Vec<Millis>,
}

impl SessionLink for Recording<'_> {
    fn send(&mut self, frame: GatedFrame) -> Result<(), IoError> {
        assert_eq!(frame.path(), self.path, "a frame of another path");
        self.frames += 1;
        self.inner.send(frame)
    }
    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>, IoError> {
        let r = self.inner.recv(deadline);
        if matches!(r, Err(IoError::Timeout)) {
            self.ticks.push(self.inner.now());
        }
        r
    }
    fn now(&self) -> Millis {
        self.inner.now()
    }
    fn apply(&mut self, control: Control) -> Result<(), IoError> {
        self.inner.apply(control)
    }
}

/// The session loop waits on this clock between two frames; the fakes keep their own time.
struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: Millis) {}
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone")
}

fn file(rel: &str) -> Vec<u8> {
    fs::read(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The image every toyclone sequence runs against (layout `a`, model `TC1A`).
const RADIO: &str = "files/image_a_basic.tcimg";

/// The identity of the recorded radio.
pub fn radio_identity() -> Identity {
    identity(&file(RADIO)).expect("the recorded radio has an identity")
}

/// The machine of a recorded sequence.
pub fn machine(seq: &Value) -> Box<dyn Machine> {
    let inputs = &seq["inputs"];
    match seq["machine"].as_str().unwrap() {
        "clone_read" => Box::new(clone_read().unwrap()),
        "clone_read_rate" => Box::new(clone_read_rate().unwrap()),
        "probe" => Box::new(probe().unwrap()),
        "clone_write" => {
            let approved = ImagePolicy::<TcGate>::load()
                .unwrap()
                .approve(
                    &file(inputs["radio_holds"].as_str().unwrap()),
                    file(inputs["image"].as_str().unwrap()),
                )
                .unwrap();
            let approved = if inputs["all_blocks"] == true {
                approved.all_blocks()
            } else {
                approved
            };
            Box::new(clone_write(approved).unwrap())
        }
        "live_get" => {
            let keys: Vec<&str> = inputs["keys"]
                .as_array()
                .unwrap()
                .iter()
                .map(|k| k.as_str().unwrap())
                .collect();
            Box::new(live_get(&keys).unwrap())
        }
        "live_set" => {
            let pairs: Vec<(&str, Value)> = inputs["pairs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_str().unwrap(), p[1].clone()))
                .collect();
            Box::new(live_set(&pairs).unwrap())
        }
        other => panic!("unknown machine {other}"),
    }
}

fn path_of(seq: &Value) -> GatePath {
    match seq["machine"].as_str().unwrap() {
        "clone_write" | "live_set" => GatePath::Write,
        _ => GatePath::Read,
    }
}

/// The backup a write-path sequence saves first: its recorded `radio_holds`, or the recorded radio.
fn backup_of(seq: &Value) -> Vec<u8> {
    file(seq["inputs"]["radio_holds"].as_str().unwrap_or(RADIO))
}

/// A fresh temporary directory.
fn temp_dir() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "rigpack-harness-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run `machine` to its end over `link` through `run_session` on `path`; a write path saves `backup` first.
fn drive(
    machine: &mut dyn Machine,
    path: GatePath,
    backup: Option<Vec<u8>>,
    link: &mut dyn SessionLink,
) -> Run {
    let identity = radio_identity();
    let mut rec = Recording {
        inner: link,
        path,
        frames: 0,
        ticks: Vec::new(),
    };
    let dir = temp_dir();
    let saved = match path {
        GatePath::Write => Some(
            save_backup::<TcGate>(&dir, &identity, &backup.expect("a write saves a backup"))
                .unwrap(),
        ),
        GatePath::Read => None,
    };
    let session_path = saved.as_ref().map_or(SessionPath::Read, SessionPath::Write);
    let result = run_session::<TcGate>(
        "replay",
        session_path,
        &identity,
        machine,
        &mut rec,
        &mut NoClock,
    );
    fs::remove_dir_all(&dir).unwrap();
    let (end, error, frames) = match result {
        Ok(end) => (
            match end.outcome {
                Ok(o) => Action::Done(o),
                Err(f) => Action::Failed(f),
            },
            None,
            end.frames,
        ),
        Err(DriverError::MachineFailed { failure, .. })
        | Err(DriverError::WriteDisconnected { failure }) => {
            (Action::Failed(failure), None, rec.frames)
        }
        Err(e) => (
            Action::Progress {
                step: e.to_string(),
                done: 0,
                total: 0,
            },
            Some(e.code()),
            rec.frames,
        ),
    };
    Run {
        end,
        error,
        frames,
        admitted: rec.frames,
        ticks: rec.ticks,
        unconsumed_sends: 0,
    }
}

/// A sequence replayed over a fake of `mode`.
pub fn run(machine: &mut dyn Machine, seq: &Value, transcript: &Transcript, mode: Mode) -> Run {
    let path = path_of(seq);
    let backup = (path == GatePath::Write).then(|| backup_of(seq));
    match mode {
        Mode::Stream(d) => {
            let mut fake = transcript.stream_fake().with_delivery(d);
            let mut r = drive(machine, path, backup, &mut StreamLink::new(&mut fake));
            r.unconsumed_sends = fake.unconsumed_sends();
            r
        }
        Mode::Packet => {
            let mut fake = transcript.packet_fake();
            let mut r = drive(
                machine,
                path,
                backup,
                &mut PacketLink::new(&mut fake, 65536),
            );
            r.unconsumed_sends = fake.unconsumed_sends();
            r
        }
    }
}

/// A read over the stream fake with an injected error.
pub fn run_injected(machine: &mut dyn Machine, transcript: &Transcript, inj: Injection) -> Run {
    let mut fake: StreamFake = transcript.stream_fake().with_injection(inj).unwrap();
    let mut link = StreamLink::new(&mut fake);
    drive(machine, GatePath::Read, None, &mut link)
}

/// A read over any stream transport.
pub fn run_stream(machine: &mut dyn Machine, t: &mut impl StreamTransport) -> Run {
    drive(machine, GatePath::Read, None, &mut StreamLink::new(t))
}

/// A read over any packet transport.
pub fn run_packet(machine: &mut dyn Machine, t: &mut impl PacketTransport) -> Run {
    drive(
        machine,
        GatePath::Read,
        None,
        &mut PacketLink::new(t, 65536),
    )
}

/// Does the run end as the recorded outcome says? A recorded `save_backup` is the backup the write path saved
/// first: the session's digest check passed when the run ended with no error.
pub fn outcome_matches(out: &Value, r: &Run) -> bool {
    if r.error.is_some() {
        return false;
    }
    match (&r.end, out.get("done"), out.get("failed")) {
        (Action::Done(o), Some(d), None) => {
            if let Some(img) = d.get("image") {
                *o == Outcome::Image(file(img.as_str().unwrap()))
            } else if let Some(vals) = d.get("values") {
                let want: Vec<(String, Value)> = vals
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| (p[0].as_str().unwrap().to_string(), p[1].clone()))
                    .collect();
                *o == Outcome::Values(want)
            } else {
                *o == Outcome::Completed
            }
        }
        (Action::Failed(f), None, Some(w)) => {
            f.reason.code() == w["reason"].as_str().unwrap()
                && f.step == w["step"].as_str().unwrap()
                && f.address.map(u64::from) == w["address"].as_u64()
                && f.key.as_deref() == w["key"].as_str()
        }
        _ => false,
    }
}
