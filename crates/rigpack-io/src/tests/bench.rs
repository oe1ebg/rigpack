//! The one test bench of the driver's unit tests (test-only): a fake radio behind a test transport on a virtual
//! clock, shared by the opener, its links and the clock.
//!
//! * [`Bench`]: a byte-stream link to the toyclone fake radio. Knobs make opens fail or stay silent, sends find the
//!   radio gone, the line refuse a setting or a receive fail; a [`Cut`] takes the link away on a given send or
//!   receive of a given line, after which every frame handed to the dead link is counted. Every link call counts
//!   against a call budget, so a driver that loops on a dead link fails the test instead of hanging it.
//! * [`PacketBench`]: a packet link to the toypacket fake radio, with failing opens and the same cuts.
//!
//! Data-free: the images are built here (header and zeros).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toypacket::fake_radio::{FakeRadio as PacketRadio, Reply, Who};
use rigpack_proto::{GatePath, GatedFrame, Millis};

use crate::{
    Clock, Control, IoError, Opener, PacketOpener, PacketTransport, SentFrame, StreamTransport,
};

pub(crate) const SIZE_A: usize = 1734;
pub(crate) const SIZE_B: usize = 3334;
/// The answer latency of the test links.
pub(crate) const LATENCY: Millis = 3;
/// Link calls (send and receive) a run may make before the test stops it.
pub(crate) const BUDGET: usize = 10_000;

/// An image of the made-up TC-1: magic, model code, firmware, zeros.
pub(crate) fn image(model: &str, firmware: &str, size: usize) -> Vec<u8> {
    let mut v = vec![0u8; size];
    v[..4].copy_from_slice(b"TCIM");
    v[4..8].copy_from_slice(model.as_bytes());
    let mut fw = firmware.as_bytes().to_vec();
    fw.resize(8, b' ');
    v[8..16].copy_from_slice(&fw);
    v
}

/// What the radio holds before the write.
pub(crate) fn held() -> Vec<u8> {
    image("TC1A", "1.01", SIZE_A)
}

/// The image to write: one channel byte changed.
pub(crate) fn edited() -> Vec<u8> {
    let mut v = held();
    v[200] = 0x5a;
    v
}

/// Where a link goes away: on the `send`-th send of the `open`-th line (both from 1), or on the receive after it.
#[derive(Clone, Copy)]
pub(crate) enum Cut {
    Send { open: usize, send: usize },
    Recv { open: usize, send: usize },
}

impl Cut {
    fn on_send(cut: Option<Cut>, open: usize, sends: usize) -> bool {
        matches!(cut, Some(Cut::Send { open: o, send }) if (o, send) == (open, sends))
    }

    fn on_recv(cut: Option<Cut>, open: usize, sends: usize) -> bool {
        matches!(cut, Some(Cut::Recv { open: o, send }) if (o, send) == (open, sends))
    }
}

/// What a stream link saw, in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ev {
    Open(Millis),
    Control(Millis, Control),
    Send(Millis, SentFrame),
}

#[derive(Default)]
pub(crate) struct Knobs {
    /// Open attempts (1 for the first) that fail with an io error.
    pub(crate) fail_opens: Vec<usize>,
    /// Open attempts whose link never answers.
    pub(crate) silent_opens: Vec<usize>,
    /// Sends (0 for the first) that fail with `Disconnected`.
    pub(crate) disconnect_sends: Vec<usize>,
    pub(crate) fail_apply: bool,
    pub(crate) recv_error: bool,
}

pub(crate) type Hook = Box<dyn FnMut(&SentFrame)>;
pub(crate) type Knob = Box<dyn Fn(&mut Knobs)>;

/// The toyclone fake radio behind a stream link, a virtual clock and what the links saw.
#[derive(Clone)]
pub(crate) struct Bench {
    pub(crate) radio: Rc<RefCell<FakeRadio>>,
    pub(crate) now: Rc<Cell<Millis>>,
    pub(crate) events: Rc<RefCell<Vec<Ev>>>,
    pub(crate) recvs: Rc<Cell<usize>>,
    pub(crate) knobs: Rc<RefCell<Knobs>>,
    pub(crate) hook: Rc<RefCell<Option<Hook>>>,
    cut: Option<Cut>,
    calls: Rc<Cell<usize>>,
    /// Frames handed to a link after it reported a disconnect.
    after_cut: Rc<Cell<usize>>,
    /// The number of frames that had reached the radio when the link went away.
    cut_at: Rc<Cell<Option<usize>>>,
}

impl Bench {
    pub(crate) fn new(radio: FakeRadio) -> Bench {
        Bench {
            radio: Rc::new(RefCell::new(radio)),
            now: Rc::new(Cell::new(0)),
            events: Rc::default(),
            recvs: Rc::default(),
            knobs: Rc::default(),
            hook: Rc::default(),
            cut: None,
            calls: Rc::default(),
            after_cut: Rc::default(),
            cut_at: Rc::default(),
        }
    }

    pub(crate) fn knobs(self, f: impl FnOnce(&mut Knobs)) -> Bench {
        f(&mut self.knobs.borrow_mut());
        self
    }

    /// The link goes away at `cut`.
    pub(crate) fn cut(mut self, cut: Cut) -> Bench {
        self.cut = Some(cut);
        self
    }

    pub(crate) fn clock(&self) -> TestClock {
        TestClock(Rc::clone(&self.now))
    }

    pub(crate) fn sent(&self) -> Vec<SentFrame> {
        self.events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                Ev::Send(_, f) => Some(f.clone()),
                _ => None,
            })
            .collect()
    }

    /// Frames that reached the radio: the line (from 1) they came on and their path.
    pub(crate) fn received(&self) -> Vec<(usize, GatePath)> {
        let mut line = 0;
        let mut out = Vec::new();
        for e in self.events.borrow().iter() {
            match e {
                Ev::Open(_) => line += 1,
                Ev::Send(_, f) => out.push((line, f.path)),
                Ev::Control(..) => {}
            }
        }
        out
    }

    pub(crate) fn opens(&self) -> Vec<Millis> {
        self.events
            .borrow()
            .iter()
            .filter_map(|e| match e {
                Ev::Open(t) => Some(*t),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn write_frames(&self) -> usize {
        self.sent()
            .iter()
            .filter(|f| f.path == GatePath::Write)
            .count()
    }

    pub(crate) fn block_writes(&self) -> usize {
        self.sent().iter().filter(|f| f.entry == "wr_block").count()
    }

    /// Nothing reached the radio after the cut, and nothing was handed to the dead link.
    pub(crate) fn nothing_after_cut(&self) {
        assert_eq!(self.after_cut.get(), 0);
        assert_eq!(self.cut_at.get(), Some(self.sent().len()));
    }

    fn step(&self) {
        self.calls.set(self.calls.get() + 1);
        assert!(self.calls.get() < BUDGET, "the driver keeps using the link");
    }
}

pub(crate) struct TestClock(pub(crate) Rc<Cell<Millis>>);

impl Clock for TestClock {
    fn sleep(&mut self, ms: Millis) {
        self.0.set(self.0.get() + ms);
    }
}

struct Link {
    bench: Bench,
    open: usize,
    sends: usize,
    silent: bool,
    dead: bool,
    pending: Option<(Millis, Vec<u8>)>,
}

impl Link {
    fn go_away(&mut self) -> crate::Result<Vec<u8>> {
        self.dead = true;
        self.bench.cut_at.set(Some(self.bench.sent().len()));
        Err(IoError::Disconnected)
    }
}

impl Opener for Bench {
    fn open(&mut self) -> crate::Result<Box<dyn StreamTransport>> {
        self.events.borrow_mut().push(Ev::Open(self.now.get()));
        let n = self.opens().len();
        let knobs = self.knobs.borrow();
        if knobs.fail_opens.contains(&n) {
            return Err(IoError::Io {
                operation: "open test".into(),
                source: std::io::Error::other("refused"),
            });
        }
        if !self.radio.borrow_mut().reopen() {
            return Err(IoError::Disconnected);
        }
        Ok(Box::new(Link {
            bench: self.clone(),
            open: n,
            sends: 0,
            silent: knobs.silent_opens.contains(&n),
            dead: false,
            pending: None,
        }))
    }
}

impl StreamTransport for Link {
    fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
        let b = self.bench.clone();
        b.step();
        if self.dead {
            b.after_cut.set(b.after_cut.get() + 1);
            return Err(IoError::Disconnected);
        }
        self.sends += 1;
        if Cut::on_send(b.cut, self.open, self.sends) {
            return self.go_away().map(drop);
        }
        let index = b.sent().len();
        if b.knobs.borrow().disconnect_sends.contains(&index) || !b.radio.borrow().connected() {
            return Err(IoError::Disconnected);
        }
        let f = SentFrame {
            path: frame.path(),
            entry: frame.entry().to_string(),
            bytes: frame.into_send(),
        };
        if let Some(h) = b.hook.borrow_mut().as_mut() {
            h(&f);
        }
        let answer = b.radio.borrow_mut().answer(&f.bytes);
        let now = b.now.get();
        b.events.borrow_mut().push(Ev::Send(now, f));
        self.pending = answer.filter(|_| !self.silent).map(|a| (now + LATENCY, a));
        Ok(())
    }

    fn recv(&mut self, deadline: Millis) -> crate::Result<Vec<u8>> {
        let b = self.bench.clone();
        b.recvs.set(b.recvs.get() + 1);
        b.step();
        if self.dead || Cut::on_recv(b.cut, self.open, self.sends) {
            return self.go_away();
        }
        if b.knobs.borrow().recv_error {
            return Err(IoError::Io {
                operation: "read".into(),
                source: std::io::Error::other("test"),
            });
        }
        if let Some((at, bytes)) = self.pending.take().filter(|(at, _)| *at <= deadline) {
            b.now.set(b.now.get().max(at));
            return Ok(bytes);
        }
        if !b.radio.borrow().connected() {
            return Err(IoError::Disconnected);
        }
        b.now.set(b.now.get().max(deadline));
        Err(IoError::Timeout)
    }

    fn now(&self) -> Millis {
        self.bench.now.get()
    }

    fn apply(&mut self, control: Control) -> crate::Result<()> {
        let b = &self.bench;
        if b.knobs.borrow().fail_apply {
            return Err(IoError::Unsupported("line".into()));
        }
        if let Control::Line(s) = &control {
            b.radio.borrow_mut().set_line_rate(s.rate);
        }
        b.events
            .borrow_mut()
            .push(Ev::Control(b.now.get(), control));
        Ok(())
    }
}

// ------------------------------------------------------------------------------------------------ packets

/// The toypacket fake radio behind a packet link, a virtual clock and what the links saw.
#[derive(Clone)]
pub(crate) struct PacketBench {
    pub(crate) radio: Rc<RefCell<PacketRadio>>,
    pub(crate) now: Rc<Cell<Millis>>,
    pub(crate) opens: Rc<Cell<usize>>,
    /// Open attempts (1 for the first) that fail.
    fail_opens: Rc<RefCell<Vec<usize>>>,
    cut: Option<Cut>,
    /// Frames that reached the radio: the line they came on and the frame.
    pub(crate) sent: Rc<RefCell<Vec<(usize, SentFrame)>>>,
    /// Receives: timeout and max_len.
    pub(crate) recvs: Rc<RefCell<Vec<(Millis, usize)>>>,
    pub(crate) sleeps: Rc<RefCell<Vec<Millis>>>,
    pub(crate) applied: Rc<RefCell<Vec<Control>>>,
    pub(crate) after_cut: Rc<Cell<usize>>,
}

impl PacketBench {
    pub(crate) fn new(radio: PacketRadio) -> PacketBench {
        PacketBench {
            radio: Rc::new(RefCell::new(radio)),
            now: Rc::default(),
            opens: Rc::default(),
            fail_opens: Rc::default(),
            cut: None,
            sent: Rc::default(),
            recvs: Rc::default(),
            sleeps: Rc::default(),
            applied: Rc::default(),
            after_cut: Rc::default(),
        }
    }

    pub(crate) fn holding(image: Vec<u8>) -> PacketBench {
        PacketBench::new(PacketRadio::new(image, Who::Normal))
    }

    pub(crate) fn cut(mut self, cut: Cut) -> PacketBench {
        self.cut = Some(cut);
        self
    }

    pub(crate) fn failing(self, opens: impl IntoIterator<Item = usize>) -> PacketBench {
        self.fail_opens.borrow_mut().extend(opens);
        self
    }

    pub(crate) fn frames(&self) -> Vec<SentFrame> {
        self.sent.borrow().iter().map(|(_, f)| f.clone()).collect()
    }

    pub(crate) fn write_frames(&self) -> usize {
        self.frames()
            .iter()
            .filter(|f| f.path == GatePath::Write)
            .count()
    }

    pub(crate) fn entries(&self) -> Vec<String> {
        self.frames().into_iter().map(|f| f.entry).collect()
    }

    /// The sleeps of exactly `delay` (the reconnect pause of a test).
    pub(crate) fn sleeps_of(&self, delay: Millis) -> usize {
        self.sleeps.borrow().iter().filter(|&&s| s == delay).count()
    }

    pub(crate) fn clock(&self) -> PacketClock {
        PacketClock(self.clone())
    }
}

/// The clock of a [`PacketBench`]: it records every sleep.
pub(crate) struct PacketClock(PacketBench);

impl Clock for PacketClock {
    fn sleep(&mut self, ms: Millis) {
        self.0.sleeps.borrow_mut().push(ms);
        self.0.now.set(self.0.now.get() + ms);
    }
}

struct PacketTestLink {
    bench: PacketBench,
    open: usize,
    sends: usize,
    dead: bool,
    pending: Option<(Millis, Vec<u8>)>,
}

impl PacketOpener for PacketBench {
    fn open(&mut self) -> crate::Result<Box<dyn PacketTransport>> {
        self.opens.set(self.opens.get() + 1);
        if self.fail_opens.borrow().contains(&self.opens.get()) {
            return Err(IoError::Disconnected);
        }
        Ok(Box::new(PacketTestLink {
            bench: self.clone(),
            open: self.opens.get(),
            sends: 0,
            dead: false,
            pending: None,
        }))
    }
}

impl PacketTransport for PacketTestLink {
    fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
        let b = self.bench.clone();
        if self.dead {
            b.after_cut.set(b.after_cut.get() + 1);
            return Err(IoError::Disconnected);
        }
        self.sends += 1;
        if Cut::on_send(b.cut, self.open, self.sends) {
            self.dead = true;
            return Err(IoError::Disconnected);
        }
        let f = SentFrame {
            path: frame.path(),
            entry: frame.entry().to_string(),
            bytes: frame.into_send(),
        };
        let reply = b.radio.borrow_mut().handle(&f.bytes);
        b.sent.borrow_mut().push((self.open, f));
        self.pending = match reply {
            Reply::Packet(p) => Some((b.now.get() + LATENCY, p)),
            Reply::Silence => None,
            Reply::Gone => {
                self.dead = true;
                None
            }
        };
        Ok(())
    }

    fn recv(&mut self, timeout: Millis, max_len: usize) -> crate::Result<Vec<u8>> {
        let b = self.bench.clone();
        b.recvs.borrow_mut().push((timeout, max_len));
        if self.dead || Cut::on_recv(b.cut, self.open, self.sends) {
            self.dead = true;
            return Err(IoError::Disconnected);
        }
        let deadline = b.now.get() + timeout;
        match self.pending.take().filter(|(at, _)| *at <= deadline) {
            Some((at, mut bytes)) => {
                b.now.set(b.now.get().max(at));
                bytes.truncate(max_len);
                Ok(bytes)
            }
            None => {
                b.now.set(deadline);
                Err(IoError::Timeout)
            }
        }
    }

    fn now(&self) -> Millis {
        self.bench.now.get()
    }

    fn apply(&mut self, control: Control) -> crate::Result<()> {
        self.bench.applied.borrow_mut().push(control);
        Ok(())
    }

    fn reset(&mut self) -> crate::Result<()> {
        Ok(())
    }
}
