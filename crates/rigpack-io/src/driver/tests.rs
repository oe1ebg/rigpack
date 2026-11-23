//! A disconnect ends a driver session in the driver (G3, R10): whatever the machine answers, nothing more is sent on
//! that link. The misbehaving machines of toyclone's testkit answer a disconnect with frames instead of a failure.
//! The links run on a virtual clock and stop the test after a fixed number of calls, so a loop on a dead link fails
//! instead of hanging.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use rigpack_pack_toyclone::driver::{disconnected_calls, TcSendAfterDisconnect};
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, GatePath, GatedFrame, Millis, Reason};

use crate::{
    Clock, Control, Driver, DriverError, DriverOptions, IoError, Opener, Report, StreamTransport,
};

const SIZE_A: usize = 1734;
/// The answer latency of the test link.
const LATENCY: Millis = 3;
/// Link calls (send and receive) a run may make before the test stops it.
const BUDGET: usize = 10_000;

/// An image of the made-up TC-1: magic, model code, firmware, zeros.
fn held() -> Vec<u8> {
    let mut v = vec![0u8; SIZE_A];
    v[..4].copy_from_slice(b"TCIM");
    v[4..8].copy_from_slice(b"TC1A");
    v[8..16].copy_from_slice(b"1.01    ");
    v
}

fn edited() -> Vec<u8> {
    let mut v = held();
    v[200] = 0x5a;
    v
}

/// Where the link goes away: on the `send`-th send of the `open`-th line (both from 1), or on the receive after it.
#[derive(Clone, Copy)]
enum Cut {
    Send { open: usize, send: usize },
    Recv { open: usize, send: usize },
}

/// The radio, the virtual clock and what reached the radio, shared by the opener and its links.
#[derive(Clone)]
struct Bench {
    radio: Rc<RefCell<FakeRadio>>,
    now: Rc<Cell<Millis>>,
    cut: Option<Cut>,
    opens: Rc<Cell<usize>>,
    calls: Rc<Cell<usize>>,
    /// Frames the radio received: the line they came on and their path.
    received: Rc<RefCell<Vec<(usize, GatePath)>>>,
    /// Frames handed to a link after it reported a disconnect.
    after_cut: Rc<Cell<usize>>,
    /// The number of received frames when the link went away.
    cut_at: Rc<Cell<Option<usize>>>,
}

impl Bench {
    fn new(cut: Option<Cut>) -> Bench {
        Bench {
            radio: Rc::new(RefCell::new(FakeRadio::new(held()))),
            now: Rc::default(),
            cut,
            opens: Rc::default(),
            calls: Rc::default(),
            received: Rc::default(),
            after_cut: Rc::default(),
            cut_at: Rc::default(),
        }
    }

    fn step(&self) {
        self.calls.set(self.calls.get() + 1);
        assert!(self.calls.get() < BUDGET, "the driver keeps using the link");
    }

    fn write_frames(&self) -> usize {
        let r = self.received.borrow();
        r.iter().filter(|(_, p)| *p == GatePath::Write).count()
    }

    /// Nothing reached the radio after the disconnect, and nothing was handed to the dead link.
    fn nothing_after_cut(&self) {
        assert_eq!(self.after_cut.get(), 0);
        assert_eq!(self.cut_at.get(), Some(self.received.borrow().len()));
    }
}

struct Clocked(Rc<Cell<Millis>>);

impl Clock for Clocked {
    fn sleep(&mut self, ms: Millis) {
        self.0.set(self.0.get() + ms);
    }
}

struct Link {
    bench: Bench,
    open: usize,
    sends: usize,
    dead: bool,
    pending: Option<(Millis, Vec<u8>)>,
}

impl Opener for Bench {
    fn open(&mut self) -> crate::Result<Box<dyn StreamTransport>> {
        self.opens.set(self.opens.get() + 1);
        Ok(Box::new(Link {
            bench: self.clone(),
            open: self.opens.get(),
            sends: 0,
            dead: false,
            pending: None,
        }))
    }
}

impl Link {
    fn go_away(&mut self) -> crate::Result<Vec<u8>> {
        self.dead = true;
        self.bench
            .cut_at
            .set(Some(self.bench.received.borrow().len()));
        Err(IoError::Disconnected)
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
        if matches!(b.cut, Some(Cut::Send { open, send }) if (open, send) == (self.open, self.sends))
        {
            return self.go_away().map(drop);
        }
        b.received.borrow_mut().push((self.open, frame.path()));
        let answer = b.radio.borrow_mut().answer(&frame.into_send());
        self.pending = answer.map(|a| (b.now.get() + LATENCY, a));
        Ok(())
    }

    fn recv(&mut self, deadline: Millis) -> crate::Result<Vec<u8>> {
        let b = self.bench.clone();
        b.step();
        if self.dead
            || matches!(b.cut, Some(Cut::Recv { open, send }) if (open, send) == (self.open, self.sends))
        {
            return self.go_away();
        }
        match self.pending.take().filter(|(at, _)| *at <= deadline) {
            Some((at, bytes)) => {
                b.now.set(b.now.get().max(at));
                Ok(bytes)
            }
            None => {
                b.now.set(b.now.get().max(deadline));
                Err(IoError::Timeout)
            }
        }
    }

    fn now(&self) -> Millis {
        self.bench.now.get()
    }

    fn apply(&mut self, _control: Control) -> crate::Result<()> {
        Ok(())
    }
}

fn run<P: DriverPack + 'static>(bench: &Bench, name: &str) -> Result<Report, DriverError> {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "rigpack-driver-cut-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let options = DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
    };
    let mut opener = bench.clone();
    let r = Driver::<P>::new("toyclone", options).write(
        edited(),
        &mut opener,
        &mut Clocked(Rc::clone(&bench.now)),
    );
    fs::remove_dir_all(&dir).unwrap();
    r
}

/// The backup session sends 8 frames; the write session reads 8 before its first block write.
const WRITE_SEND: usize = 8 + 3;

#[test]
fn a_write_machine_that_answers_a_disconnect_with_frames_still_ends_the_write() {
    for (i, cut) in [
        Cut::Send {
            open: 2,
            send: WRITE_SEND,
        },
        Cut::Recv {
            open: 2,
            send: WRITE_SEND,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let calls = disconnected_calls();
        let b = Bench::new(Some(cut));
        let e = run::<TcSendAfterDisconnect>(&b, &format!("write-{i}")).unwrap_err();
        assert_eq!(e.code(), "write-disconnected", "{e}");
        assert!(
            matches!(&e, DriverError::WriteDisconnected { failure } if failure.reason == Reason::Disconnected && failure.step == "write"),
            "{e:?}"
        );
        assert_eq!(disconnected_calls(), calls + 1);
        b.nothing_after_cut();
        assert!(b.write_frames() > 0);
        assert_eq!(b.opens.get(), 2);
    }
}

#[test]
fn a_well_behaved_write_machine_keeps_its_failure_as_the_detail() {
    for (i, cut) in [
        Cut::Send {
            open: 2,
            send: WRITE_SEND,
        },
        Cut::Recv {
            open: 2,
            send: WRITE_SEND,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let b = Bench::new(Some(cut));
        let e = run::<TcGate>(&b, &format!("write-ok-{i}")).unwrap_err();
        assert!(
            matches!(&e, DriverError::WriteDisconnected { failure } if failure.reason == Reason::Disconnected && failure.address.is_some()),
            "{e:?}"
        );
        b.nothing_after_cut();
        assert_eq!(b.opens.get(), 2);
    }
}

#[test]
fn a_read_machine_that_answers_a_disconnect_with_frames_ends_with_send_after_disconnect() {
    // (cut, session, opens)
    let cases = [
        (Cut::Send { open: 1, send: 3 }, "backup", 1),
        (Cut::Recv { open: 1, send: 3 }, "backup", 1),
        (Cut::Send { open: 3, send: 3 }, "read-back", 3),
        (Cut::Recv { open: 3, send: 3 }, "read-back", 3),
    ];
    for (i, (cut, name, opens)) in cases.into_iter().enumerate() {
        let calls = disconnected_calls();
        let b = Bench::new(Some(cut));
        let e = run::<TcSendAfterDisconnect>(&b, &format!("read-{i}")).unwrap_err();
        assert_eq!(e.code(), "send-after-disconnect", "{e}");
        assert!(
            matches!(&e, DriverError::SendAfterDisconnect { session, frames: 2 } if *session == name),
            "{e:?}"
        );
        assert!(e.to_string().starts_with("send-after-disconnect"));
        assert_eq!(disconnected_calls(), calls + 1);
        b.nothing_after_cut();
        assert_eq!(b.opens.get(), opens);
        if name == "backup" {
            assert_eq!(b.write_frames(), 0);
        }
    }
}

#[test]
fn a_well_behaved_read_machine_ends_with_its_failure() {
    let b = Bench::new(Some(Cut::Recv { open: 1, send: 3 }));
    let e = run::<TcGate>(&b, "read-ok").unwrap_err();
    assert!(
        matches!(&e, DriverError::MachineFailed { session: "backup", failure } if failure.reason == Reason::Disconnected),
        "{e:?}"
    );
    b.nothing_after_cut();
    assert_eq!(b.write_frames(), 0);
}

#[test]
fn without_a_disconnect_the_read_back_follows_the_reconnect_as_before() {
    for (i, report) in [
        run::<TcGate>(&Bench::new(None), "clean-0"),
        run::<TcSendAfterDisconnect>(&Bench::new(None), "clean-1"),
    ]
    .into_iter()
    .enumerate()
    {
        match report {
            Ok(Report::Written(w)) => assert_eq!(w.reconnect_attempts, 1, "{i}"),
            other => panic!("{i}: {other:?}"),
        }
    }
    let b = Bench::new(None);
    run::<TcGate>(&b, "clean-2").unwrap();
    assert_eq!(b.opens.get(), 3);
    let lines: Vec<usize> = b.received.borrow().iter().map(|(l, _)| *l).collect();
    assert_eq!(lines.last(), Some(&3));
    assert_eq!(b.radio.borrow().image(), edited().as_slice());
}

#[test]
fn a_disconnect_during_a_probe_of_the_rate_search_ends_the_search_on_the_read_path() {
    // the radio ignores line rates here: the first probe would be answered, but the line goes away on its receive
    let bench = Bench::new(Some(Cut::Recv { open: 1, send: 1 }));
    let mut opener = bench.clone();
    let e = Driver::<TcGate>::new("toyclone", DriverOptions::default())
        .search_rate(&mut opener, &mut Clocked(Rc::clone(&bench.now)))
        .unwrap_err();
    assert!(
        matches!(&e, DriverError::MachineFailed { session: "probe", failure } if failure.reason == Reason::Disconnected),
        "{e}"
    );
    assert_eq!(bench.opens.get(), 1, "no other candidate is opened");
    assert_eq!(bench.write_frames(), 0);
    bench.nothing_after_cut();
}

#[test]
fn a_probe_that_answers_on_the_first_line_ends_the_search_there() {
    let bench = Bench::new(None);
    let mut opener = bench.clone();
    let found = Driver::<TcGate>::new("toyclone", DriverOptions::default())
        .search_rate(&mut opener, &mut Clocked(Rc::clone(&bench.now)))
        .unwrap();
    assert_eq!((found.rate, found.candidate, found.attempt), (19200, 1, 1));
    assert_eq!(bench.opens.get(), 1);
    assert_eq!(bench.received.borrow().as_slice(), [(1, GatePath::Read)]);
}
