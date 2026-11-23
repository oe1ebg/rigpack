//! A test-only session loop: the toyclone machine, the toyclone gate of its path and a transport. Not public API.
//! The driver (`src/driver`) owns the real one; this loop replays the protocol sequences only.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_io::{
    Control, Delivery, Injection, IoError, PacketTransport, StreamFake, StreamTransport, Transcript,
};
use rigpack_pack_toyclone::proto::{
    clone_read, clone_read_rate, clone_write, gate, live_get, live_set, probe,
};
use rigpack_proto::{Action, Failure, GatePath, GatedAction, GatedFrame, Machine, Millis, Outcome};

/// Which transport a run goes over.
#[derive(Debug, Clone, Copy)]
pub enum Mode {
    Stream(Delivery),
    Packet,
}

/// What a run ended with and what the transport saw.
pub struct Run {
    pub end: Action,
    pub backup: Option<Vec<u8>>,
    /// Frames sent and frames the gate admitted (every send is gated, so these are equal by construction).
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

/// The two traits as one for the loop.
trait Link {
    fn send(&mut self, frame: GatedFrame) -> Result<(), IoError>;
    fn apply(&mut self, c: Control) -> Result<(), IoError>;
    fn wait(&mut self, deadline: Millis) -> Result<Vec<u8>, IoError>;
    fn now(&self) -> Millis;
}

struct StreamLink<'a, T: StreamTransport>(&'a mut T);
struct PacketLink<'a, T: PacketTransport>(&'a mut T);

impl<T: StreamTransport> Link for StreamLink<'_, T> {
    fn send(&mut self, f: GatedFrame) -> Result<(), IoError> {
        self.0.send(f)
    }
    fn apply(&mut self, c: Control) -> Result<(), IoError> {
        self.0.apply(c)
    }
    fn wait(&mut self, deadline: Millis) -> Result<Vec<u8>, IoError> {
        self.0.recv(deadline)
    }
    fn now(&self) -> Millis {
        self.0.now()
    }
}

impl<T: PacketTransport> Link for PacketLink<'_, T> {
    fn send(&mut self, f: GatedFrame) -> Result<(), IoError> {
        self.0.send(f)
    }
    fn apply(&mut self, c: Control) -> Result<(), IoError> {
        self.0.apply(c)
    }
    fn wait(&mut self, deadline: Millis) -> Result<Vec<u8>, IoError> {
        let timeout = deadline.saturating_sub(self.0.now());
        self.0.recv(timeout, 65536)
    }
    fn now(&self) -> Millis {
        self.0.now()
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone")
}

fn file(rel: &str) -> Vec<u8> {
    fs::read(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The machine of a recorded sequence, with the path of its gate.
pub fn machine(seq: &Value) -> Box<dyn Machine> {
    let inputs = &seq["inputs"];
    match seq["machine"].as_str().unwrap() {
        "clone_read" => Box::new(clone_read().unwrap()),
        "clone_read_rate" => Box::new(clone_read_rate().unwrap()),
        "probe" => Box::new(probe().unwrap()),
        "clone_write" => Box::new(
            clone_write(
                &file(inputs["radio_holds"].as_str().unwrap()),
                file(inputs["image"].as_str().unwrap()),
            )
            .unwrap(),
        ),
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

/// The session loop: run `machine` to its end over `link`, gating every send.
fn drive(machine: &mut dyn Machine, path: GatePath, link: &mut dyn Link) -> Run {
    let gate = gate(path, &[], None).unwrap();
    let mut run = Run {
        end: Action::Progress {
            step: String::new(),
            done: 0,
            total: 0,
        },
        backup: None,
        frames: 0,
        admitted: 0,
        ticks: Vec::new(),
        unconsumed_sends: 0,
    };
    let mut actions = machine.start(link.now());
    let mut deadline: Option<Millis> = None;
    for _ in 0..1_000_000 {
        let gated = gate
            .gate_actions(actions)
            .unwrap_or_else(|r| panic!("the gate refused a frame of the machine: {r}"));
        for a in gated {
            match a {
                GatedAction::Send(frame) => {
                    assert_eq!(frame.path(), path);
                    run.admitted += 1;
                    link.send(frame).unwrap_or_else(|e| panic!("send: {e}"));
                    run.frames += 1;
                }
                GatedAction::Other(Action::Configure(s)) => {
                    link.apply(Control::Line(s)).unwrap();
                }
                GatedAction::Other(Action::Wait(d)) => deadline = Some(d),
                GatedAction::Other(Action::SaveBackup(b)) => run.backup = Some(b),
                GatedAction::Other(end @ (Action::Done(_) | Action::Failed(_))) => {
                    run.end = end;
                    return run;
                }
                GatedAction::Other(_) => {}
            }
        }
        let d = deadline.expect("the machine waits for something");
        actions = match link.wait(d) {
            Ok(bytes) => machine.feed(&bytes, link.now()),
            Err(IoError::Timeout) => {
                run.ticks.push(link.now());
                machine.tick(link.now())
            }
            Err(IoError::Disconnected) => machine.disconnected(),
            Err(e) => panic!("receive: {e}"),
        };
    }
    panic!("the run does not end");
}

/// A sequence replayed over a fake of `mode`.
pub fn run(machine: &mut dyn Machine, seq: &Value, transcript: &Transcript, mode: Mode) -> Run {
    let path = path_of(seq);
    match mode {
        Mode::Stream(d) => {
            let mut fake = transcript.stream_fake().with_delivery(d);
            let mut r = drive(machine, path, &mut StreamLink(&mut fake));
            r.unconsumed_sends = fake.unconsumed_sends();
            r
        }
        Mode::Packet => {
            let mut fake = transcript.packet_fake();
            let mut r = drive(machine, path, &mut PacketLink(&mut fake));
            r.unconsumed_sends = fake.unconsumed_sends();
            r
        }
    }
}

/// A read over the stream fake with an injected error.
pub fn run_injected(machine: &mut dyn Machine, transcript: &Transcript, inj: Injection) -> Run {
    let mut fake: StreamFake = transcript.stream_fake().with_injection(inj).unwrap();
    drive(machine, GatePath::Read, &mut StreamLink(&mut fake))
}

/// A read over any stream transport.
pub fn run_stream(machine: &mut dyn Machine, t: &mut impl StreamTransport) -> Run {
    drive(machine, GatePath::Read, &mut StreamLink(t))
}

/// A read over any packet transport.
pub fn run_packet(machine: &mut dyn Machine, t: &mut impl PacketTransport) -> Run {
    drive(machine, GatePath::Read, &mut PacketLink(t))
}

/// Does the run end as the recorded outcome says?
pub fn outcome_matches(out: &Value, r: &Run) -> bool {
    if let Some(backup) = out.get("save_backup") {
        if r.backup.as_deref() != Some(file(backup.as_str().unwrap()).as_slice()) {
            return false;
        }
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
