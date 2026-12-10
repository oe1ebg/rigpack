//! The wire log (P50): a pcapng file ([`crate::pcapng`]) written one complete block per event, flushed after each one,
//! so a crash or an unplugged cable leaves a file that reads up to its last complete block.
//!
//! The log is a passive sink of the capture tap ([`crate::capture::Tap::wire`]): it sees only what the wrapped transport
//! already did and holds no way to reach a transport or to send. The Section Header Block is written when the log is
//! created, an Interface Description Block at the first open of each transport kind. Several opens in one run append
//! to the same log.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use rigpack_proto::{HostValue, Millis};

use crate::capture::sealed::Sink;
use crate::device_info::PrivateSpan;
use crate::error::{IoError, Result};
use crate::pcapng::{event_time, interface_block, packet_block, section_header};
use crate::transcript::{redact_bytes, Event, Kind, Redaction, RedactionKind};

struct State<W> {
    writer: W,
    interfaces: Vec<Kind>,
    last: Millis,
    events: usize,
}

impl<W: Write> State<W> {
    /// Write one whole block and flush.
    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        self.writer
            .write_all(bytes)
            .and_then(|()| self.writer.flush())
            .map_err(|e| IoError::Io {
                operation: "wire-log".into(),
                source: e,
            })
    }
}

/// A wire log. Clones share one log, so every transport of a run writes into it.
pub struct EventLog<W>(Rc<RefCell<State<W>>>);

impl<W> Clone for EventLog<W> {
    fn clone(&self) -> Self {
        EventLog(Rc::clone(&self.0))
    }
}

impl<W: Write> EventLog<W> {
    /// Start a log: writes and flushes the section header.
    pub fn create(writer: W, description: Option<&str>) -> Result<EventLog<W>> {
        let mut state = State {
            writer,
            interfaces: Vec::new(),
            last: 0,
            events: 0,
        };
        state.put(&section_header(description))?;
        Ok(EventLog(Rc::new(RefCell::new(state))))
    }

    /// Use the writer, for example to look at what a test writer saw.
    pub fn with_writer<R>(&self, f: impl FnOnce(&mut W) -> R) -> R {
        f(&mut self.0.borrow_mut().writer)
    }
}

/// The sink of a tap on a wire log.
pub struct WireSink<W> {
    log: EventLog<W>,
    interface: u32,
    hosts: Vec<HostValue>,
    private: Vec<PrivateSpan>,
    secret: Vec<PrivateSpan>,
}

impl<W: Write> WireSink<W> {
    pub(crate) fn open(log: &EventLog<W>, kind: Kind) -> Result<WireSink<W>> {
        let mut st = log.0.borrow_mut();
        let interface = match st.interfaces.iter().position(|k| *k == kind) {
            Some(i) => i,
            None => {
                st.put(&interface_block(kind))?;
                st.interfaces.push(kind);
                st.interfaces.len() - 1
            }
        };
        Ok(WireSink {
            log: log.clone(),
            interface: interface as u32,
            hosts: Vec::new(),
            private: Vec::new(),
            secret: Vec::new(),
        })
    }
}

impl<W: Write> Sink for WireSink<W> {
    fn event(&mut self, _: Millis, event: Event, _: Option<(String, String)>) -> Result<()> {
        let mut st = self.log.0.borrow_mut();
        let index = st.events;
        let mut event = event;
        let mut spans: Vec<Redaction> = std::mem::take(&mut self.private)
            .into_iter()
            .map(|(key, offset, size)| Redaction {
                key,
                kind: RedactionKind::Private,
                event: index,
                offset,
                size,
            })
            .collect();
        spans.extend(
            std::mem::take(&mut self.secret)
                .into_iter()
                .map(|(key, offset, size)| Redaction {
                    key,
                    kind: RedactionKind::Secret,
                    event: index,
                    offset,
                    size,
                }),
        );
        if let Event::Send(b) | Event::Recv { bytes: b, .. } = &mut event {
            let (red, found) = redact_bytes(b, &self.hosts);
            *b = red;
            spans.extend(
                found
                    .into_iter()
                    .map(|(key, kind, offset, size)| Redaction {
                        key,
                        kind: RedactionKind::Host(kind),
                        event: index,
                        offset,
                        size,
                    }),
            );
        }
        let time = event_time(&event, &mut st.last);
        let refs: Vec<&Redaction> = spans.iter().collect();
        let block = packet_block(self.interface, &event, time, &refs);
        st.put(&block)?;
        st.events += 1;
        Ok(())
    }

    fn redact_hosts(&mut self, values: Vec<HostValue>) {
        self.hosts = values;
    }

    fn private_spans(&mut self, spans: Vec<PrivateSpan>) {
        self.private = spans;
    }

    fn secret_spans(&mut self, spans: Vec<PrivateSpan>) {
        self.secret = spans;
    }
}
