//! The made-up packet protocol of the TP-1 (`spec/protocol.json` is its single definition): the machines of a
//! programming session over USB packets. The spec holds the framing of the answers, the steps with their timeouts,
//! the sequences, the block plan, the gate rules and the image policy; this module holds the hooks in code: the frame
//! builders, the answer checks and the machines. Every byte value, text and number is invented.
//!
//! A frame is one packet: `A5 len(2, be) payload chk`, where `len` is the payload length and `chk` the sum of all
//! bytes before it, modulo 256. The payload of a request is `cmd(2, be) selector mode address(2) length(2) data`
//! (the read-entry request has `table entry(2)` and the announce request `transfer_length(4) image_length(4)` instead
//! of address and length). The payload of an answer is `cmd|0x8000 selector status body`; status `00` is good and
//! `15` is a refusal.
//!
//! A run enters programming mode with the password, reads the ident, does its work and leaves programming mode:
//!
//! * [`read_image`]: the whole image by address, in blocks of the block size.
//! * [`read_sized`]: the image whose total size comes from its header (schema 0.3.6): the first block, then the
//!   blocks the grown plan adds; the block answers are padded. A header outside the declared limits fails the run
//!   with `image-size` at the sized read step, address 0, before any further frame.
//! * [`read_fixed`] (schema 0.3.18, P38): the whole image by address like [`read_image`], but each block answer is a
//!   frame of the fixed padded framing: a fixed size, the valid bytes (an ordinary packet without its checksum),
//!   padding and a trailing sum8 that covers the padding or only the valid bytes (either is accepted). An answer
//!   that verifies under neither ends the run with `checksum` at the step and the block's address.
//! * [`read_entries`]: table records by (table id, entry id); the outcome is `Values` with the key `<table>/<id>` and
//!   the record bytes as a hex string.
//! * [`write_image`]: only from an [`ApprovedImage`]. It reads the full backup, emits `SaveBackup`, compresses the
//!   image with the pack's canonical run-length scheme, announces the transfer length and the image length, sends
//!   the compressed stream in blocks (an address and a length of a write block address the stream, not the image)
//!   and leaves; the radio installs the image when it leaves.
//!
//! * [`write_padded`] (schema 0.3.22, P38): [`write_image`] with the stream blocks in the fixed padded request framing
//!   `packet_request_fixed_padded`; the pack's driver selects it for the identity of [`writes_padded`] only.
//!
//! * [`write_requested`] (schema 0.3.15, P26): the request-driven write of an identity the protocol's `request_write`
//!   declares. It reads and saves the full backup like [`write_image`], then the radio asks for slices of the image: a
//!   request with an address and a count. The machine answers each with one data frame (a write block whose address and
//!   length are the request's and whose data are those bytes of the approved image), in the radio's order and size, and
//!   serves a repeated request again. A request for zero bytes ends the data phase and the machine leaves. A data frame
//!   is the action `Serve`, never a plain `Send`: the driver checks it against the approved image before the gate.
//!
//! * [`identify`]: enter, ident and leave only; the outcome is `Identity` with the model code and the firmware of the
//!   ident answer and the size of the read plan.
//!
//! A radio that answers the ident with the maintenance identity ends every run with `unexpected-answer` at the ident
//! step; nothing but the enter and the ident frame has been sent.

use std::sync::OnceLock;

use serde_json::Value;

use rigpack_proto::machine::{Core, Flow, Resolved};
use rigpack_proto::plan::{ItemDef, SequenceKind};
use rigpack_proto::{framer_for, LeaveFrame, Mode, OperatorSlot};
use rigpack_proto::{
    send_served, Action, AnswerError, ApprovedImage, Block, Coverage, DiagnosticHooks,
    DiagnosticRead, FileEntry, FileHooks, FileSession, FixedPadded, Identity, Millis, Outcome,
    ProtoError, Protocol, Reason, RecordHooks, RecordRead, Reply, RequestServer, RequestWrite,
};

use crate::driver::ident_identity;
use crate::seal::compress;
use crate::tp_spec;

/// The name of the session bound that caps the end of a read block: the size of the image.
pub const IMAGE_LENGTH: &str = "image_length";
/// The name of the session bound that caps the end of a stream block: the transfer length.
pub const TRANSFER_LENGTH: &str = "transfer_length";
/// The sync byte of every packet.
pub const SYNC: u8 = 0xA5;
/// The constant selector of every inner message.
pub const SELECTOR: u8 = 0x7A;
/// The status byte of a good answer.
pub const STATUS_OK: u8 = 0x00;
/// The status byte of a refusal.
pub const STATUS_NAK: u8 = 0x15;
/// The status byte of an answer to enter that asks for a password (made up). The pack has no password mode.
pub const STATUS_PASSWORD: u8 = 0x1B;
/// The key a failure carries when the radio asked for a password at the enter step.
pub const PASSWORD_REQUESTED: &str = "password-requested";
/// The ident class of a radio in its normal identity.
pub const CLASS_NORMAL: u8 = 0x01;
/// The ident class of a radio in its maintenance identity (refused by every machine of the pack).
pub const CLASS_MAINTENANCE: u8 = 0x7E;
/// The made-up password that enters programming mode.
pub const PASSWORD: &[u8] = b"tp-pw1";

/// The step of the sized read: its framing is padded.
pub const READ_SIZED_STEP: &str = "read_block_sized";

/// The step of the fixed block read: its framing is fixed padded (schema 0.3.18).
pub const READ_FIXED_STEP: &str = "read_block_fixed";
/// The framing of the fixed block read.
pub const FIXED_FRAMING: &str = "packet_answer_fixed_padded";

/// The framing of the padded stream blocks of [`write_padded`] (schema 0.3.22).
pub const REQUEST_FRAMING: &str = "packet_request_fixed_padded";
/// The model of the one identity that writes padded (a listed model).
pub const PADDED_MODEL: &str = "TP1A";
/// The made-up firmware of that identity.
pub const PADDED_FIRMWARE: &str = "PD-1.0";

/// The made-up firmware of the locked toy radio (schema 0.3.33, P58): a radio of this identity takes an unlock frame
/// at the start of each session and a re-lock frame before the leave. No image or scenario of an earlier package
/// carries it.
pub const LOCKED_FIRMWARE: &str = "LK-1.0";
/// The made-up phrase of the locked toy radio, as the radio holds it: the supplied secret padded with spaces.
pub const LOCK_PHRASE: &[u8; 4] = b"ok  ";
/// The sync byte of the unlock frame.
pub const UNLOCK_SYNC: u8 = 0xB1;
/// The sync byte of the re-lock frame.
pub const RELOCK_SYNC: u8 = 0xB2;
/// The sync byte of the made-up set-secret frame, which no rule admits.
pub const SETSECRET_SYNC: u8 = 0xB3;

/// The made-up model that has live items.
pub const LIVE_MODEL: &str = "TP1A";
/// The made-up live items and the largest value of each; their commands are the `items` of `protocol.json`.
pub const LIVE_MAXIMA: [(&str, u64); 2] = [("gain", 15), ("tone", 9)];

/// The command codes of the requests (an answer carries the code with the top bit set).
pub mod cmd {
    /// Enter a mode (the mode field says which).
    pub const ENTER: u16 = 0x5001;
    /// Leave programming mode.
    pub const LEAVE: u16 = 0x5002;
    /// Ask for the identity.
    pub const IDENT: u16 = 0x5003;
    /// Read a block of the image by address.
    pub const READ: u16 = 0x5101;
    /// Read one table record by table id and entry id.
    pub const READ_ENTRY: u16 = 0x5102;
    /// Announce a transfer.
    pub const ANNOUNCE: u16 = 0x5201;
    /// Write a block of the compressed stream.
    pub const WRITE: u16 = 0x5202;
    /// The radio asks for a slice of the image in a request-driven write (radio to host; no gate rule: the host never
    /// sends it).
    pub const REQUEST: u16 = 0x5203;
    /// Made up: the stamp frame of a stamped write; its address field holds the operator's unit number (schema 0.3.27,
    /// P52). The value equals [`REQUEST`], which only the radio sends: the host's frame is a different message.
    pub const STAMP: u16 = 0x5203;
    /// Made up: read one live item; the data is the item's get command.
    pub const LIVE_GET: u16 = 0x5601;
    /// Made up: set one live item; the data is the item's set command with its value.
    pub const LIVE_SET: u16 = 0x5602;
    /// Set the clock (needs the opt-in `tp_clock`).
    pub const CLOCK: u16 = 0x5301;
    /// Enter the diagnostic mode (schema 0.3.20, P40).
    pub const DIAG_ENTER: u16 = 0x5401;
    /// Ask for the size of a diagnostic region; the mode field holds the region number.
    pub const DIAG_SIZE: u16 = 0x5402;
    /// Read a chunk of a diagnostic region; the mode field holds the region number, the address field the offset.
    pub const DIAG_READ: u16 = 0x5403;
    /// Open the file session; the mode field says how (schema 0.3.23, P42).
    pub const FILE_OPEN: u16 = 0x5501;
    /// Ask for the number of files.
    pub const FILE_COUNT: u16 = 0x5502;
    /// Ask for the name and size of a file; the address field holds the index.
    pub const FILE_ENTRY: u16 = 0x5503;
    /// Select a file by name (the name is the data).
    pub const FILE_SELECT: u16 = 0x5504;
    /// Read a chunk of the selected file; the address field holds the chunk index.
    pub const FILE_READ: u16 = 0x5505;
    /// Close the file session.
    pub const FILE_CLOSE: u16 = 0x5506;
    /// Made up: unlock the locked toy radio (schema 0.3.33). Only the answer carries this code; the frame is a
    /// [`crate::proto::UNLOCK_SYNC`] frame.
    pub const UNLOCK: u16 = 0x5701;
    /// Made up: lock the locked toy radio again.
    pub const RELOCK: u16 = 0x5702;
    /// Made up: set or change the secret. No rule admits it and no machine sends it.
    pub const SET_SECRET: u16 = 0x5703;
    /// Made up: delete a file. The pack declares no step for it and no rule admits it: no machine ever sends it.
    pub const FILE_DELETE: u16 = 0x5507;
}

/// The values of the mode field.
pub mod mode {
    /// The plain mode of every command except enter.
    pub const NORMAL: u8 = 0x00;
    /// Programming mode (enter).
    pub const PROGRAMMING: u8 = 0x50;
    /// Maintenance mode (enter): denied by the gate.
    pub const MAINTENANCE: u8 = 0x4D;
    /// An unsafe mode value of leave: denied by the gate.
    pub const UNSAFE_LEAVE: u8 = 0xEE;
    /// The diagnostic mode (enter, schema 0.3.20).
    pub const DIAGNOSTIC: u8 = 0x44;
    /// The read mode of the file session (schema 0.3.23).
    pub const FILE_READ: u8 = 0x52;
    /// A write mode of the file session: the gate admits no frame with it.
    pub const FILE_WRITE: u8 = 0x57;
}

/// The sum of the bytes, modulo 256.
pub fn checksum(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

/// The packet around `payload`.
pub fn packet(payload: &[u8]) -> Vec<u8> {
    let mut f = vec![SYNC, (payload.len() >> 8) as u8, payload.len() as u8];
    f.extend_from_slice(payload);
    f.push(checksum(&f));
    f
}

/// A request packet with the standard inner message: command, selector, mode, address, length and data.
pub fn message(command: u16, mode: u8, address: u16, length: u16, data: &[u8]) -> Vec<u8> {
    let mut p = command.to_be_bytes().to_vec();
    p.extend_from_slice(&[SELECTOR, mode]);
    p.extend_from_slice(&address.to_be_bytes());
    p.extend_from_slice(&length.to_be_bytes());
    p.extend_from_slice(data);
    packet(&p)
}

/// The request that reads one table record.
pub fn entry_message(table: u8, entry: u16) -> Vec<u8> {
    let mut p = cmd::READ_ENTRY.to_be_bytes().to_vec();
    p.extend_from_slice(&[SELECTOR, mode::NORMAL, table]);
    p.extend_from_slice(&entry.to_be_bytes());
    packet(&p)
}

/// The announce request: the length of the compressed stream and the length of the image.
pub fn announce_message(transfer_length: u32, image_length: u32) -> Vec<u8> {
    let mut p = cmd::ANNOUNCE.to_be_bytes().to_vec();
    p.extend_from_slice(&[SELECTOR, mode::NORMAL]);
    p.extend_from_slice(&transfer_length.to_be_bytes());
    p.extend_from_slice(&image_length.to_be_bytes());
    packet(&p)
}

/// The unlock frame of the locked toy radio **without the secret**: the phrase field holds zero bytes. The kit fills the
/// declared field with the supplied secret and recomputes the checksum.
pub fn unlock_request() -> Vec<u8> {
    let mut f = vec![UNLOCK_SYNC, 0, 0, 0, 0];
    f.push(checksum(&f));
    f
}

/// The re-lock frame of the locked toy radio.
pub fn relock_request() -> Vec<u8> {
    let mut f = vec![RELOCK_SYNC];
    f.push(checksum(&f));
    f
}

/// The made-up set-secret frame: two length-prefixed text fields of four bytes (the old and the new text). Nothing
/// sends it; tests use it to show that the gate refuses it.
pub fn setsecret_request(old: &str, new: &str) -> Vec<u8> {
    let field = |t: &str| {
        let mut b = t.as_bytes().to_vec();
        b.resize(4, b' ');
        b
    };
    let mut f = vec![SETSECRET_SYNC, old.len().min(4) as u8];
    f.extend(field(old));
    f.push(new.len().min(4) as u8);
    f.extend(field(new));
    f.push(checksum(&f));
    f
}

/// Whether `answer` accepts an unlock: a good answer to the unlock command.
pub fn accepts_unlock(answer: &[u8]) -> bool {
    check_answer(cmd::UNLOCK, answer).is_ok()
}

/// Whether `answer` accepts a re-lock: a good answer to the re-lock command.
pub fn accepts_relock(answer: &[u8]) -> bool {
    check_answer(cmd::RELOCK, answer).is_ok()
}

/// The answer packet of a radio: the request's command with the top bit set, the selector, the status and the body.
pub fn answer(command: u16, status: u8, body: &[u8]) -> Vec<u8> {
    let mut p = (command | 0x8000).to_be_bytes().to_vec();
    p.extend_from_slice(&[SELECTOR, status]);
    p.extend_from_slice(body);
    packet(&p)
}

/// The body of a good answer to `command`, or why the answer is refused: a wrong checksum, a refusal of the radio, or
/// a complete answer of the wrong form.
pub fn check_answer(command: u16, frame: &[u8]) -> Result<&[u8], AnswerError> {
    let n = frame.len();
    if n < 8 {
        return Err(AnswerError::Unexpected);
    }
    if checksum(&frame[..n - 1]) != frame[n - 1] {
        return Err(AnswerError::Checksum);
    }
    let payload = &frame[3..n - 1];
    if frame[0] != SYNC
        || payload[..2] != (command | 0x8000).to_be_bytes()
        || payload[2] != SELECTOR
    {
        return Err(AnswerError::Unexpected);
    }
    match payload[3] {
        STATUS_OK => Ok(&payload[4..]),
        STATUS_NAK => Err(AnswerError::Nak),
        _ => Err(AnswerError::Unexpected),
    }
}

/// The protocol of the pack, parsed once from its `protocol.json`.
pub fn protocol() -> &'static Protocol {
    static P: OnceLock<Protocol> = OnceLock::new();
    P.get_or_init(|| Protocol::from_spec(tp_spec()).expect("the toypacket protocol is valid"))
}

/// The fixed padded framing of the block answers of [`read_fixed`].
pub fn fixed_framing() -> FixedPadded {
    FixedPadded::from_def(
        protocol()
            .framing(FIXED_FRAMING)
            .expect("the toypacket protocol has the fixed padded framing"),
    )
    .expect("the framing is fixed padded")
}

/// A fixed padded answer frame for the answer packet `packet` (its own checksum is dropped: the frame has its own),
/// with the checksum of `coverage`.
pub fn fixed_answer(packet: &[u8], coverage: Coverage) -> Vec<u8> {
    fixed_framing()
        .build_as(&packet[..packet.len() - 1], coverage)
        .expect("an answer packet fits the fixed frame")
}

/// The fixed padded framing of the stream blocks of [`write_padded`].
pub fn request_framing() -> FixedPadded {
    FixedPadded::from_def(
        protocol()
            .framing(REQUEST_FRAMING)
            .expect("the toypacket protocol has the padded request framing"),
    )
    .expect("the framing is fixed padded")
}

/// The padded form of the request packet `packet` (its own checksum stays in the valid bytes).
pub fn padded_request(packet: &[u8]) -> Vec<u8> {
    request_framing()
        .build(packet)
        .expect("a stream block packet fits the padded request frame")
}

/// Whether an identity writes padded: the made-up firmware of a listed model.
pub fn writes_padded(identity: &Identity) -> bool {
    identity.model == PADDED_MODEL && identity.firmware == PADDED_FIRMWARE
}

/// The hex text of bytes.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

enum Job {
    Read,
    Sized,
    Fixed,
    Entries(Vec<(u8, u16)>),
    Write(ApprovedImage),
    Served(Box<RequestServer>),
    Identify,
    /// Live items, one frame each: a set when `set`, a get otherwise.
    Live {
        set: bool,
        commands: Vec<(ItemDef, String)>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Enter,
    Ident,
    Read(usize),
    Entry(usize),
    Live(usize),
    Announce,
    Stream(usize),
    Stamp,
    Request,
    Served,
    Leave,
}

/// A toypacket machine: [`read_image`], [`read_entries`] or [`write_image`].
pub struct TpMachine {
    core: Core,
    job: Job,
    phase: Phase,
    blocks: Vec<Block>,
    image: Vec<u8>,
    stream: Vec<Block>,
    compressed: Vec<u8>,
    values: Vec<(String, Value)>,
    identity: Option<Identity>,
    enter: Resolved,
    ident: Resolved,
    read: Option<Resolved>,
    entry: Option<Resolved>,
    live: Option<Resolved>,
    announce: Option<Resolved>,
    write: Option<Resolved>,
    request: Option<Resolved>,
    served_at: (u16, u16),
    served: usize,
    leave: Resolved,
    mode: Mode,
    /// Whether the stream blocks go out in the padded request framing (schema 0.3.22).
    padded: bool,
    /// The operator value of a stamped write, its slot and the resolved step (schema 0.3.27, P52).
    stamp: Option<(OperatorSlot, u64, Resolved)>,
}

impl TpMachine {
    fn build(sequence: &str, job: Job) -> Result<TpMachine, ProtoError> {
        let p = protocol();
        let seq = p.sequence(sequence, SequenceKind::Packet)?;
        let step = |s: &str| -> Result<Option<Resolved>, ProtoError> {
            seq.steps
                .iter()
                .any(|x| x == s)
                .then(|| p.resolve(s))
                .transpose()
        };
        let need = |s: &str| -> Result<Resolved, ProtoError> {
            step(s)?.ok_or_else(|| ProtoError::Spec {
                step: sequence.to_string(),
                message: format!("the sequence has no step {s:?}"),
            })
        };
        let plan = p.block_plan()?;
        let blocks = match (&job, plan.growth) {
            (Job::Entries(_) | Job::Identify | Job::Live { .. }, _) => Vec::new(),
            (Job::Sized, Some(g)) => vec![g.first_block()],
            (Job::Sized, None) => {
                return Err(ProtoError::Spec {
                    step: sequence.to_string(),
                    message: "the block plan has no read_growth".to_string(),
                })
            }
            _ => plan.read.clone(),
        };
        let read_step = match job {
            Job::Sized => READ_SIZED_STEP,
            Job::Fixed => READ_FIXED_STEP,
            _ => "read_block",
        };
        Ok(TpMachine {
            core: Core::new(p.clone()),
            image: vec![0; plan.image_size],
            blocks,
            enter: need("enter")?,
            ident: need("ident")?,
            leave: need("leave")?,
            read: if matches!(job, Job::Entries(_) | Job::Identify | Job::Live { .. }) {
                None
            } else {
                Some(need(read_step)?)
            },
            entry: if matches!(job, Job::Entries(_)) {
                Some(need("read_entry")?)
            } else {
                None
            },
            live: match &job {
                Job::Live { set: true, .. } => Some(need("live_set")?),
                Job::Live { set: false, .. } => Some(need("live_get")?),
                _ => None,
            },
            announce: if matches!(job, Job::Write(_)) {
                Some(need("announce")?)
            } else {
                None
            },
            write: if matches!(job, Job::Write(_) | Job::Served(_)) {
                Some(need("write_block")?)
            } else {
                None
            },
            request: match &job {
                Job::Served(s) => Some(need(&s.decl().request_step)?),
                _ => None,
            },
            served_at: (0, 0),
            served: 0,
            mode: Mode::NotEntered,
            padded: false,
            stamp: None,
            job,
            phase: Phase::Enter,
            stream: Vec::new(),
            compressed: Vec::new(),
            values: Vec::new(),
            identity: None,
        })
    }

    fn progress(out: &mut Vec<Action>, step: &str, done: usize, total: usize) {
        out.push(Action::Progress {
            step: step.to_string(),
            done,
            total,
        });
    }

    fn go(&mut self, phase: Phase, now: Millis, out: &mut Vec<Action>) {
        self.phase = phase;
        match phase {
            Phase::Enter => {
                let f = message(
                    cmd::ENTER,
                    mode::PROGRAMMING,
                    0,
                    PASSWORD.len() as u16,
                    PASSWORD,
                );
                self.core.send(out, now, &self.enter, f, (None, None));
            }
            Phase::Ident => {
                let f = message(cmd::IDENT, mode::NORMAL, 0, 0, &[]);
                self.core.send(out, now, &self.ident, f, (None, None));
            }
            Phase::Read(i) => match self.blocks.get(i).copied() {
                Some(b) => {
                    let f = message(
                        cmd::READ,
                        mode::NORMAL,
                        b.address as u16,
                        b.length as u16,
                        &[],
                    );
                    if let Some(step) = &self.read {
                        self.core.send(out, now, step, f, (Some(b.address), None));
                    }
                }
                None => match &self.job {
                    Job::Served(s) => {
                        out.push(Action::SaveBackup(s.backup().to_vec()));
                        self.go(Phase::Request, now, out);
                    }
                    Job::Write(a) => {
                        out.push(Action::SaveBackup(a.backup().to_vec()));
                        self.compressed = compress(a.image());
                        let size = self.blocks.first().map_or(1, |b| b.length);
                        self.stream = (0..self.compressed.len())
                            .step_by(size)
                            .map(|a| Block {
                                address: a as u32,
                                length: size.min(self.compressed.len() - a),
                            })
                            .collect();
                        let f =
                            announce_message(self.compressed.len() as u32, a.image().len() as u32);
                        if let Some(step) = &self.announce {
                            self.phase = Phase::Announce;
                            self.core.send(out, now, step, f, (None, None));
                        }
                    }
                    _ => self.go(Phase::Leave, now, out),
                },
            },
            Phase::Entry(i) => match self.job_entry(i) {
                Some((t, e)) => {
                    let f = entry_message(t, e);
                    if let Some(step) = &self.entry {
                        let key = format!("{t}/{e}");
                        self.core.send(out, now, step, f, (None, Some(&key)));
                    }
                }
                None => self.go(Phase::Leave, now, out),
            },
            Phase::Live(i) => match self.live_command(i) {
                Some((set, item, text)) => {
                    let f = live_message(set, &text);
                    if let Some(step) = &self.live {
                        self.core.send(out, now, step, f, (None, Some(&item.key)));
                    }
                }
                None => self.go(Phase::Leave, now, out),
            },
            Phase::Announce | Phase::Served => {}
            Phase::Stamp => {
                if let Some((slot, value, step)) = &self.stamp {
                    let f = message(cmd::STAMP, mode::NORMAL, 0, 0, &[]);
                    match slot.fill(&f, *value) {
                        Some(f) => self
                            .core
                            .send(out, now, step, f, (Some(*value as u32), None)),
                        None => self.core.fail(out, Reason::UnexpectedAnswer),
                    }
                }
            }
            Phase::Request => {
                if let Some(step) = &self.request {
                    self.core
                        .expect(out, now, step, step.timeout_ms, &step.key, None);
                }
            }
            Phase::Stream(i) => match self.stream.get(i).copied() {
                Some(b) => {
                    let a = b.address as usize;
                    let mut f = message(
                        cmd::WRITE,
                        mode::NORMAL,
                        b.address as u16,
                        b.length as u16,
                        &self.compressed[a..a + b.length],
                    );
                    if self.padded {
                        f = padded_request(&f);
                    }
                    if let Some(step) = &self.write {
                        self.core.send(out, now, step, f, (Some(b.address), None));
                    }
                }
                None if self.stamp.is_some() => self.go(Phase::Stamp, now, out),
                None => self.go(Phase::Leave, now, out),
            },
            Phase::Leave => {
                let f = message(cmd::LEAVE, mode::NORMAL, 0, 0, &[]);
                self.core.send(out, now, &self.leave, f, (None, None));
                self.mode = Mode::Leaving;
            }
        }
    }

    /// The radio's request arrived: serve the slice it asks for, end the data phase or fail on a frame that is none.
    fn requested(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        let Job::Served(server) = &self.job else {
            return;
        };
        let reply = server.on_request(&frame, |address, bytes| {
            message(
                cmd::WRITE,
                mode::NORMAL,
                address as u16,
                bytes.len() as u16,
                bytes,
            )
        });
        match reply {
            Reply::End => self.go(Phase::Leave, now, out),
            Reply::Unexpected => self.core.fail(out, Reason::UnexpectedAnswer),
            Reply::Serve(served) => {
                // a served request always decoded; the zero request keeps the type total
                let at = server
                    .decl()
                    .decode_request(&frame)
                    .unwrap_or(rigpack_proto::Request {
                        address: 0,
                        count: 0,
                    });
                self.served_at = (at.address as u16, at.count as u16);
                if let Some(step) = &self.write {
                    send_served(
                        &mut self.core,
                        out,
                        now,
                        step,
                        served,
                        (Some(at.address), None),
                    );
                }
                self.phase = Phase::Served;
            }
        }
    }

    /// The first block of a sized read arrived: grow the plan from its header. A header outside the limits fails the
    /// run with `image-size` at the sized read step, address 0; `false` then.
    fn grow(&mut self, out: &mut Vec<Action>) -> bool {
        let growth = self
            .core
            .protocol()
            .block_plan()
            .ok()
            .and_then(|p| p.growth);
        let grown = growth.and_then(|g| g.plan(&self.image[..g.block_size]).ok());
        match grown {
            Some(plan) => {
                self.blocks = plan.blocks;
                true
            }
            None => {
                self.core
                    .fail_at(out, Reason::ImageSize, READ_SIZED_STEP, Some(0), None);
                false
            }
        }
    }

    fn job_entry(&self, i: usize) -> Option<(u8, u16)> {
        match &self.job {
            Job::Entries(list) => list.get(i).copied(),
            _ => None,
        }
    }

    /// The live command `i`: whether it sets, its item and the text it sends.
    fn live_command(&self, i: usize) -> Option<(bool, ItemDef, String)> {
        match &self.job {
            Job::Live { set, commands } => commands
                .get(i)
                .map(|(item, text)| (*set, item.clone(), text.clone())),
            _ => None,
        }
    }

    fn judge(&mut self, frame: &[u8]) -> Result<(), AnswerError> {
        match self.phase {
            Phase::Enter => check_answer(cmd::ENTER, frame).map(|_| ()),
            Phase::Ident => {
                let body = check_answer(cmd::IDENT, frame)?;
                if body.len() == 13 && body[0] == CLASS_NORMAL {
                    if matches!(self.job, Job::Identify) {
                        self.identity =
                            Some(ident_identity(&body[1..]).ok_or(AnswerError::Unexpected)?);
                    }
                    Ok(())
                } else {
                    Err(AnswerError::Unexpected)
                }
            }
            Phase::Read(i) => {
                let b = self.blocks[i];
                let a = b.address as usize;
                let rebuilt;
                let frame = if matches!(self.job, Job::Fixed) {
                    // the framer verified the frame; the valid bytes are a packet without its checksum
                    let mut valid = fixed_framing()
                        .parse(frame)
                        .map_err(|_| AnswerError::Checksum)?
                        .valid;
                    valid.push(checksum(&valid));
                    rebuilt = valid;
                    &rebuilt[..]
                } else {
                    frame
                };
                let body = check_answer(cmd::READ, frame)?;
                let head = message_head(b.address as u16, b.length as u16);
                if body.len() != 4 + b.length || body[..4] != head {
                    return Err(AnswerError::Unexpected);
                }
                let backup = match &self.job {
                    Job::Write(approved) => Some(approved.backup()),
                    Job::Served(server) => Some(server.backup()),
                    _ => None,
                };
                if let Some(backup) = backup {
                    if backup[a..a + b.length] != body[4..] {
                        return Err(AnswerError::Unexpected);
                    }
                }
                self.image[a..a + b.length].copy_from_slice(&body[4..]);
                Ok(())
            }
            Phase::Entry(i) => {
                let (t, e) = self.job_entry(i).unwrap_or_default();
                let body = check_answer(cmd::READ_ENTRY, frame)?;
                let ok = body.len() >= 4
                    && body[0] == t
                    && body[1..3] == e.to_be_bytes()
                    && body.len() == 4 + body[3] as usize;
                if !ok {
                    return Err(AnswerError::Unexpected);
                }
                self.values
                    .push((format!("{t}/{e}"), Value::from(hex(&body[4..]))));
                Ok(())
            }
            Phase::Live(i) => {
                let Some((set, item, text)) = self.live_command(i) else {
                    return Err(AnswerError::Unexpected);
                };
                if set {
                    let body = check_answer(cmd::LIVE_SET, frame)?;
                    let expected = if item.set_answer == "echo" {
                        text.as_str()
                    } else {
                        item.set_answer.as_str()
                    };
                    return if body == expected.as_bytes() {
                        Ok(())
                    } else {
                        Err(AnswerError::Unexpected)
                    };
                }
                let body = check_answer(cmd::LIVE_GET, frame)?;
                let value = body
                    .strip_prefix(item.answer_prefix.as_bytes())
                    .and_then(|payload| decode_live(&item.key, payload))
                    .ok_or(AnswerError::Unexpected)?;
                self.values.push((item.key, value));
                Ok(())
            }
            Phase::Announce => match check_answer(cmd::ANNOUNCE, frame)? {
                [] => Ok(()),
                _ => Err(AnswerError::Unexpected),
            },
            Phase::Stream(i) => {
                let b = self.stream[i];
                let body = check_answer(cmd::WRITE, frame)?;
                if body == message_head(b.address as u16, b.length as u16) {
                    Ok(())
                } else {
                    Err(AnswerError::Unexpected)
                }
            }
            Phase::Stamp => {
                let value = self.stamp.as_ref().map_or(0, |s| s.1);
                let body = check_answer(cmd::STAMP, frame)?;
                if body == message_head(value as u16, 0) {
                    Ok(())
                } else {
                    Err(AnswerError::Unexpected)
                }
            }
            Phase::Served => {
                let body = check_answer(cmd::WRITE, frame)?;
                if body == message_head(self.served_at.0, self.served_at.1) {
                    Ok(())
                } else {
                    Err(AnswerError::Unexpected)
                }
            }
            // a request is no answer: `request` judges it
            Phase::Request => Ok(()),
            Phase::Leave => match check_answer(cmd::LEAVE, frame)? {
                [] => Ok(()),
                _ => Err(AnswerError::Unexpected),
            },
        }
    }
}

fn message_head(address: u16, length: u16) -> [u8; 4] {
    let (a, l) = (address.to_be_bytes(), length.to_be_bytes());
    [a[0], a[1], l[0], l[1]]
}

impl Flow for TpMachine {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn mode(&self) -> Mode {
        self.mode
    }

    fn leave_frame(&self) -> Option<LeaveFrame> {
        Some(LeaveFrame {
            frame: Self::leave_message(),
            step: self.leave.key.clone(),
            timeout_ms: self.leave.timeout_ms,
        })
    }

    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        let mut framer = framer_for(&self.leave.framing);
        framer.push(bytes).is_ok_and(|frames| {
            frames
                .iter()
                .any(|f| matches!(check_answer(cmd::LEAVE, f), Ok([])))
        })
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        let approved = match &self.job {
            Job::Write(a) => Some(a.image()),
            Job::Served(s) => Some(s.approved()),
            _ => None,
        };
        if let Some(a) = approved {
            if a.len() != self.image.len() {
                self.core
                    .fail_at(out, Reason::ImageSize, "image_size", None, None);
                return;
            }
        }
        self.core.configure(out);
        self.go(Phase::Enter, now, out);
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        if self.phase == Phase::Request {
            self.requested(frame, now, out);
            return;
        }
        if self.phase == Phase::Enter && asks_for_password(&frame) {
            // the radio is in its mode and wants a password; the pack has no password mode: refuse, send nothing more
            self.mode = Mode::Entered;
            self.core.fail_at(
                out,
                Reason::Nak,
                &self.enter.key,
                None,
                Some(PASSWORD_REQUESTED.to_string()),
            );
            return;
        }
        if let Err(e) = self.judge(&frame) {
            self.core.fail(out, Reason::from(e));
            return;
        }
        let next = match self.phase {
            Phase::Enter => {
                self.mode = Mode::Entered;
                Phase::Ident
            }
            Phase::Ident if matches!(self.job, Job::Entries(_)) => Phase::Entry(0),
            Phase::Ident if matches!(self.job, Job::Identify) => Phase::Leave,
            Phase::Ident if matches!(self.job, Job::Live { .. }) => Phase::Live(0),
            Phase::Ident => Phase::Read(0),
            Phase::Read(i) => {
                if i == 0 && matches!(self.job, Job::Sized) && !self.grow(out) {
                    return;
                }
                let step = self.read.as_ref().map_or("read_block", |r| r.key.as_str());
                Self::progress(out, step, i + 1, self.blocks.len());
                Phase::Read(i + 1)
            }
            Phase::Entry(i) => Phase::Entry(i + 1),
            Phase::Live(i) => Phase::Live(i + 1),
            Phase::Announce => Phase::Stream(0),
            Phase::Stamp => Phase::Leave,
            Phase::Stream(i) => {
                Self::progress(out, "write_block", i + 1, self.stream.len());
                Phase::Stream(i + 1)
            }
            Phase::Request => return,
            Phase::Served => {
                self.served += 1;
                Phase::Request
            }
            Phase::Leave => {
                self.mode = Mode::Left;
                let outcome = match &self.job {
                    Job::Read | Job::Fixed => Outcome::Image(std::mem::take(&mut self.image)),
                    Job::Sized => {
                        let total = self
                            .blocks
                            .last()
                            .map_or(0, |b| b.address as usize + b.length);
                        let mut image = std::mem::take(&mut self.image);
                        image.truncate(total);
                        Outcome::Image(image)
                    }
                    Job::Entries(_) => Outcome::Values(std::mem::take(&mut self.values)),
                    Job::Live { set: false, .. } => {
                        Outcome::Values(std::mem::take(&mut self.values))
                    }
                    Job::Write(_) | Job::Served(_) | Job::Live { set: true, .. } => {
                        Outcome::Completed
                    }
                    Job::Identify => match self.identity.take() {
                        Some(identity) => Outcome::Identity(identity),
                        None => Outcome::Completed,
                    },
                };
                self.core.finish(out, outcome);
                return;
            }
        };
        self.go(next, now, out);
    }
}

impl TpMachine {
    fn leave_message() -> Vec<u8> {
        message(cmd::LEAVE, mode::NORMAL, 0, 0, &[])
    }
}

/// The largest value of the live item `key`.
fn live_maximum(key: &str) -> Option<u64> {
    LIVE_MAXIMA.iter().find(|(k, _)| *k == key).map(|(_, m)| *m)
}

/// The value in the payload of a live get answer: decimal digits within the item's range.
pub(crate) fn decode_live(key: &str, payload: &[u8]) -> Option<Value> {
    let n: u64 = std::str::from_utf8(payload).ok()?.parse().ok()?;
    (n <= live_maximum(key)?).then(|| Value::from(n))
}

fn live_item(sequence: &str, key: &str) -> Result<ItemDef, ProtoError> {
    protocol()
        .item(key)
        .cloned()
        .ok_or_else(|| ProtoError::Spec {
            step: sequence.to_string(),
            message: format!("unknown live item {key:?}"),
        })
}

/// A machine that reads the live items `keys` (enter, ident, one frame per item, leave). It ends with their values in
/// this order. A key the spec does not list is refused.
pub fn live_get(keys: &[&str]) -> Result<TpMachine, ProtoError> {
    let commands = keys
        .iter()
        .map(|k| live_item("tp_live_get", k).map(|i| (i.clone(), i.get)))
        .collect::<Result<Vec<_>, _>>()?;
    TpMachine::build(
        "tp_live_get",
        Job::Live {
            set: false,
            commands,
        },
    )
}

/// The message of one live command: `text` as the data of a get or a set.
fn live_message(set: bool, text: &str) -> Vec<u8> {
    let code = if set { cmd::LIVE_SET } else { cmd::LIVE_GET };
    message(code, mode::NORMAL, 0, text.len() as u16, text.as_bytes())
}

/// The items of `pairs` with the text each set sends.
fn live_set_commands(pairs: &[(&str, Value)]) -> Result<Vec<(ItemDef, String)>, ProtoError> {
    pairs
        .iter()
        .map(|(key, value)| {
            let item = live_item("tp_live_set", key)?;
            let n = value
                .as_u64()
                .filter(|n| live_maximum(key).is_some_and(|m| *n <= m))
                .ok_or_else(|| ProtoError::Spec {
                    step: "tp_live_set".to_string(),
                    message: format!("the value of {key:?} cannot be encoded"),
                })?;
            let text = item.set.replace("{value}", &n.to_string());
            Ok((item, text))
        })
        .collect()
}

/// A machine that sets the live items of `pairs`; each item is acknowledged before the next is sent. A key the spec
/// does not list, or a value that is no whole number within the item's range, is refused.
pub fn live_set(pairs: &[(&str, Value)]) -> Result<TpMachine, ProtoError> {
    let commands = live_set_commands(pairs)?;
    TpMachine::build(
        "tp_live_set",
        Job::Live {
            set: true,
            commands,
        },
    )
}

/// The set frames [`live_set`] sends for `pairs`, in order. It refuses what [`live_set`] refuses.
pub fn live_set_frames(pairs: &[(&str, Value)]) -> Result<Vec<Vec<u8>>, ProtoError> {
    Ok(live_set_commands(pairs)?
        .iter()
        .map(|(_, text)| live_message(true, text))
        .collect())
}

/// Whether `frame` is an answer to enter that asks for a password: a whole packet whose status byte is
/// [`STATUS_PASSWORD`].
fn asks_for_password(frame: &[u8]) -> bool {
    let n = frame.len();
    n >= 8
        && checksum(&frame[..n - 1]) == frame[n - 1]
        && frame[0] == SYNC
        && frame[3..5] == (cmd::ENTER | 0x8000).to_be_bytes()
        && frame[5] == SELECTOR
        && frame[6] == STATUS_PASSWORD
}

/// A machine that reads the whole image from the radio (sequence `tp_read_image`).
pub fn read_image() -> Result<TpMachine, ProtoError> {
    TpMachine::build("tp_read_image", Job::Read)
}

/// A machine that reads the image whose total size comes from its header (sequence `tp_read_sized`). The first block
/// is read, the plan grows from its size field and the remaining blocks follow. The outcome is `Image` of the grown
/// size.
pub fn read_sized() -> Result<TpMachine, ProtoError> {
    TpMachine::build("tp_read_sized", Job::Sized)
}

/// A machine that reads the whole image by address with every block answer in the fixed padded framing (sequence
/// `tp_read_fixed`, schema 0.3.18, P38). It sends the same requests as [`read_image`]; an answer that verifies under
/// neither coverage ends the run with `checksum` at the step `read_block_fixed`, with the block's address.
pub fn read_fixed() -> Result<TpMachine, ProtoError> {
    TpMachine::build("tp_read_fixed", Job::Fixed)
}

/// A machine that reads the table records `entries` (table id, entry id) from the radio (sequence
/// `tp_read_entries`). The outcome is `Values`: the key `<table>/<id>` and the record bytes as hex.
pub fn read_entries(entries: &[(u8, u16)]) -> Result<TpMachine, ProtoError> {
    TpMachine::build("tp_read_entries", Job::Entries(entries.to_vec()))
}

/// A machine that writes an approved image to the radio (sequence `tp_write_image`). There is no constructor that
/// takes raw image bytes: the image policy of the pack approves the image against its backup first
/// ([`crate::driver::approve`]).
pub fn write_image(image: ApprovedImage) -> Result<TpMachine, ProtoError> {
    TpMachine::build("tp_write_image", Job::Write(image))
}

/// A machine that writes an approved image like [`write_image`] and then sends the stamp frame (sequence
/// `tp_write_stamped`, schema 0.3.27, P52): `value`, which the driver checked against `slot`, is filled into the declared
/// field of the frame. The filled frame passes the write-path gate like any other (rule `wr_stamp`). Only identities with
/// the slot use it.
pub fn write_stamped(
    image: ApprovedImage,
    slot: OperatorSlot,
    value: u64,
) -> Result<TpMachine, ProtoError> {
    let mut m = TpMachine::build("tp_write_stamped", Job::Write(image))?;
    let step = m.core.protocol().resolve(&slot.step)?;
    m.stamp = Some((slot, value, step));
    Ok(m)
}

/// A machine that writes an approved image like [`write_image`] (sequence `tp_write_padded`, schema 0.3.22, P38), but
/// sends every stream block in the padded request framing: the whole packet as the valid bytes, padding, a trailing
/// sum8. All other frames of the write stay plain packets. Only [`writes_padded`] identities use it.
pub fn write_padded(image: ApprovedImage) -> Result<TpMachine, ProtoError> {
    let mut m = TpMachine::build("tp_write_padded", Job::Write(image))?;
    m.padded = true;
    Ok(m)
}

/// A machine that writes an approved image to the radio at the radio's requests (the sequence of the declaration `decl`,
/// schema 0.3.15, P26). Like [`write_image`] it takes only an [`ApprovedImage`]: the server inside holds no other image
/// to serve from.
pub fn write_requested(decl: RequestWrite, image: ApprovedImage) -> Result<TpMachine, ProtoError> {
    let sequence = decl.sequence.clone();
    TpMachine::build(
        &sequence,
        Job::Served(Box::new(RequestServer::new(decl, image))),
    )
}

/// A machine that asks the radio who it is (sequence `tp_identify`: enter, ident, leave). The outcome is `Identity`,
/// with the model code and the firmware of the ident answer and the size of the pack's read plan. A radio with the
/// maintenance identity fails the machine at the ident step.
pub fn identify() -> Result<TpMachine, ProtoError> {
    TpMachine::build("tp_identify", Job::Identify)
}

/// The hooks of the diagnostic read (schema 0.3.20, P40): the frames are packets of the plain layout, the mode field of
/// a size query and of a chunk read holds the region number.
pub struct TpDiagnostic;

impl DiagnosticHooks for TpDiagnostic {
    fn enter_frame(&self) -> Vec<u8> {
        message(cmd::DIAG_ENTER, mode::DIAGNOSTIC, 0, 0, &[])
    }

    fn enter_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        match check_answer(cmd::DIAG_ENTER, frame)? {
            [] => Ok(()),
            _ => Err(AnswerError::Unexpected),
        }
    }

    fn size_frame(&self, region: u32) -> Vec<u8> {
        message(cmd::DIAG_SIZE, region as u8, 0, 0, &[])
    }

    fn size_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        check_answer(cmd::DIAG_SIZE, frame).map(<[u8]>::to_vec)
    }

    fn chunk_frame(&self, region: u32, offset: usize, length: usize) -> Vec<u8> {
        message(
            cmd::DIAG_READ,
            region as u8,
            offset as u16,
            length as u16,
            &[],
        )
    }

    fn chunk_answer(
        &self,
        frame: &[u8],
        offset: usize,
        length: usize,
    ) -> Result<Vec<u8>, AnswerError> {
        let body = check_answer(cmd::DIAG_READ, frame)?;
        if body.len() < 4 || body[..4] != message_head(offset as u16, length as u16) {
            return Err(AnswerError::Unexpected);
        }
        Ok(body[4..].to_vec())
    }

    fn leave_frame(&self) -> Vec<u8> {
        message(cmd::LEAVE, mode::NORMAL, 0, 0, &[])
    }

    fn leave_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        match check_answer(cmd::LEAVE, frame)? {
            [] => Ok(()),
            _ => Err(AnswerError::Unexpected),
        }
    }
}

/// A machine that reads the diagnostic region `region` (schema 0.3.20, P40). The outcome is `Image` of the region
/// bytes; the driver saves it as a diagnostic blob, never as an image.
pub fn diagnostic_read(region: u32) -> Result<DiagnosticRead<TpDiagnostic>, ProtoError> {
    DiagnosticRead::read(protocol(), region, TpDiagnostic)
}

/// The hooks of the record read (schema 0.3.20, P46): the table id is the record id, the entry id the sub-selector.
pub struct TpRecord;

impl RecordHooks for TpRecord {
    fn request_frame(&self, id: u32, sub: u32) -> Vec<u8> {
        entry_message(id as u8, sub as u16)
    }

    fn record_answer(&self, id: u32, sub: u32, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        let body = check_answer(cmd::READ_ENTRY, frame)?;
        let ok = body.len() >= 4
            && body[0] == id as u8
            && body[1..3] == (sub as u16).to_be_bytes()
            && body.len() == 4 + body[3] as usize;
        if ok {
            Ok(body[4..].to_vec())
        } else {
            Err(AnswerError::Unexpected)
        }
    }
}

/// A machine that reads the record `id` and `sub` (schema 0.3.20, P46). The outcome is `Image` of the record bytes.
pub fn record_read(id: u32, sub: u32) -> Result<RecordRead<TpRecord>, ProtoError> {
    RecordRead::read(protocol(), id, sub, TpRecord)
}

/// The hooks of the file session (schema 0.3.23, P42): made-up frames. A name is ASCII, padded with spaces in the
/// answer; the chunk address is the chunk index.
pub struct TpFiles;

fn be16(b: &[u8]) -> usize {
    (usize::from(b[0]) << 8) | usize::from(b[1])
}

impl FileHooks for TpFiles {
    fn open_frame(&self) -> Vec<u8> {
        message(cmd::FILE_OPEN, mode::FILE_READ, 0, 0, &[])
    }

    fn open_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        match check_answer(cmd::FILE_OPEN, frame)? {
            [] => Ok(()),
            _ => Err(AnswerError::Unexpected),
        }
    }

    fn count_frame(&self) -> Vec<u8> {
        message(cmd::FILE_COUNT, mode::NORMAL, 0, 0, &[])
    }

    fn count_answer(&self, frame: &[u8]) -> Result<usize, AnswerError> {
        match check_answer(cmd::FILE_COUNT, frame)? {
            [n] => Ok(usize::from(*n)),
            _ => Err(AnswerError::Unexpected),
        }
    }

    fn entry_frame(&self, index: usize) -> Vec<u8> {
        message(cmd::FILE_ENTRY, mode::NORMAL, index as u16, 0, &[])
    }

    fn entry_answer(&self, frame: &[u8]) -> Result<FileEntry, AnswerError> {
        let body = check_answer(cmd::FILE_ENTRY, frame)?;
        if body.len() < 3 {
            return Err(AnswerError::Unexpected);
        }
        let name = String::from_utf8(body[3..].to_vec())
            .map_err(|_| AnswerError::Unexpected)?
            .trim_end_matches(' ')
            .to_string();
        Ok(FileEntry {
            index: usize::from(body[0]),
            name,
            size: be16(&body[1..3]),
        })
    }

    fn select_frame(&self, name: &str) -> Vec<u8> {
        message(
            cmd::FILE_SELECT,
            mode::NORMAL,
            0,
            name.len() as u16,
            name.as_bytes(),
        )
    }

    fn select_answer(&self, frame: &[u8]) -> Result<usize, AnswerError> {
        match check_answer(cmd::FILE_SELECT, frame)? {
            [a, b] => Ok(be16(&[*a, *b])),
            _ => Err(AnswerError::Unexpected),
        }
    }

    fn chunk_frame(&self, address: usize, length: usize) -> Vec<u8> {
        message(
            cmd::FILE_READ,
            mode::NORMAL,
            address as u16,
            length as u16,
            &[],
        )
    }

    fn chunk_answer(&self, frame: &[u8]) -> Result<(usize, Vec<u8>), AnswerError> {
        let body = check_answer(cmd::FILE_READ, frame)?;
        if body.len() < 2 {
            return Err(AnswerError::Unexpected);
        }
        Ok((be16(&body[..2]), body[2..].to_vec()))
    }

    fn close_frame(&self) -> Vec<u8> {
        message(cmd::FILE_CLOSE, mode::NORMAL, 0, 0, &[])
    }

    fn close_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        match check_answer(cmd::FILE_CLOSE, frame)? {
            [] => Ok(()),
            _ => Err(AnswerError::Unexpected),
        }
    }
}

/// A machine that lists the files of the radio (schema 0.3.23, P42). The outcome is `Values`: one item per entry.
pub fn files_list() -> Result<FileSession<TpFiles>, ProtoError> {
    FileSession::list(protocol(), TpFiles)
}

/// A machine that exports the file `index` of the list (schema 0.3.23, P42). The outcome is `Image` of the bytes.
pub fn files_export(index: usize) -> Result<FileSession<TpFiles>, ProtoError> {
    FileSession::export(protocol(), index, TpFiles)
}
