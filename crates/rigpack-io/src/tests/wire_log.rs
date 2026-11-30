//! Unit tests of the wire log (P50): one flush per event, always on a block boundary.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use rigpack_proto::{GeneratedKind, HostValue};

use crate::capture::Tap;
use crate::pcapng::{export, import};
use crate::tests::pcapng::blocks;
use crate::tests::{block0, ident};
use crate::{Event, EventLog, Kind, StreamTransport, Transcript};

/// A writer that records every flush point.
#[derive(Clone, Default)]
struct Probe {
    bytes: Rc<RefCell<Vec<u8>>>,
    flushed: Rc<RefCell<Vec<usize>>>,
}

impl Write for Probe {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.bytes.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        let n = self.bytes.borrow().len();
        self.flushed.borrow_mut().push(n);
        Ok(())
    }
}

fn session() -> Transcript {
    Transcript::new(
        Kind::Stream,
        vec![
            Event::Send(ident().bytes().to_vec()),
            Event::Recv {
                at: 0,
                bytes: vec![0x54, 0x43, 1, 2],
            },
            Event::Send(block0().bytes().to_vec()),
            Event::Recv {
                at: 0,
                bytes: vec![1, 2, 3],
            },
        ],
    )
}

fn run(probe: &Probe, hosts: Vec<HostValue>) -> Transcript {
    let log = EventLog::create(probe.clone(), None).unwrap();
    let wire = Tap::wire(session().stream_fake(), &log, Kind::Stream)
        .unwrap()
        .redacting(hosts.clone());
    let mut rec = Tap::record(wire).redacting(hosts);
    for e in session().events {
        match e {
            Event::Send(b) => rec.send(crate::tests::frame(&b)).unwrap(),
            Event::Recv { .. } => drop(rec.recv(100).unwrap()),
            _ => {}
        }
    }
    rec.transcript(Kind::Stream)
}

#[test]
fn every_event_is_flushed_on_a_block_boundary() {
    let probe = Probe::default();
    let recorded = run(&probe, vec![]);
    let bytes = probe.bytes.borrow().clone();
    let ends: Vec<usize> = blocks(&bytes).iter().map(|b| b.0 + b.2).collect();
    // section header, interface block, one block per event: each flushed once
    assert_eq!(*probe.flushed.borrow(), ends);
    assert_eq!(ends.len(), 2 + recorded.events.len());
    let r = import(&bytes).unwrap();
    assert_eq!(r.cut_off, None);
    assert_eq!(r.transcript.events.len(), 4);
    assert_eq!(bytes, export(&recorded));
}

#[test]
fn hosts_are_redacted_in_the_log() {
    let probe = Probe::default();
    let hosts = vec![HostValue {
        key: "h".into(),
        kind: GeneratedKind::HostName,
        bytes: vec![1, 2, 3],
    }];
    let recorded = run(&probe, hosts);
    let bytes = probe.bytes.borrow().clone();
    let t = import(&bytes).unwrap().transcript;
    assert_eq!(t.redactions.len(), 1);
    assert_eq!(t.redactions[0].event, 3);
    assert_eq!((t.redactions[0].offset, t.redactions[0].size), (0, 3));
    assert_eq!(t, recorded);
    assert_eq!(
        t.events[3],
        Event::Recv {
            at: 0,
            bytes: vec![0x2a; 3]
        }
    );
}

#[test]
fn a_log_without_a_transport_is_just_the_section_header() {
    let probe = Probe::default();
    let _log = EventLog::create(probe.clone(), Some("dry")).unwrap();
    let bytes = probe.bytes.borrow().clone();
    let r = import(&bytes).unwrap();
    assert_eq!(r.cut_off, None);
    assert!(r.transcript.events.is_empty());
    assert_eq!(r.transcript.description.as_deref(), Some("dry"));
}

#[test]
fn several_opens_append_to_one_log() {
    let probe = Probe::default();
    let log = EventLog::create(probe.clone(), None).unwrap();
    for _ in 0..2 {
        let mut tap = Tap::wire(session().stream_fake(), &log, Kind::Stream).unwrap();
        tap.send(ident()).unwrap();
    }
    let bytes = probe.bytes.borrow().clone();
    // one interface block for both opens
    assert_eq!(blocks(&bytes).len(), 4);
    assert_eq!(import(&bytes).unwrap().transcript.events.len(), 2);
}
